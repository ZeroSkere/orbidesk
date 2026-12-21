#![forbid(unsafe_code)]

use anyhow::{anyhow, Result};
use chrono::Utc;
use orbidesk_proto::{
    BrowserAction, BrowserTabState, BrowserWireRequest, BrowserWireResponse, DomElement,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

/// Built-in non-bypassable sensitive URL patterns that remote browser automation
/// can never access, even in `FullSession` scope.
const DENIED_URL_PATTERNS: &[&str] = &[
    "chrome://settings/passwords",
    "chrome://password-manager",
    "edge://settings/passwords",
    "edge://wallet",
    "about:logins",
    "vault.bitwarden.com",
    "1password.com/vault",
    "my.1password.com",
    "passwords.google.com",
    "keepass",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrowserScope {
    #[default]
    CurrentTabOnly,
    AllowedDomains(Vec<String>),
    FullSession,
}

/// Host-enforced policy controlling whether Orbiter may automate the local browser.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserPolicy {
    /// MUST default to false.
    pub enabled: bool,
    pub scope: BrowserScope,
}

impl Default for BrowserPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            scope: BrowserScope::CurrentTabOnly,
        }
    }
}

impl BrowserPolicy {
    pub fn evaluate_url(&self, target_url: &str, current_tab_url: &str) -> Result<(), String> {
        if !self.enabled {
            return Err("Remote browser permission is disabled by host (default-deny).".into());
        }
        let lower = target_url.trim().to_ascii_lowercase();
        for denied in DENIED_URL_PATTERNS {
            if lower.contains(denied) {
                return Err(format!(
                    "Blocked by Orbidesk browser safety policy (sensitive URL matched '{denied}')."
                ));
            }
        }
        match &self.scope {
            BrowserScope::FullSession => Ok(()),
            BrowserScope::CurrentTabOnly => {
                if target_url.is_empty() || same_host(target_url, current_tab_url) {
                    Ok(())
                } else {
                    Err(format!(
                        "Host restricted remote browser to current tab domain; navigation to '{target_url}' denied."
                    ))
                }
            }
            BrowserScope::AllowedDomains(domains) => {
                let host = extract_host(&lower);
                if domains.iter().any(|d| host_matches_pattern(&host, d)) {
                    Ok(())
                } else {
                    Err(format!(
                        "Domain '{host}' is not in host's allowed remote browser domains."
                    ))
                }
            }
        }
    }

    pub fn evaluate_request(
        &self,
        req: &BrowserWireRequest,
        current_tab_url: &str,
    ) -> Result<(), String> {
        if !self.enabled {
            return Err("Remote browser permission is disabled by host (default-deny).".into());
        }
        if !current_tab_url.is_empty() {
            let cl = current_tab_url.to_ascii_lowercase();
            for denied in DENIED_URL_PATTERNS {
                if cl.contains(denied) {
                    return Err(format!(
                        "Current tab is a protected sensitive page ('{denied}'); remote interaction blocked."
                    ));
                }
            }
        }
        if req.action == BrowserAction::Navigate {
            if let Some(url) = &req.url {
                self.evaluate_url(url, current_tab_url)?;
            } else {
                return Err("navigate requires a url".into());
            }
        } else if req.action != BrowserAction::State && !current_tab_url.is_empty() {
            self.evaluate_url(current_tab_url, current_tab_url)?;
        }
        Ok(())
    }
}

