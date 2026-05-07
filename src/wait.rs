use anyhow::{Result, anyhow, bail};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::config::{Config, WaitSpec};
use crate::interpolate;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Probe outcome for a single attempt.
#[derive(Debug)]
pub enum ProbeError {
    Connect(String),
    BadResponse(String),
    InvalidUrl(String),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProbeError::Connect(e) => write!(f, "connect: {e}"),
            ProbeError::BadResponse(e) => write!(f, "bad response: {e}"),
            ProbeError::InvalidUrl(e) => write!(f, "invalid url: {e}"),
        }
    }
}

/// Try to open a TCP connection to `addr` (e.g. `127.0.0.1:33124`). Returns Ok
/// if the kernel accepts the SYN.
pub fn check_tcp(addr: &str, timeout: Duration) -> Result<(), ProbeError> {
    let saddrs: Vec<SocketAddr> = addr
        .to_socket_addrs()
        .map_err(|e| ProbeError::InvalidUrl(format!("{addr}: {e}")))?
        .collect();
    if saddrs.is_empty() {
        return Err(ProbeError::InvalidUrl(format!("no addresses for {addr}")));
    }
    let mut last_err = String::from("no candidates");
    for sa in saddrs {
        match TcpStream::connect_timeout(&sa, timeout) {
            Ok(_) => return Ok(()),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(ProbeError::Connect(last_err))
}

/// Try to issue a minimal HTTP/1.0 GET against `url` (e.g. `http://localhost:3000/health`).
/// Any HTTP response that starts with `HTTP/1.x ` is considered alive (even
/// 4xx/5xx — the server is responding). HTTPS is not supported.
pub fn check_http(url: &str, timeout: Duration) -> Result<(), ProbeError> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| ProbeError::InvalidUrl(format!("{url}: only http:// is supported")))?;
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rfind(':') {
        Some(i) => {
            let p = host_port[i + 1..]
                .parse::<u16>()
                .map_err(|e| ProbeError::InvalidUrl(format!("{url}: port: {e}")))?;
            (&host_port[..i], p)
        }
        None => (host_port, 80u16),
    };
    let saddr = format!("{host}:{port}");
    let saddrs: Vec<SocketAddr> = saddr
        .to_socket_addrs()
        .map_err(|e| ProbeError::InvalidUrl(format!("{saddr}: {e}")))?
        .collect();
    let sa = saddrs
        .first()
        .ok_or_else(|| ProbeError::InvalidUrl(format!("no addresses for {saddr}")))?;
    let mut stream =
        TcpStream::connect_timeout(sa, timeout).map_err(|e| ProbeError::Connect(e.to_string()))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| ProbeError::Connect(format!("set_read_timeout: {e}")))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| ProbeError::Connect(format!("set_write_timeout: {e}")))?;
    let req = format!(
        "GET {path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: isolenv\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| ProbeError::BadResponse(format!("write: {e}")))?;
    let mut buf = [0u8; 32];
    let n = stream
        .read(&mut buf)
        .map_err(|e| ProbeError::BadResponse(format!("read: {e}")))?;
    if n == 0 {
        return Err(ProbeError::BadResponse("empty response".into()));
    }
    let head = std::str::from_utf8(&buf[..n])
        .map_err(|_| ProbeError::BadResponse("non-utf8 status line".into()))?;
    if head.starts_with("HTTP/1.") {
        Ok(())
    } else {
        Err(ProbeError::BadResponse(format!(
            "unexpected status line: {head:?}"
        )))
    }
}

/// Iterate all services with `wait:` configured and probe each in order.
/// Bails if any service does not become reachable within its timeout.
pub fn perform_waits(cfg: &Config, env_vars: &BTreeMap<String, String>) -> Result<()> {
    let resolved: HashMap<String, String> = env_vars
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for (svc_name, svc) in &cfg.services {
        let Some(wait_spec) = &svc.wait else { continue };
        let (kind, raw_target) = match (&wait_spec.tcp, &wait_spec.http) {
            (Some(t), None) => ("tcp", t),
            (None, Some(u)) => ("http", u),
            _ => bail!("services.{svc_name}.wait: must define exactly one of `tcp` or `http`"),
        };
        let target = interpolate::interpolate(raw_target, &resolved)
            .map_err(|e| anyhow!("services.{svc_name}.wait.{kind}: interpolation failed: {e}"))?;
        let timeout = Duration::from_secs(wait_spec.timeout_seconds);
        let started = Instant::now();
        loop {
            let res = match kind {
                "tcp" => check_tcp(&target, PROBE_TIMEOUT),
                "http" => check_http(&target, PROBE_TIMEOUT),
                _ => unreachable!(),
            };
            match res {
                Ok(()) => break,
                Err(e) => {
                    if started.elapsed() >= timeout {
                        bail!(
                            "wait for service '{svc_name}' timed out after {}s\n  probe: {kind} {target}\n  last error: {e}\nRun `isolenv down <task>` or `isolenv clean <task> --yes` to recover.",
                            wait_spec.timeout_seconds
                        );
                    }
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        let elapsed_ms = started.elapsed().as_millis();
        let _: &WaitSpec = wait_spec;
        println!("[wait] {svc_name}: {kind} {target} ready ({elapsed_ms} ms)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn tcp_probe_succeeds_on_open_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let addr = format!("127.0.0.1:{port}");
        let res = check_tcp(&addr, Duration::from_millis(500));
        assert!(res.is_ok(), "expected ok, got {res:?}");
    }

    #[test]
    fn tcp_probe_fails_on_closed_port() {
        // Bind, capture the port, drop the listener so the port is closed.
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let addr = format!("127.0.0.1:{port}");
        let res = check_tcp(&addr, Duration::from_millis(200));
        assert!(res.is_err());
    }

    #[test]
    fn http_probe_succeeds_against_minimal_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nOK");
            }
        });
        let url = format!("http://127.0.0.1:{port}/health");
        let res = check_http(&url, Duration::from_millis(500));
        let _ = server.join();
        assert!(res.is_ok(), "expected ok, got {res:?}");
    }

    #[test]
    fn http_probe_treats_404_as_alive() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\n\r\n");
            }
        });
        let url = format!("http://127.0.0.1:{port}/missing");
        let res = check_http(&url, Duration::from_millis(500));
        let _ = server.join();
        assert!(
            res.is_ok(),
            "404 should still count as 'server is alive'; got {res:?}"
        );
    }

    #[test]
    fn http_probe_rejects_https() {
        let res = check_http("https://example.com/", Duration::from_millis(100));
        assert!(matches!(res, Err(ProbeError::InvalidUrl(_))));
    }
}
