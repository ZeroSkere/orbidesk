use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Sensitive app/process patterns inherited from Orbiter's safety policy.
const SENSITIVE_APP_PATTERNS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "lastpass",
    "dashlane",
    "enpass",
    "proton pass",
    "windows security",
    "credential manager",
    "administrador de credenciales",
];

const DESTRUCTIVE_TEXT_PATTERNS: &[&str] = &[
    "rm -rf /",
    "format c:",
    "del /f /s /q c:\\",
    "drop database",
    "truncate table",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub ts_ms: u128,
    pub category: String, // "session" | "permission" | "input" | "browser" | "security" | "kill_switch"
    pub action: String,
    pub peer_id: String,
    pub detail: String,
    pub status: String, // "ok" | "blocked" | "denied" | "revoked" | "error"
}

pub fn check_input_policy(
    window_title: &str,
    process_name: &str,
    typed_text: Option<&str>,
) -> Result<(), String> {
    let combined = format!("{window_title} {process_name}").to_ascii_lowercase();
    for pat in SENSITIVE_APP_PATTERNS {
        if combined.contains(pat) {
            return Err(format!(
                "Safety policy blocked remote input on sensitive app matching '{pat}'."
            ));
        }
    }
    if let Some(txt) = typed_text {
        let lower = txt.to_ascii_lowercase();
        for pat in DESTRUCTIVE_TEXT_PATTERNS {
            if lower.contains(pat) {
                return Err(format!(
                    "Safety policy blocked potentially destructive text pattern '{pat}'."
                ));
            }
        }
    }
    Ok(())
}

pub fn sanitize_detail(detail: &str, sensitive: bool) -> String {
    if sensitive {
        return "[REDACTED]".into();
    }
    let trimmed = detail.trim();
    if trimmed.len() > 160 {
        let mut end = 157;
        while !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &trimmed[..end])
    } else {
        trimmed.to_string()
    }
}

pub fn orbidesk_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".orbidesk")
}

pub fn audit_log_path() -> PathBuf {
    orbidesk_dir().join("audit.jsonl")
}

pub fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn record_audit(
    category: &str,
    action: &str,
    peer_id: &str,
    detail: &str,
    status: &str,
    sensitive: bool,
) {
    let entry = AuditEntry {
        ts_ms: now_ms(),
        category: category.to_string(),
        action: action.to_string(),
        peer_id: peer_id.to_string(),
        detail: sanitize_detail(detail, sensitive),
        status: status.to_string(),
    };
    let path = audit_log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        if let Ok(line) = serde_json::to_string(&entry) {
            let _ = writeln!(file, "{line}");
        }
    }
}

pub fn read_recent_audit(limit: usize) -> Vec<AuditEntry> {
    let Ok(content) = fs::read_to_string(audit_log_path()) else {
        return Vec::new();
    };
    let mut entries: Vec<AuditEntry> = content
        .lines()
        .filter_map(|line| serde_json::from_str::<AuditEntry>(line).ok())
        .collect();
    entries.reverse();
    entries.truncate(limit);
    entries
}