fn extract_host(url: &str) -> String {
    let stripped = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .unwrap_or(url.trim());
    let host_port = stripped.split(['/', '?', '#']).next().unwrap_or("");
    host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn same_host(a: &str, b: &str) -> bool {
    let ha = extract_host(a);
    let hb = extract_host(b);
    !ha.is_empty() && ha == hb
}

fn host_matches_pattern(host: &str, pattern: &str) -> bool {
    let pat = pattern.trim().to_ascii_lowercase();
    if pat.is_empty() {
        return false;
    }
    if let Some(suffix) = pat.strip_prefix("*.") {
        host == suffix || host.ends_with(&format!(".{suffix}"))
    } else {
        host == pat
    }
}

/// Redact password-like fields and credential labels before returning DOM maps over the wire.
pub fn redact_sensitive_dom(elements: Vec<DomElement>) -> Vec<DomElement> {
    elements
        .into_iter()
        .map(|mut el| {
            let label_l = el.label.to_ascii_lowercase();
            let sel_l = el.selector.to_ascii_lowercase();
            if el.redacted
                || sel_l.contains("password")
                || sel_l.contains("type=\"password\"")
                || sel_l.contains("type='password'")
                || label_l.contains("password")
                || label_l.contains("contraseña")
                || label_l.contains("passphrase")
                || label_l.contains("cvv")
                || label_l.contains("card number")
            {
                el.redacted = true;
                el.label = "[REDACTED]".into();
            }
            el
        })
        .collect()
}

/// Command queue schema identical to `orbiter-harness/src/browser_bridge.rs`
/// so the existing Orbiter Chrome Extension works directly with Orbidesk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionCommand {
    pub id: String,
    pub action: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub selector: Option<String>,
    #[serde(default)]
    pub element_id: Option<u32>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub delta_y: Option<i32>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionCommandResult {
    pub command_id: String,
    pub ok: bool,
    pub message: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub text_preview: Option<String>,
    #[serde(default)]
    pub screenshot_data_url: Option<String>,
    #[serde(default)]
    pub dom_elements: Option<Vec<DomElement>>,
    pub finished_at: String,
}

#[derive(Clone, Default)]
pub struct LocalBrowserBridge {
    inner: Arc<Mutex<BridgeInner>>,
}

#[derive(Default)]
struct BridgeInner {
    state: BrowserTabState,
    pending: VecDeque<ExtensionCommand>,
    results: HashMap<String, ExtensionCommandResult>,
}

impl LocalBrowserBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update_heartbeat(&self, mut next: BrowserTabState) -> BrowserTabState {
        next.connected = true;
        next.last_seen = Some(Utc::now().to_rfc3339());
        next.dom_elements = redact_sensitive_dom(next.dom_elements);
        if let Ok(mut inner) = self.inner.lock() {
            if next.screenshot_data_url.is_none() {
                next.screenshot_data_url = inner.state.screenshot_data_url.clone();
            }
            if next.dom_elements.is_empty()
                && !inner.state.dom_elements.is_empty()
                && next.url == inner.state.url
            {
                next.dom_elements = inner.state.dom_elements.clone();
            }
            inner.state = next.clone();
        }
        next
    }

    pub fn get_state(&self) -> BrowserTabState {
        self.inner
            .lock()
            .map(|i| i.state.clone())
            .unwrap_or_default()
    }

    pub fn poll_commands(&self) -> Vec<ExtensionCommand> {
        self.inner
            .lock()
            .map(|mut i| i.pending.drain(..).collect())
            .unwrap_or_default()
    }

    pub fn record_result(&self, mut res: ExtensionCommandResult) {
        res.finished_at = Utc::now().to_rfc3339();
        if let Some(els) = res.dom_elements.take() {
            res.dom_elements = Some(redact_sensitive_dom(els));
        }
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(t) = &res.title {
                inner.state.title = t.clone();
            }
            if let Some(u) = &res.url {
                inner.state.url = u.clone();
            }
            if let Some(txt) = &res.text_preview {
                inner.state.text_preview = txt.clone();
            }
            if let Some(shot) = &res.screenshot_data_url {
                inner.state.screenshot_data_url = Some(shot.clone());
            }
            if let Some(els) = &res.dom_elements {
                inner.state.dom_elements = els.clone();
            }
            inner.state.connected = true;
            inner.state.last_seen = Some(res.finished_at.clone());
            inner.results.insert(res.command_id.clone(), res);
            if inner.results.len() > 100 {
                inner.results.clear();
            }
        }
    }

    /// Execute a remote browser request strictly gated by `policy`.
    pub async fn execute_gated(
        &self,
        policy: &BrowserPolicy,
        req: BrowserWireRequest,
        cdp_port: Option<u16>,
    ) -> BrowserWireResponse {
        let current = self.get_state();
        if let Err(reason) = policy.evaluate_request(&req, &current.url) {
            return BrowserWireResponse {
                request_id: req.request_id,
                ok: false,
                blocked: true,
                message: reason,
                state: None,
                dom_elements: None,
                text_preview: None,
                screenshot_data_url: None,
            };
        }

        if req.action == BrowserAction::State {
            let safe_state = if current.connected {
                Some(current)
            } else if let Some(port) = cdp_port {
                fetch_cdp_state_loopback(port).await.ok()
            } else {
                Some(current)
            };
            return BrowserWireResponse {
                request_id: req.request_id,
                ok: true,
                blocked: false,
                message: "ok".into(),
                state: safe_state,
                dom_elements: None,
                text_preview: None,
                screenshot_data_url: None,
            };
        }

        // If Orbiter Chrome extension is connected, enqueue and wait up to 8s for result.
        if current.connected {
            let action_str = match req.action {
                BrowserAction::Navigate => "navigate",
                BrowserAction::ReadPage => "read_page",
                BrowserAction::DomMap => "dom_map",
                BrowserAction::DomClick => "dom_click",
                BrowserAction::DomType => "dom_type",
                BrowserAction::Scroll => "scroll",
                BrowserAction::Screenshot => "screenshot",
                BrowserAction::ClearMarks => "clear_marks",
                BrowserAction::State => "state",
            };
            let cmd = ExtensionCommand {
                id: Uuid::new_v4().to_string(),
                action: action_str.into(),
                url: req.url,
                selector: req.selector,
                element_id: req.element_id,
                text: req.text,
                delta_y: req.delta_y,
                created_at: Utc::now().to_rfc3339(),
            };
            let cmd_id = cmd.id.clone();
            if let Ok(mut inner) = self.inner.lock() {
                inner.pending.push_back(cmd);
                if inner.pending.len() > 50 {
                    inner.pending.pop_front();
                }
            }
            for _ in 0..80 {
                if let Ok(inner) = self.inner.lock() {
                    if let Some(res) = inner.results.get(&cmd_id) {
                        return BrowserWireResponse {
                            request_id: req.request_id,
                            ok: res.ok,
                            blocked: false,
                            message: res.message.clone(),
                            state: Some(inner.state.clone()),
                            dom_elements: res.dom_elements.clone(),
                            text_preview: res.text_preview.clone(),
                            screenshot_data_url: res.screenshot_data_url.clone(),
                        };
                    }
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            return BrowserWireResponse {
                request_id: req.request_id,
                ok: false,
                blocked: false,
                message: "Timed out waiting for local Orbiter browser extension response.".into(),
                state: Some(self.get_state()),
                dom_elements: None,
                text_preview: None,
                screenshot_data_url: None,
            };
        }

        // Loopback-only CDP fallback check (never exposes remote debugging ports).
        if let Some(port) = cdp_port {
            match fetch_cdp_state_loopback(port).await {
                Ok(state) => {
                    return BrowserWireResponse {
                        request_id: req.request_id,
                        ok: true,
                        blocked: false,
                        message: "Connected via loopback CDP (read-only state)".into(),
                        state: Some(state),
                        dom_elements: None,
                        text_preview: None,
                        screenshot_data_url: None,
                    };
                }
                Err(e) => {
                    return BrowserWireResponse {
                        request_id: req.request_id,
                        ok: false,
                        blocked: false,
                        message: format!("Loopback CDP unavailable: {e}"),
                        state: None,
                        dom_elements: None,
                        text_preview: None,
                        screenshot_data_url: None,
                    };
                }
            }
        }

        BrowserWireResponse {
            request_id: req.request_id,
            ok: false,
            blocked: false,
            message: "No local browser connected. Pair the Orbiter Chrome Extension or enable loopback CDP.".into(),
            state: None,
            dom_elements: None,
            text_preview: None,
            screenshot_data_url: None,
        }
    }
}

/// Read-only loopback CDP tab query strictly bound to `127.0.0.1`.
async fn fetch_cdp_state_loopback(port: u16) -> Result<BrowserTabState> {
    if port == 0 {
        return Err(anyhow!("invalid CDP port"));
    }
    let url = format!("http://127.0.0.1:{port}/json/list");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()?;
    let tabs: Vec<serde_json::Value> = client.get(url).send().await?.json().await?;
    let page = tabs
        .into_iter()
        .find(|t| t.get("type").and_then(|v| v.as_str()) == Some("page"))
        .ok_or_else(|| anyhow!("no active browser page found"))?;
    Ok(BrowserTabState {
        connected: true,
        extension_version: Some("cdp-loopback".into()),
        browser_name: Some("Chromium".into()),
        tab_id: None,
        title: page
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        url: page
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        selection: String::new(),
        text_preview: String::new(),
        screenshot_data_url: None,
        dom_elements: Vec::new(),
        last_seen: Some(Utc::now().to_rfc3339()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn browser_policy_default_deny_and_sensitive_urls() {
        let bridge = LocalBrowserBridge::new();
        let req = BrowserWireRequest {
            request_id: Uuid::new_v4(),
            action: BrowserAction::Navigate,
            url: Some("https://example.com".into()),
            selector: None,
            element_id: None,
            text: None,
            delta_y: None,
        };

        // Default-deny blocks everything
        let default_pol = BrowserPolicy::default();
        assert!(!default_pol.enabled);
        let res = bridge.execute_gated(&default_pol, req.clone(), None).await;
        assert!(!res.ok && res.blocked);

        // Even FullSession blocks password manager pages
        let full = BrowserPolicy {
            enabled: true,
            scope: BrowserScope::FullSession,
        };
        let pw_req = BrowserWireRequest {
            request_id: Uuid::new_v4(),
            action: BrowserAction::Navigate,
            url: Some("chrome://settings/passwords".into()),
            selector: None,
            element_id: None,
            text: None,
            delta_y: None,
        };
        let res2 = bridge.execute_gated(&full, pw_req, None).await;
        assert!(!res2.ok && res2.blocked);

        // Domain allowlist allows matching subdomain and blocks others
        let scoped = BrowserPolicy {
            enabled: true,
            scope: BrowserScope::AllowedDomains(vec!["*.empresa.com".into(), "localhost".into()]),
        };
        assert!(scoped.evaluate_url("https://app.empresa.com/panel", "").is_ok());
        assert!(scoped.evaluate_url("http://localhost:3000", "").is_ok());
        assert!(scoped.evaluate_url("https://evil.example", "").is_err());
    }

    #[test]
    fn redacts_password_dom_elements() {
        let els = vec![
            DomElement {
                id: 1,
                tag: "input".into(),
                role: "textbox".into(),
                label: "Email".into(),
                selector: "input[name='email']".into(),
                redacted: false,
            },
            DomElement {
                id: 2,
                tag: "input".into(),
                role: "textbox".into(),
                label: "Password".into(),
                selector: "input[type=\"password\"]".into(),
                redacted: false,
            },
        ];
        let out = redact_sensitive_dom(els);
        assert!(!out[0].redacted);
        assert!(out[1].redacted);
        assert_eq!(out[1].label, "[REDACTED]");
    }
}
