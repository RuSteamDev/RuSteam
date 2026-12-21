//! The in-panel Feedback button: builds the GitHub "new issue" URL on the Rust side, so the page can
//! only choose between two templates and never supplies a URL.

const REPO: &str = "https://github.com/RuSteamDev/RuSteam";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bug,
    Feature,
}

impl std::str::FromStr for Kind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "bug" => Ok(Kind::Bug),
            "feature" => Ok(Kind::Feature),
            other => Err(format!("unknown feedback kind: {other}")),
        }
    }
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Issue URL with the RuSteam version (and, for bug reports, the Windows version) pre-filled.
pub fn issue_url(kind: Kind, version: &str, os: &str) -> String {
    let version = encode(version);
    match kind {
        Kind::Bug => format!(
            "{REPO}/issues/new?template=bug_report.yml&version={version}&os={}",
            encode(os)
        ),
        Kind::Feature => {
            format!("{REPO}/issues/new?template=feature_request.yml&version={version}")
        }
    }
}

/// Windows name and version as reported by the system, e.g. `Windows 11 Pro 22H2`.
pub fn os_version() -> String {
    sysinfo::System::long_os_version().unwrap_or_else(|| "Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bug_url_is_prefilled_and_encoded() {
        let url = issue_url(Kind::Bug, "0.1.4", "Windows 11 Pro & more");
        assert_eq!(
            url,
            "https://github.com/RuSteamDev/RuSteam/issues/new?template=bug_report.yml&version=0.1.4&os=Windows%2011%20Pro%20%26%20more"
        );
    }

    #[test]
    fn feature_url_has_no_os() {
        let url = issue_url(Kind::Feature, "0.1.4", "Windows 11");
        assert!(url.contains("template=feature_request.yml&version=0.1.4"));
        assert!(!url.contains("os="));
    }

    #[test]
    fn only_known_kinds_parse() {
        assert_eq!("bug".parse::<Kind>(), Ok(Kind::Bug));
        assert!("../x".parse::<Kind>().is_err());
    }
}
