//! What the Assistant's model endpoints need from the desktop: HTTPS (ureq over the system's TLS
//! and certificates, no redirects, bounded replies) and the system keychain for their keys.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use fluidcraft_agent::api::Http;
use fluidcraft_ui_egui::Keychain;
use serde_json::Value;

/// Longest reply accepted from an endpoint, bytes.
const MAX_REPLY: u64 = 32 << 20;
/// The keychain service name endpoint keys are stored under.
const SERVICE: &str = "fluidcraft";

pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new() -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            // A long answer from a slow local model can take minutes.
            .timeout_global(Some(Duration::from_secs(600)))
            // A redirect could carry the key to another host.
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent }
    }

    /// The endpoint's error message from a failed reply.
    fn failure(mut response: ureq::http::Response<ureq::Body>) -> String {
        let status = response.status();
        let text = response
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .unwrap_or_default();
        let message = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or(text);
        format!("HTTP {status}: {}", message.trim())
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<Value, String> {
        let mut request = self.agent.get(url);
        for (k, v) in headers {
            request = request.header(k.as_str(), v.as_str());
        }
        let mut response = request.call().map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(Self::failure(response));
        }
        response
            .body_mut()
            .with_config()
            .limit(MAX_REPLY)
            .read_json()
            .map_err(|e| format!("unreadable reply ({e})"))
    }

    fn post_stream(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &Value,
        line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<(), String> {
        let mut request = self.agent.post(url).header("accept", "text/event-stream");
        for (k, v) in headers {
            request = request.header(k.as_str(), v.as_str());
        }
        let response = request.send_json(body).map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(Self::failure(response));
        }
        let reader = response
            .into_body()
            .into_with_config()
            .limit(MAX_REPLY)
            .reader();
        let mut lines = BufReader::new(reader);
        let mut buf = String::new();
        loop {
            buf.clear();
            match lines.read_line(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(_) => {
                    if !line(buf.trim_end_matches(['\r', '\n'])) {
                        // Stopped: dropping the reader closes the connection.
                        return Ok(());
                    }
                }
                Err(e) => return Err(format!("reading the answer: {e}")),
            }
        }
    }
}

/// The system keychain (Secret Service, Keychain, Credential Manager).
pub struct SystemKeychain;

impl SystemKeychain {
    fn entry(id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, id).map_err(|e| e.to_string())
    }

    /// The key saved for endpoint `id`, if any.
    pub fn get(id: &str) -> Option<String> {
        Self::entry(id).ok()?.get_password().ok()
    }
}

impl Keychain for SystemKeychain {
    fn save(&self, id: &str, key: &str) -> Result<(), String> {
        Self::entry(id)?
            .set_password(key)
            .map_err(|e| e.to_string())
    }

    fn has(&self, id: &str) -> bool {
        Self::get(id).is_some()
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        match Self::entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}
