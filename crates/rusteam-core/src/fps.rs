//! FPS estimate from doesitrun.com. Sends the app ID and this PC's CPU, GPU and RAM, so it is off
//! by default.

use serde::Serialize;
use serde_json::Value;
use sysinfo::{CpuRefreshKind, System};
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

use crate::net;

const BASE: &str = "https://doesitrun.com/api/fps";
const DISPLAY_CLASS: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

#[derive(Debug, PartialEq, Serialize)]
pub struct Estimate {
    pub low: Option<u64>,
    pub high: u64,
    /// Against the minimum requirements: `yes`, `likely`, `borderline` or `no`.
    pub status: String,
    /// The card the site matched, which may differ from the installed one.
    pub gpu: String,
}

/// Graphics card names, dedicated cards first.
fn gpus() -> Vec<String> {
    let Ok(class) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(DISPLAY_CLASS) else {
        return Vec::new();
    };
    let mut names: Vec<String> = class
        .enum_keys()
        .filter_map(Result::ok)
        .filter_map(|key| class.open_subkey(key).ok()?.get_value("DriverDesc").ok())
        .collect();
    names.sort_by_key(|name| integrated(name));
    names.dedup();
    names
}

fn integrated(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    (name.contains("intel") && !name.contains("arc")) || name.ends_with("radeon(tm) graphics")
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn parse(body: &[u8]) -> Option<Estimate> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    Some(Estimate {
        low: None,
        high: value.get("fps")?.as_u64()?,
        status: text("status").unwrap_or("").to_string(),
        gpu: text("gpu")?.to_string(),
    })
}

/// Blocking. 1080p, low and high presets.
pub fn estimate(app_id: u32) -> Option<Estimate> {
    let mut system = System::new();
    system.refresh_memory();
    system.refresh_cpu_list(CpuRefreshKind::nothing());
    let cpu = system.cpus().first().map_or("", |c| c.brand().trim());
    let ram = (system.total_memory() as f64 / f64::from(1u32 << 30)).round() as u64;
    let agent = net::agent();
    // The site answers 400 for a card it does not know, so the next one is tried.
    gpus().iter().find_map(|gpu| {
        let ask = |preset: &str| {
            let url = format!(
                "{BASE}?appid={app_id}&gpu={}&cpu={}&ram={ram}&preset={preset}",
                encode(gpu),
                encode(cpu)
            );
            parse(&net::get_limited(&agent, &url, None, 64 * 1024).ok()?)
        };
        let mut estimate = ask("high")?;
        estimate.low = ask("low").map(|low| low.high);
        Some(estimate)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_an_answer_and_orders_cards() {
        assert_eq!(
            parse(br#"{"fps":64,"gpu":"rtx 3060","status":"yes"}"#),
            Some(Estimate {
                low: None,
                high: 64,
                status: "yes".into(),
                gpu: "rtx 3060".into()
            })
        );
        assert_eq!(parse(br#"{"fps":null,"gpu":"rtx 3060"}"#), None);
        assert!(integrated("Intel(R) UHD Graphics 630"));
        assert!(integrated("AMD Radeon(TM) Graphics"));
        assert!(!integrated("Intel(R) Arc(TM) A770 Graphics"));
        assert!(!integrated("NVIDIA GeForce RTX 3060"));
        assert_eq!(encode("RTX 3060 (R)"), "RTX%203060%20%28R%29");
    }
}
