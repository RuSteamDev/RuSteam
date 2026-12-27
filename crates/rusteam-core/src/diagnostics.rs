//! The text behind "Copy diagnostics". It is meant to be pasted into a public issue, so anything
//! that identifies the user is removed here, before the page ever sees it.

const HIDDEN: &str = "<redacted>";

/// Removes the user's profile folder, the given secrets, SteamID64s and `userdata` account ids.
pub fn redact(text: &str, profile: Option<&str>, secrets: &[&str]) -> String {
    let mut out = text.to_string();
    if let Some(profile) = profile.filter(|p| !p.is_empty()) {
        // Paths show up with either slash, and doubled when an error was `Debug`-formatted.
        for separator in ["\\\\", "\\", "/"] {
            out = replace_ignoring_case(&out, &profile.replace('\\', separator), "%USERPROFILE%");
        }
    }
    let user = profile.and_then(|p| p.rsplit(['\\', '/']).next());
    if let Some(user) = user.filter(|u| !u.is_empty()) {
        // Outside the profile too, such as `D:\Backups\<name>`.
        for separator in ["\\", "/"] {
            let with = format!("{separator}{HIDDEN}");
            out = replace_ignoring_case(&out, &format!("{separator}{user}"), &with);
        }
    }
    out = redact_titles(&out);
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        out = out.replace(secret, HIDDEN);
    }
    redact_ids(&out)
}

/// A match must end the word: the folder Al is not part of Alice.
fn replace_ignoring_case(text: &str, needle: &str, with: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let mut have = rest.chars();
        let matches = needle.chars().all(|n| {
            have.next()
                .is_some_and(|h| h.to_lowercase().eq(n.to_lowercase()))
        });
        if matches && !have.as_str().starts_with(char::is_alphanumeric) {
            out.push_str(with);
            rest = have.as_str();
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Window titles (`target=...` in the log) can name the user or a friend.
fn redact_titles(text: &str) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| match line.split_once("target=") {
            Some((head, tail)) => {
                let rest = tail.rfind(" error=").map_or("", |i| &tail[i..]);
                format!("{head}target={HIDDEN}{rest}")
            }
            None => line.to_string(),
        })
        .collect();
    lines.join("\n")
}

fn redact_ids(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        out.push_str(&rest[..start]);
        let digits = &rest[start..];
        let end = digits
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(digits.len());
        let (number, after) = digits.split_at(end);
        let steam_id = number.len() == 17 && number.starts_with("7656119");
        let account = out.trim_end_matches(['\\', '/']).ends_with("userdata");
        out.push_str(if steam_id || account { HIDDEN } else { number });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The last `max` warning and error lines of the log.
pub fn recent_problems(log: &str, max: usize) -> Vec<&str> {
    let mut lines: Vec<&str> = log
        .lines()
        .rev()
        .filter(|l| l.contains(" WARN ") || l.contains(" ERROR "))
        .take(max)
        .collect();
    lines.reverse();
    lines
}

pub fn report(version: &str, os: &str, build: Option<u64>, problems: &[&str]) -> String {
    let build = build.map_or("unknown".to_string(), |b| b.to_string());
    let problems = if problems.is_empty() {
        "none".to_string()
    } else {
        problems.join("\n")
    };
    format!("RuSteam {version}\n{os}\nSteam build: {build}\n\nRecent warnings and errors:\n{problems}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_data_is_redacted() {
        let text =
            r"C:\Users\Ali Veli\a c:/users/ali veli/b KEY123 76561198000000001 userdata\123456\x";
        let out = redact(text, Some(r"C:\Users\Ali Veli"), &["KEY123"]);
        for (i, secret) in ["Veli", "veli", "KEY123", "76561198000000001", "123456"]
            .iter()
            .enumerate()
        {
            assert!(!out.contains(secret), "value number {i} leaked");
        }
    }

    #[test]
    fn non_ascii_and_escaped_profile_paths_are_redacted() {
        let text = r"C:\Users\Şenin\x C:\\Users\\Şenin\\y c:\users\şenin\z";
        let out = redact(text, Some(r"C:\Users\Şenin"), &[""]);
        assert!(!out.to_lowercase().contains("şenin"), "{out}");
    }

    #[test]
    fn the_user_name_is_redacted_outside_the_profile_folder() {
        let text = r#"D:\Backups\Ali Veli\570 E:/saves/ali veli "F:\Ali Veli" C:\Games\Ali Velix"#;
        let out = redact(text, Some(r"C:\Users\Ali Veli"), &[]);
        assert_eq!(out.to_lowercase().matches("ali veli").count(), 1, "{out}");
        assert!(out.contains(r"C:\Games\Ali Velix"), "{out}");
    }

    #[test]
    fn window_titles_are_removed() {
        let text = "t  WARN could not update CSS target=Steam Community :: Bob error=timed out\nt  WARN x target=Bob a=b";
        let out = redact(text, None, &[]);
        assert!(!out.contains("Bob"), "{out}");
        assert!(out.contains("error=timed out"), "{out}");
    }

    #[test]
    fn harmless_text_is_left_alone() {
        let text = "t WARN build 1794536281 of app 570 failed";
        assert_eq!(redact(text, None, &[""]), text);
    }

    #[test]
    fn only_the_last_warnings_and_errors_are_kept() {
        let log = "t  INFO a\nt  WARN b\nt ERROR c\nt  WARN d\n";
        assert_eq!(recent_problems(log, 2), vec!["t ERROR c", "t  WARN d"]);
    }

    #[test]
    fn the_report_names_versions_and_problems() {
        let text = report("0.2.0", "Windows 11", Some(42), &["t ERROR c"]);
        for part in ["RuSteam 0.2.0", "Windows 11", "42", "t ERROR c"] {
            assert!(text.contains(part), "{part} missing: {text}");
        }
        assert!(report("0.2.0", "Windows 11", None, &[]).contains("unknown"));
    }
}
