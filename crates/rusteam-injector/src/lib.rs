//! Injection into Steam's embedded browser layer (CEF).
//!
//! When [`DEBUG_FLAG_FILE`] is placed in the Steam directory, CEF opens a local
//! remote-debugging port. This crate connects to that port over the Chrome
//! DevTools Protocol (CDP) and loads CSS/JS.
//!
//! - [`probe_debug_port`]: probes what is on the port (read-only).
//! - [`cdp`]: target list and CDP session.
//! - [`style`]: adding/removing CSS.

pub mod art;
pub mod bridge;
pub mod cdp;
pub mod error;
pub mod payload;
pub mod style;
pub mod supervisor;
mod webpalette;

#[cfg(test)]
mod testing;

pub use error::CdpError;

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// Name of the file that, when placed in the Steam directory, makes CEF enable remote debugging.
pub const DEBUG_FLAG_FILE: &str = ".cef-enable-remote-debugging";

/// CEF debug port. While the flag file exists, Steam always opens this fixed port
/// (verified: see `docs/findings.md`).
pub const DEFAULT_DEBUG_PORT: u16 = 8080;

const _: () = assert!(DEFAULT_DEBUG_PORT > 1024);

const PROBE_TIMEOUT: Duration = Duration::from_millis(750);
const PROBE_MAX_BYTES: u64 = 16 * 1024;
const STEAM_USER_AGENT_MARK: &str = "Valve Steam Client";

/// What is on the local debug port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortProbe {
    /// Port is closed; nothing is listening.
    Closed,
    /// Port is open and the response comes from the Steam client.
    Steam,
    /// Port is open but it couldn't be verified as Steam (could be another program).
    Other,
}

/// Probes the CDP endpoint at `127.0.0.1:port`.
///
/// Sends only `GET /json/version`; changes nothing.
pub fn probe_debug_port(port: u16) -> PortProbe {
    probe_addr(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
}

fn probe_addr(addr: SocketAddr) -> PortProbe {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, PROBE_TIMEOUT) else {
        return PortProbe::Closed;
    };
    let _ = stream.set_read_timeout(Some(PROBE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(PROBE_TIMEOUT));

    let request = format!(
        "GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return PortProbe::Other;
    }

    let mut body = Vec::new();
    let _ = stream.take(PROBE_MAX_BYTES).read_to_end(&mut body);
    if String::from_utf8_lossy(&body).contains(STEAM_USER_AGENT_MARK) {
        PortProbe::Steam
    } else {
        PortProbe::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(response: &'static str) -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        addr
    }

    #[test]
    fn closed_port_is_detected() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        assert_eq!(probe_addr(addr), PortProbe::Closed);
    }

    #[test]
    fn steam_response_is_recognized() {
        let addr = serve_once(
            "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n\
             {\"User-Agent\": \"Mozilla/5.0 Valve Steam Client Safari/537.36\"}",
        );
        assert_eq!(probe_addr(addr), PortProbe::Steam);
    }

    #[test]
    fn foreign_service_is_not_mistaken_for_steam() {
        let addr = serve_once("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nhello");
        assert_eq!(probe_addr(addr), PortProbe::Other);
    }
}
