//! Client for the Resilio Sync WebUI's internal API: POST /gui/token.html for
//! a token, then GET /gui/?token=...&action=.... It is undocumented; the
//! actions and their parameters come from the WebUI's own JavaScript, so a
//! Resilio upgrade may change them. Calls block.

use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use ureq::Agent;
use url::Url;

use crate::http::patient_agent;

const TIMEOUT: Duration = Duration::from_secs(15);
/// `events` holds its reply until something happens.
const EVENTS_TIMEOUT: Duration = Duration::from_secs(45);

/// Everything but RFC 3986's unreserved characters. '+' must be escaped: the
/// server reads it as a space, in a key or a path.
const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// What stopped a call, for explaining it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Status(u16),
    /// Nothing listens there, or the name does not resolve.
    NoServer,
    Timeout,
    Network,
}

pub struct Client {
    agent: Agent,
    gui: Url,
    auth: Option<String>,
    token: Option<String>,
    /// The token is bound to the GUID cookie.
    cookies: Vec<(String, String)>,
    failure: Option<Cause>,
}

/// The WebUI's /gui/ URL for any URL on the same server, e.g.
/// `127.0.0.1:8888` becomes `http://127.0.0.1:8888/gui/`.
pub fn gui_url(url: &str) -> Result<Url, String> {
    let url = url.trim();
    let parsed = if url.contains("://") {
        Url::parse(url)
    } else {
        Url::parse(&format!("http://{url}"))
    };
    let mut gui = parsed.map_err(|e| format!("\"{url}\" is not a URL: {e}"))?;
    if !matches!(gui.scheme(), "http" | "https") {
        return Err(format!("\"{url}\" is not an http:// or https:// URL"));
    }
    gui.set_path("/gui/");
    gui.set_query(None);
    gui.set_fragment(None);
    Ok(gui)
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

impl Client {
    pub fn new(url: &str, username: &str, password: &str) -> Result<Self, String> {
        // Sent up front, so no 401 round trip per request.
        let auth = (!username.is_empty() || !password.is_empty()).then(|| {
            let login = BASE64_STANDARD.encode(format!("{username}:{password}"));
            format!("Basic {login}")
        });
        Ok(Self {
            agent: patient_agent(TIMEOUT),
            gui: gui_url(url)?,
            auth,
            token: None,
            cookies: Vec::new(),
            failure: None,
        })
    }

    /// What the last request failed on, if it did.
    pub fn failure(&self) -> Option<Cause> {
        self.failure
    }

    /// Sends a request. `Err` holds the message and the reply's body.
    fn send(
        &mut self,
        url: &str,
        post: bool,
        timeout: Duration,
    ) -> Result<String, (String, String)> {
        let mut headers = Vec::new();
        if let Some(auth) = &self.auth {
            headers.push(("Authorization", auth.clone()));
        }
        if !self.cookies.is_empty() {
            let pairs: Vec<_> = self
                .cookies
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            headers.push(("Cookie", pairs.join("; ")));
        }
        let long_agent = (timeout != TIMEOUT).then(|| patient_agent(timeout));
        let agent = long_agent.as_ref().unwrap_or(&self.agent);
        let reply = if post {
            let request = agent.post(url);
            let request = headers.iter().fold(request, |r, (k, v)| r.header(*k, v));
            request.send_empty()
        } else {
            let request = agent.get(url);
            let request = headers.iter().fold(request, |r, (k, v)| r.header(*k, v));
            request.call()
        };
        let reply = reply.and_then(|mut reply| {
            let set: Vec<String> = reply
                .headers()
                .get_all("set-cookie")
                .iter()
                .filter_map(|v| v.to_str().ok().map(str::to_owned))
                .collect();
            let body = reply
                .body_mut()
                .with_config()
                .limit(u64::MAX)
                .read_to_vec()?;
            let body = String::from_utf8_lossy(&body).into_owned();
            Ok((reply.status(), set, body))
        });
        let (status, set, body) = match reply {
            Ok(reply) => reply,
            Err(e) => {
                let (cause, text) = self.describe(&e, timeout);
                self.failure = Some(cause);
                return Err((self.without_token(&text), String::new()));
            }
        };
        for cookie in set {
            let pair = cookie.split(';').next().unwrap_or_default();
            if let Some((name, value)) = pair.split_once('=') {
                let (name, value) = (name.trim(), value.trim());
                self.cookies.retain(|(known, _)| known != name);
                self.cookies.push((name.to_owned(), value.to_owned()));
            }
        }
        if status.is_success() {
            self.failure = None;
            return Ok(body);
        }
        self.failure = Some(Cause::Status(status.as_u16()));
        let text = if status == 401 {
            "authentication failed (HTTP 401)".to_owned()
        } else {
            // Resilio puts its reason in {"error": "..."}; show just that.
            let json: Value = serde_json::from_str(&body).unwrap_or_default();
            let reason = json["error"].as_str().unwrap_or(body.trim());
            format!("HTTP {}: {reason}", status.as_u16())
        };
        Err((self.without_token(&text), body))
    }

    fn describe(&self, error: &ureq::Error, timeout: Duration) -> (Cause, String) {
        let host = self.gui.host_str().unwrap_or_default();
        match error {
            ureq::Error::Timeout(_) => (
                Cause::Timeout,
                format!("no reply from {host} after {} s", timeout.as_secs()),
            ),
            ureq::Error::HostNotFound => (Cause::NoServer, format!("host {host} not found")),
            ureq::Error::ConnectionFailed => (Cause::NoServer, "connection refused".to_owned()),
            ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                (Cause::NoServer, "connection refused".to_owned())
            }
            e => (Cause::Network, e.to_string()),
        }
    }

    /// An error may quote the URL, and with it the token.
    fn without_token(&self, text: &str) -> String {
        match &self.token {
            Some(token) => text.replace(token, "<token>"),
            None => text.to_owned(),
        }
    }

    fn fetch_token(&mut self) -> Result<String, String> {
        let url = format!("{}token.html?t={}", self.gui, now_ms());
        let body = self.send(&url, true, TIMEOUT).map_err(|(text, _)| text)?;
        find_token(&body).ok_or_else(|| format!("no token in the reply from {url}"))
    }

    /// Runs one action and returns its JSON reply.
    pub fn call(&mut self, action: &str, params: &[(&str, &str)]) -> Result<Value, String> {
        // Fetch a fresh token and retry when the server rejects this one: it
        // can expire while the client lives, and Resilio keeps only a few at a
        // time, so clients running at once push out each other's. The random
        // wait lets them take turns. Only a rejected token is retried: other
        // errors may come from an action that already did something.
        const ATTEMPTS: u32 = 8;
        let timeout = if action == "events" {
            EVENTS_TIMEOUT
        } else {
            TIMEOUT
        };
        let mut attempt = 0;
        loop {
            if attempt > 1 {
                let most = 200 * u64::from(attempt);
                thread::sleep(Duration::from_millis(random(50, most)));
            }
            let token = match &self.token {
                Some(token) => token.clone(),
                None => self.fetch_token()?,
            };
            self.token = Some(token.clone());
            let time = now_ms().to_string();
            let query: Vec<_> = [("token", token.as_str()), ("action", action)]
                .iter()
                .chain(params)
                .chain(&[("t", time.as_str())])
                .map(|(name, value)| {
                    let name = utf8_percent_encode(name, ESCAPED);
                    format!("{name}={}", utf8_percent_encode(value, ESCAPED))
                })
                .collect();
            let url = format!("{}?{}", self.gui, query.join("&"));
            attempt += 1;
            match self.send(&url, false, timeout) {
                Ok(body) => {
                    return serde_json::from_str(&body)
                        .map_err(|e| format!("invalid JSON from action {action}: {e}"));
                }
                // A rejected token is HTTP 400 with this plain-text body; an
                // unknown action is a 400 with a JSON body.
                Err((_, body))
                    if self.failure == Some(Cause::Status(400))
                        && body.trim() == "invalid request"
                        && attempt < ATTEMPTS =>
                {
                    self.token = None;
                }
                Err((text, _)) => return Err(text),
            }
        }
    }
}

