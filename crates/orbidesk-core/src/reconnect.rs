//! Exponential-backoff auto-reconnect policy for remote host reboots.
//!
//! Strictly enforces TOFU peer identity pinning (`expected_peer_id` + `expected_pubkey_b64`)
//! so a dropped session can never silently reconnect to a different host.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Maximum total reconnect window after a remote host reboot (3 minutes).
pub const MAX_RECONNECT_WINDOW_SECS: u64 = 180;

/// Ordered backoff intervals: 2s -> 5s -> 10s (repeating 10s up to 180s).
pub const RECONNECT_BACKOFF_SECS: &[u64] = &[2, 5, 10];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconnectPlan {
    pub expected_peer_id: String,
    pub expected_pubkey_b64: Option<String>,
    pub attempt: u32,
    pub elapsed_secs: u64,
    pub max_window_secs: u64,
    pub cancelled: bool,
}

impl ReconnectPlan {
    pub fn new(expected_peer_id: String, expected_pubkey_b64: Option<String>) -> Self {
        Self {
            expected_peer_id,
            expected_pubkey_b64,
            attempt: 0,
            elapsed_secs: 0,
            max_window_secs: MAX_RECONNECT_WINDOW_SECS,
            cancelled: false,
        }
    }

    /// Compute the next backoff delay, or `None` if cancelled or the 3-minute window expired.
    pub fn next_delay(&mut self) -> Option<Duration> {
        if self.cancelled || self.elapsed_secs >= self.max_window_secs {
            return None;
        }
        let idx = (self.attempt as usize).min(RECONNECT_BACKOFF_SECS.len() - 1);
        let delay = RECONNECT_BACKOFF_SECS[idx];
        if self.elapsed_secs + delay > self.max_window_secs {
            return None;
        }
        self.attempt = self.attempt.saturating_add(1);
        self.elapsed_secs = self.elapsed_secs.saturating_add(delay);
        Some(Duration::from_secs(delay))
    }

    /// Verify that the reconnected host presents the exact same TOFU identity as before reboot.
    pub fn verify_reconnected_identity(
        &self,
        peer_id: &str,
        pubkey_b64: Option<&str>,
    ) -> Result<(), String> {
        if peer_id != self.expected_peer_id {
            return Err(format!(
                "TOFU mismatch on reconnect: expected peer {}, got {}",
                self.expected_peer_id, peer_id
            ));
        }
        if let Some(expected_pk) = &self.expected_pubkey_b64 {
            match pubkey_b64 {
                Some(actual_pk) if actual_pk == expected_pk => {}
                _ => {
                    return Err(
                        "TOFU public key mismatch on reconnect — aborting automatic reconnection"
                            .to_string(),
                    );
                }
            }
        }
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }
}

/// Sanitize whiteboard annotation stroke points and color before forwarding.
/// Caps points at `orbidesk_proto::MAX_ANNOTATION_POINTS` and rejects non-finite coordinates.
pub fn sanitize_annotation_stroke(
    color: &str,
    points: &[(f32, f32)],
) -> (String, Vec<(f32, f32)>) {
    let safe_color = match color {
        "accent" | "danger" | "warning" | "success" => color.to_string(),
        _ => "accent".to_string(),
    };
    let safe_points = points
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
        .take(orbidesk_proto::MAX_ANNOTATION_POINTS)
        .collect();
    (safe_color, safe_points)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_backoff_schedule_and_cancellation_work() {
        let mut plan = ReconnectPlan::new("123 456 789".into(), Some("pk-abc".into()));
        assert_eq!(plan.next_delay(), Some(Duration::from_secs(2)));
        assert_eq!(plan.next_delay(), Some(Duration::from_secs(5)));
        assert_eq!(plan.next_delay(), Some(Duration::from_secs(10)));
        assert_eq!(plan.next_delay(), Some(Duration::from_secs(10)));
        plan.cancel();
        assert_eq!(plan.next_delay(), None);
    }

    #[test]
    fn reconnect_enforces_strict_tofu_identity_pinning() {
        let plan = ReconnectPlan::new("123 456 789".into(), Some("pk-abc".into()));
        assert!(plan
            .verify_reconnected_identity("123 456 789", Some("pk-abc"))
            .is_ok());
        assert!(plan
            .verify_reconnected_identity("123 456 789", Some("pk-evil"))
            .is_err());
        assert!(plan
            .verify_reconnected_identity("999 999 999", Some("pk-abc"))
            .is_err());
    }

    #[test]
    fn annotation_sanitization_caps_points_and_colors() {
        let huge: Vec<(f32, f32)> = (0..1000)
            .map(|i| (i as f32 / 1000.0, 0.5))
            .collect();
        let (color, pts) = sanitize_annotation_stroke("<script>alert(1)</script>", &huge);
        assert_eq!(color, "accent");
        assert_eq!(pts.len(), orbidesk_proto::MAX_ANNOTATION_POINTS);
    }
}
