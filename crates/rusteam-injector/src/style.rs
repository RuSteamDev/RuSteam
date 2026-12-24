//! Adding CSS to Steam pages as a `<style>` element, and reverting it.
//!
//! The change lives only in the page's memory; nothing is written to Steam's files.
//! One-shot commands ([`apply_to_all`]) are lost when the page reloads;
//! for persistence see [`crate::supervisor`].

use crate::cdp::{list_targets_at, Session};
use crate::error::CdpError;
use std::net::{Ipv4Addr, SocketAddr};

/// ID of the added `<style>` element. RuSteam touches only this element.
pub const STYLE_ID: &str = "rusteam-style";

/// Largest CSS that can be sent in one go.
pub const MAX_CSS_BYTES: usize = 2 * 1024 * 1024;

/// A visible change for verification: rotates all colors by 180°.
pub const TEST_CSS: &str = "html { filter: hue-rotate(180deg) !important; }";

/// Result of the operation on one target.
#[derive(Debug)]
pub struct TargetReport {
    pub title: String,
    pub url: String,
    /// `true` for an add; for a removal, `true` if the element actually existed.
    pub outcome: Result<bool, CdpError>,
}

/// JSON string literal, additionally escaping U+2028/U+2029 so the text is a valid
/// string literal for any JS engine, not only ES2019+.
pub(crate) fn js_string_literal(text: &str) -> String {
    let json = serde_json::to_string(text).expect("a string is always serializable");
    json.replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// JS arrow function that adds the CSS (or updates the existing one).
pub(crate) fn apply_function(css: &str) -> Result<String, CdpError> {
    if css.len() > MAX_CSS_BYTES {
        return Err(CdpError::CssTooLarge {
            size: css.len(),
            max: MAX_CSS_BYTES,
        });
    }
    // A JSON string is a valid JS string literal; the CSS content cannot escape into code.
    let id = serde_json::to_string(STYLE_ID)?;
    let css = js_string_literal(css);
    Ok(format!(
        "() => {{ \
           let s = document.getElementById({id}); \
           if (!s) {{ \
             s = document.createElement('style'); \
             s.id = {id}; \
             (document.head || document.documentElement).appendChild(s); \
           }} \
           s.textContent = {css}; \
           return true; \
         }}"
    ))
}

/// JS expression that adds the CSS to the page (or updates the existing one).
pub fn apply_script(css: &str) -> Result<String, CdpError> {
    Ok(format!("({})()", apply_function(css)?))
}

/// Script registered to run in every new document. If the document hasn't created its
/// root yet, it waits until the root appears.
pub fn persistent_script(css: &str) -> Result<String, CdpError> {
    let apply = apply_function(css)?;
    Ok(format!(
        "(() => {{ \
           const apply = {apply}; \
           if (document.documentElement) {{ apply(); }} \
           else {{ \
             new MutationObserver((_, o) => {{ \
               if (document.documentElement) {{ o.disconnect(); apply(); }} \
             }}).observe(document, {{ childList: true }}); \
           }} \
         }})()"
    ))
}

/// JS arrow function that removes the `<style>` element RuSteam added.
pub(crate) fn remove_function() -> String {
    let id = serde_json::to_string(STYLE_ID).expect("constant string is serializable");
    format!(
        "() => {{ \
           const s = document.getElementById({id}); \
           if (!s) return false; \
           s.remove(); \
           return true; \
         }}"
    )
}

/// JS expression that removes the `<style>` element RuSteam added.
pub fn remove_script() -> String {
    format!("({})()", remove_function())
}

/// Adds the CSS to all page targets.
pub async fn apply_to_all(port: u16, css: &str) -> Result<Vec<TargetReport>, CdpError> {
    let script = apply_script(css)?;
    run_on_pages(local(port), &script).await
}

/// Removes the CSS RuSteam added from all page targets.
pub async fn remove_from_all(port: u16) -> Result<Vec<TargetReport>, CdpError> {
    run_on_pages(local(port), &crate::payload::remove_source()).await
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// A failure on one target doesn't stop the others; a separate result is returned for each target.
async fn run_on_pages(addr: SocketAddr, script: &str) -> Result<Vec<TargetReport>, CdpError> {
    let port = addr.port();
    let targets = list_targets_at(addr).await?;
    let mut reports = Vec::new();

    for target in targets.iter().filter(|t| t.is_page()) {
        let outcome = match target.debugger_url(port) {
            None => Err(CdpError::InvalidWsUrl(format!(
                "no valid address for target '{}'",
                target.title
            ))),
            Some(url) => run_one(url, port, script).await,
        };
        reports.push(TargetReport {
            title: target.title.clone(),
            url: target.url.clone(),
            outcome,
        });
    }
    Ok(reports)
}

async fn run_one(url: &str, port: u16, script: &str) -> Result<bool, CdpError> {
    let mut session = Session::connect(url, port).await?;
    Ok(session.evaluate(script).await?.as_bool().unwrap_or(false))
}

/// Refuses theme CSS that could load remote resources or run script: `@import`, `url(...)` other
/// than `data:` and `#fragment`, image functions that take a URL as a string, `expression()`,
/// `-moz-binding` and `behavior`. The file is rejected as a whole, never rewritten.
pub fn check_untrusted(css: &str) -> Result<(), &'static str> {
    let code = canonical(css);
    let boundary = |at: usize| {
        !code[..at]
            .chars()
            .next_back()
            .is_some_and(|c| is_name_char(c) || c == '.')
    };
    let has_word = |word: &str| code.match_indices(word).any(|(at, _)| boundary(at));

    if code.contains("@import") {
        return Err("@import is not allowed");
    }
    for (at, found) in code.match_indices("url(") {
        let target = code[at + found.len()..].trim_start();
        let target = target.strip_prefix(['"', '\'']).unwrap_or(target);
        if !(target.starts_with("data:") || target.starts_with('#')) {
            return Err("url() may only hold data: or #fragment");
        }
    }
    if code.contains("image-set(") || has_word("image(") || has_word("src(") {
        return Err("image-set(), image() and src() are not allowed");
    }
    let behavior = code.match_indices("behavior").any(|(at, word)| {
        let before = code[..at].trim_end().chars().next_back();
        matches!(before, None | Some('{' | ';'))
            && code[at + word.len()..].trim_start().starts_with(':')
    });
    if behavior || has_word("expression(") || code.contains("-moz-binding") {
        return Err("script-capable CSS (expression, -moz-binding, behavior) is not allowed");
    }
    Ok(())
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

/// The CSS as a browser reads it: comments removed, escapes decoded, lowercased. Comments are not
/// recognized inside strings or unquoted `url(` tokens, exactly as in the browser; otherwise
/// `url(data:,/*)` would hide what follows from the check.
fn canonical(css: &str) -> String {
    let mut chars = css.chars().peekable();
    let mut out = String::new();
    let mut quote: Option<char> = None;
    // Whether the last character belongs to a name, so that `xurl(` is not taken for `url(`.
    let (mut name_before, mut url_is_own_name) = (false, [false; 3]);
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some('\n' | '\r' | '\u{c}') => {
                    chars.next();
                    continue;
                }
                Some(h) if h.is_ascii_hexdigit() => {
                    let mut value = 0;
                    for _ in 0..6 {
                        let Some(digit) = chars.peek().and_then(|c| c.to_digit(16)) else {
                            break;
                        };
                        value = value * 16 + digit;
                        chars.next();
                    }
                    if chars.next_if_eq(&'\r').is_some() {
                        chars.next_if_eq(&'\n');
                    } else {
                        chars.next_if(|c| c.is_ascii_whitespace());
                    }
                    out.extend(char::from_u32(value).unwrap_or('\u{fffd}').to_lowercase());
                }
                _ => out.extend(chars.next().into_iter().flat_map(char::to_lowercase)),
            }
            url_is_own_name = [url_is_own_name[1], url_is_own_name[2], name_before];
            name_before = true;
            continue;
        }
        if let Some(q) = quote {
            if c == q || matches!(c, '\n' | '\r' | '\u{c}') {
                quote = None;
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut star = false;
            for c in chars.by_ref() {
                if star && c == '/' {
                    break;
                }
                star = c == '*';
            }
            out.push(' ');
            name_before = false;
            continue;
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '(' && out.ends_with("url") && !url_is_own_name[0] {
            out.push('(');
            while chars.next_if(|c| c.is_ascii_whitespace()).is_some() {}
            if !matches!(chars.peek(), Some('"' | '\'')) {
                // An unquoted url token: nothing inside is a comment or a string.
                while let Some(c) = chars.next() {
                    out.extend(c.to_lowercase());
                    if c == ')' {
                        break;
                    }
                    if c == '\\' {
                        out.extend(chars.next().into_iter().flat_map(char::to_lowercase));
                    }
                }
            }
            name_before = false;
            continue;
        }
        out.extend(c.to_lowercase());
        url_is_own_name = [url_is_own_name[1], url_is_own_name[2], name_before];
        name_before = is_name_char(c) || c == '@' || c == '#';
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_and_script_capable_css_is_refused() {
        for bad in [
            "@import 'https://evil.example/x.css';",
            "@IMPORT url(data:text/css,a);",
            r"@\69mport 'x';",
            "a{background:url(https://evil.example/?k=1)}",
            "a{background:URL( '//evil.example/a.png' )}",
            r"a{background:\75rl(http://evil.example)}",
            "a{background:u\\\nrl(x)}",
            "a{background:url(var(--x))}",
            "a{background:url(data:,/*)}b{background:url(http://evil.example)}/**/",
            "a{content:\"/*\"}b{background:url(http://evil.example)}/**/",
            r"\28url(data: url(http://evil.example))",
            "xurl(data: url(http://evil.example))",
            "a{background:image-set('https://evil.example/a.png' 1x)}",
            "a{background:-webkit-image-set('a.png' 1x)}",
            "a{width:expression(alert(1))}",
            "a{-moz-binding:none}",
            "a{color:red; BEHAVIOR : none}",
        ] {
            assert!(check_untrusted(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ordinary_css_is_accepted() {
        for ok in [
            "a{color:red} /* @import url(http://example.com) */",
            "a{scroll-behavior:smooth; overscroll-behavior:contain}",
            "a{background:url('data:image/png;base64,AAAA')} b{mask:url(#m)}",
            "a::after{content:\"\\f101\"} .a\\.b{backdrop-filter:blur(2px)}",
            ".behavior:hover{color:red}",
        ] {
            assert_eq!(check_untrusted(ok), Ok(()), "{ok}");
        }
    }
    use crate::testing::fake_steam;

    #[test]
    fn css_cannot_break_out_of_the_string_literal() {
        let evil = "a{} '); alert(1); (' \" \\ \n </style>";
        let literal = serde_json::to_string(evil).unwrap();
        for script in [
            apply_script(evil).unwrap(),
            persistent_script(evil).unwrap(),
        ] {
            assert!(script.contains(&literal));
        }
        // The string is wrapped in double quotes; any `"` and newlines inside must be escaped.
        let inner = &literal[1..literal.len() - 1];
        assert!(!inner.contains('\n'));
        assert!(!inner.replace("\\\"", "").contains('"'));
    }

    #[test]
    fn line_separators_are_escaped() {
        let script = apply_script("a{content:'\u{2028}\u{2029}'}").unwrap();
        assert!(!script.contains('\u{2028}') && !script.contains('\u{2029}'));
        assert!(script.contains("\\u2028") && script.contains("\\u2029"));
    }

    #[test]
    fn oversized_css_is_rejected() {
        let big = "a".repeat(MAX_CSS_BYTES + 1);
        assert!(matches!(
            apply_script(&big),
            Err(CdpError::CssTooLarge { .. })
        ));
        assert!(matches!(
            persistent_script(&big),
            Err(CdpError::CssTooLarge { .. })
        ));
    }

    #[test]
    fn scripts_reference_only_our_style_id() {
        assert!(apply_script("x{}").unwrap().contains(STYLE_ID));
        assert!(persistent_script("x{}").unwrap().contains(STYLE_ID));
        assert!(remove_script().contains(STYLE_ID));
    }

    #[tokio::test]
    async fn applies_to_pages_only_and_isolates_failures() {
        let (addr, mut rx) = fake_steam().await;
        let script = apply_script("x{}").unwrap();
        let reports = run_on_pages(addr, &script).await.unwrap();

        let by_title = |t: &str| reports.iter().find(|r| r.title == t).unwrap();
        assert_eq!(reports.len(), 3, "service_worker must be skipped");
        assert!(matches!(by_title("Steam").outcome, Ok(true)));
        assert!(matches!(by_title("Menu").outcome, Ok(true)));
        assert!(matches!(
            by_title("Bad").outcome,
            Err(CdpError::InvalidWsUrl(_))
        ));

        let mut paths = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let Some(p) = msg.strip_prefix("PATH ") {
                paths.push(p.to_string());
            }
        }
        paths.sort();
        assert_eq!(paths, ["/devtools/page/1", "/devtools/page/4"]);
    }
}