/// From `<html><div id='token' ...>TOKEN</div></html>`.
fn find_token(html: &str) -> Option<String> {
    let at = html
        .find("id='token'")
        .or_else(|| html.find("id=\"token\""))?;
    let (_, rest) = html[at..].split_once('>')?;
    let (token, _) = rest.split_once('<')?;
    let token = token.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

/// Random enough to keep clients that started together apart.
fn random(from: u64, to: u64) -> u64 {
    use std::hash::{BuildHasher, RandomState};
    from + RandomState::new().hash_one(now_ms()) % (to - from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    #[test]
    fn urls() {
        for url in [
            "127.0.0.1:8888",
            "http://127.0.0.1:8888",
            "http://127.0.0.1:8888/gui/en/index.html?x#y",
        ] {
            assert_eq!(gui_url(url).unwrap().as_str(), "http://127.0.0.1:8888/gui/");
        }
        assert!(gui_url("ftp://x/").is_err() && gui_url("").is_err());
    }

    #[test]
    fn tokens() {
        let html = "<html><div id='token' style='display:none;'>A-b_1</div></html>";
        assert_eq!(find_token(html).as_deref(), Some("A-b_1"));
        assert_eq!(find_token("<html></html>"), None);
    }

    /// Answers each request with the next reply and passes on what it got.
    fn serve(replies: Vec<&'static str>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let request: Vec<_> = lines
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                tx.send(request.join("\n")).unwrap();
                let (head, body) = reply.split_once('|').unwrap();
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        (url, rx)
    }

    #[test]
    fn a_rejected_token_is_replaced() {
        let token = "200 OK\r\nSet-Cookie: GUID=g1; HttpOnly|<div id='token'>T1</div>";
        let (url, requests) = serve(vec![
            token,
            "400 Bad Request|invalid request",
            "200 OK|<div id='token'>T2</div>",
            "200 OK|{\"value\":3}",
            "400 Bad Request|{\"error\":\"unknown T2\"}",
        ]);
        let mut client = Client::new(&url, "me", "pw").unwrap();
        let reply = client.call("add", &[("path", "/a+b c&\u{e9}")]).unwrap();
        assert_eq!(reply["value"], 3);
        assert_eq!(client.failure(), None);
        let error = client.call("nope", &[]).unwrap_err();
        assert_eq!(error, "HTTP 400: unknown <token>");
        assert_eq!(client.failure(), Some(Cause::Status(400)));

        let requests: Vec<_> = requests.iter().collect();
        assert!(requests[0].starts_with("POST /gui/token.html?t="));
        assert!(requests[0].contains("Basic bWU6cHc="));
        let get = &requests[3];
        let query = "token=T2&action=add&path=%2Fa%2Bb%20c%26%C3%A9&t=";
        assert!(get.contains(query), "{get}");
        assert!(get.contains("GUID=g1"));
    }

    #[test]
    fn nobody_there() {
        let port = {
            let free = TcpListener::bind("127.0.0.1:0").unwrap();
            free.local_addr().unwrap().port()
        };
        let mut client = Client::new(&format!("127.0.0.1:{port}"), "", "").unwrap();
        assert!(client.call("version", &[]).is_err());
        assert_eq!(client.failure(), Some(Cause::NoServer));
    }
}
