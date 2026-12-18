//! Reading the version from Steam `*.manifest` files.
//!
//! The file is in Valve's text format (VDF). Only the `"version"` field in the
//! top-level block is needed, so we don't write a full parser.

/// Returns the `"version"` value directly under the root block.
///
/// `version` fields in nested blocks are ignored.
pub fn parse_version(text: &str) -> Option<u64> {
    let mut depth = 0usize;
    for line in text.lines() {
        match line.trim() {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            line if depth == 1 => {
                let mut tokens = line.split('"').skip(1).step_by(2);
                if let (Some(key), Some(value)) = (tokens.next(), tokens.next()) {
                    if key.eq_ignore_ascii_case("version") {
                        return value.parse().ok();
                    }
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\"win64\"\n{\n\t\"version\"\t\t\"1794536281\"\n\t\"ostype\"\t\t\"win10\"\n\t\"tenfoot_images_all\"\n\t{\n\t\t\"file\"\t\t\"x.zip\"\n\t}\n}\n";

    #[test]
    fn reads_top_level_version() {
        assert_eq!(parse_version(SAMPLE), Some(1794536281));
    }

    #[test]
    fn ignores_nested_version_fields() {
        let text = "\"win64\"\n{\n\t\"pkg\"\n\t{\n\t\t\"version\"\t\"5\"\n\t}\n}\n";
        assert_eq!(parse_version(text), None);
    }

    #[test]
    fn rejects_non_numeric_version() {
        let text = "\"win64\"\n{\n\t\"version\"\t\"abc\"\n}\n";
        assert_eq!(parse_version(text), None);
    }

    #[test]
    fn empty_or_garbage_input_is_none() {
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("random text"), None);
    }

    #[test]
    fn handles_crlf_bom_and_key_case() {
        let text = "\u{feff}\"win64\"\r\n{\r\n\t\"Version\"\t\"42\"\r\n}\r\n";
        assert_eq!(parse_version(text), Some(42));
    }

    #[test]
    fn overflowing_version_is_none() {
        let text = "\"win64\"\n{\n\t\"version\"\t\"99999999999999999999999\"\n}\n";
        assert_eq!(parse_version(text), None);
    }
}
