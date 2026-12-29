//! Watches whether the WebUI answers.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Health {
    #[default]
    Unknown,
    Running,
    Stopped,
    Unreachable,
}

impl Health {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Running => "Running",
            Self::Stopped => "Stopped",
            Self::Unreachable => "Unreachable",
        }
    }
}

/// A 401 means the daemon is up and wants a login; the probe never sends one.
fn classify(result: Result<u16, ureq::Error>) -> Health {
    match result {
        Ok(401 | 200..=399) => Health::Running,
        Err(ureq::Error::Io(e)) if e.kind() == io::ErrorKind::ConnectionRefused => Health::Stopped,
        _ => Health::Unreachable,
    }
}

fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .proxy(None)
        // Never reuse a connection: one opened while DNS pointed elsewhere
        // (before a VPN came up, say) would be probed forever.
        .max_idle_connections(0)
        .tls_config(tls)
        .build()
        .new_agent()
}

/// Asks the WebUI once.
pub fn probe(url: &str) -> Health {
    probe_with(&agent(), url)
}

fn probe_with(agent: &Agent, url: &str) -> Health {
    classify(agent.get(url).call().map(|r| r.status().as_u16()))
}

/// A background thread that probes on an interval. It ends when this is dropped.
pub struct Monitor {
    wake: Sender<()>,
}

impl Monitor {
    /// Calls `changed` from the background thread each time the state changes.
    pub fn start(
        url: String,
        interval: Duration,
        mut changed: impl FnMut(Health) + Send + 'static,
    ) -> Self {
        let (wake, woken) = mpsc::channel();
        thread::spawn(move || {
            let agent = agent();
            let mut last = Health::Unknown;
            loop {
                let now = probe_with(&agent, &url);
                if now != last {
                    last = now;
                    changed(now);
                }
                match woken.recv_timeout(interval) {
                    // Several requests while a probe ran need only one more.
                    Ok(()) => while woken.try_recv().is_ok() {},
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self { wake }
    }

    /// Probes now instead of at the next tick.
    pub fn probe_now(&self) {
        // Fails only when the thread is gone, and then there is nothing to wake.
        let _ = self.wake.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Serves one canned response per connection.
    fn serve(response: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/gui/", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 2048]);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        url
    }

    #[test]
    fn answers_mean_running() {
        let ok = serve("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert_eq!(probe(&ok), Health::Running);
        let auth = serve(
            "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(probe(&auth), Health::Running);
    }

    #[test]
    fn errors_mean_unreachable() {
        let broken = serve("HTTP/1.1 500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert_eq!(probe(&broken), Health::Unreachable);
        assert_eq!(probe(&serve("nonsense\r\n\r\n")), Health::Unreachable);
        assert_eq!(probe("not a url"), Health::Unreachable);
    }

    #[test]
    fn refused_means_stopped() {
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        assert_eq!(probe(&format!("http://127.0.0.1:{port}/")), Health::Stopped);
    }

    #[test]
    fn monitor_reports_changes_only() {
        let url = serve("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let (tx, rx) = mpsc::channel();
        let monitor = Monitor::start(url, Duration::from_millis(20), move |state| {
            tx.send(state).unwrap();
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)),
            Ok(Health::Running)
        );
        monitor.probe_now();
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }
}
