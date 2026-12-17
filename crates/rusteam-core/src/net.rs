//! Network helpers: a single shared HTTP client and safe downloads.
//!
//! Rules: `https` only, whitelisted hostnames, a size limit, a timeout, no redirects
//! (so requests can't leave an explicit allow-list) and a meaningful `User-Agent`.

use std::io::Read;
use std::time::Duration;

use thiserror::Error;

pub const USER_AGENT: &str = concat!(
    "RuSteam/",
    env!("CARGO_PKG_VERSION"),
    " (open source Steam modding tool; non-commercial)"
);

const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Error)]
pub enum NetError {
    #[error("invalid URL or hostname not allowed: {0}")]
    ForbiddenUrl(String),
    #[error("network error: {0}")]
    Transport(String),
    #[error("server returned {status}")]
    Status { status: u16 },
    #[error("response too large (at most {max} bytes)")]
    TooLarge { max: usize },
    #[error("could not read response: {0}")]
    Read(#[from] std::io::Error),
}

/// Shared client. Does not follow redirects.
pub fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(USER_AGENT)
        .timeout(TIMEOUT)
        .redirects(0)
        .build()
}

/// Is it `https://<host>/...` with the hostname on the allow-list (exact match or subdomain)?
pub fn url_allowed(url: &str, allowed_hosts: &[&str]) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Reject URLs that contain user info or a port.
    if authority.is_empty() || authority.contains(['@', ':', '\\', ' ']) {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    allowed_hosts
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

/// Size-limited GET; HTTP error codes become `NetError::Status`.
pub fn get_limited(
    agent: &ureq::Agent,
    url: &str,
    bearer: Option<&str>,
    max_bytes: usize,
) -> Result<Vec<u8>, NetError> {
    let mut request = agent.get(url);
    if let Some(token) = bearer {
        request = request.set("Authorization", &format!("Bearer {token}"));
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(ureq::Error::Status(status, _)) => return Err(NetError::Status { status }),
        Err(e) => return Err(NetError::Transport(e.to_string())),
    };
    if (300..400).contains(&response.status()) {
        return Err(NetError::Status {
            status: response.status(),
        });
    }
    let mut body = Vec::new();
    response
        .into_reader()
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut body)?;
    if body.len() > max_bytes {
        return Err(NetError::TooLarge { max: max_bytes });
    }
    Ok(body)
}

#[cfg(test)]
pub(crate) mod testing {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::thread;

    /// Single-threaded fake HTTP server that answers from a list of `(path prefix → (status, body))`.
    /// The returned address is `http://127.0.0.1:<port>`. The `Authorization` header of each request is also recorded.
    pub fn serve(
        routes: Vec<(&'static str, u16, Vec<u8>)>,
    ) -> (String, std::sync::mpsc::Receiver<(String, Option<String>)>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = request
                    .lines()
                    .next()
                    .and_then(|l| l.split(' ').nth(1))
                    .unwrap_or("/")
                    .to_string();
                let auth = request
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("Authorization: ")
                            .or_else(|| l.strip_prefix("authorization: "))
                    })
                    .map(str::to_string);
                let _ = tx.send((path.clone(), auth));
                let (status, body) = routes
                    .iter()
                    .find(|(prefix, _, _)| path.starts_with(prefix))
                    .map(|(_, s, b)| (*s, b.clone()))
                    .unwrap_or((404, b"{}".to_vec()));
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (format!("http://{addr}"), rx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_allow_list_is_strict() {
        let allowed = ["steamgriddb.com"];
        for ok in [
            "https://www.steamgriddb.com/api/v2/x",
            "https://cdn2.steamgriddb.com/grid/a.png",
            "https://steamgriddb.com/",
            "https://CDN.SteamGridDB.com/x?y=1",
        ] {
            assert!(url_allowed(ok, &allowed), "{ok}");
        }
        for bad in [
            "http://cdn2.steamgriddb.com/a.png",
            "https://evilsteamgriddb.com/a.png",
            "https://steamgriddb.com.evil.example/a.png",
            "https://evil.example/steamgriddb.com",
            "https://user@cdn2.steamgriddb.com/a.png",
            "https://cdn2.steamgriddb.com:8443/a.png",
            "https://127.0.0.1/a.png",
            "ftp://cdn2.steamgriddb.com/a.png",
            "https://",
            "",
        ] {
            assert!(!url_allowed(bad, &allowed), "{bad}");
        }
    }

    #[test]
    fn get_returns_body_and_sends_bearer() {
        let (base, rx) = testing::serve(vec![("/ok", 200, b"hello".to_vec())]);
        let body = get_limited(&agent(), &format!("{base}/ok"), Some("TOKEN"), 100).unwrap();
        assert_eq!(body, b"hello");
        let (path, auth) = rx.recv().unwrap();
        assert_eq!(path, "/ok");
        assert_eq!(auth.as_deref(), Some("Bearer TOKEN"));
    }

    #[test]
    fn http_errors_and_size_limits_are_reported() {
        let (base, _rx) = testing::serve(vec![
            ("/forbidden", 401, b"{}".to_vec()),
            ("/big", 200, vec![b'x'; 1000]),
        ]);
        assert!(matches!(
            get_limited(&agent(), &format!("{base}/forbidden"), None, 100),
            Err(NetError::Status { status: 401 })
        ));
        assert!(matches!(
            get_limited(&agent(), &format!("{base}/big"), None, 100),
            Err(NetError::TooLarge { max: 100 })
        ));
        assert!(matches!(
            get_limited(&agent(), &format!("{base}/missing"), None, 100),
            Err(NetError::Status { status: 404 })
        ));
    }

    #[test]
    fn redirects_are_not_followed() {
        let (base, _rx) = testing::serve(vec![("/redirect", 302, b"".to_vec())]);
        assert!(matches!(
            get_limited(&agent(), &format!("{base}/redirect"), None, 100),
            Err(NetError::Status { status: 302 })
        ));
    }

    #[test]
    fn user_agent_identifies_the_project() {
        assert!(USER_AGENT.starts_with("RuSteam/"));
    }
}
