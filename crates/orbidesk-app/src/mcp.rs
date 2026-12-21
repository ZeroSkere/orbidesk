use anyhow::Result;
use orbidesk_core::config::default_requested_permissions;
use orbidesk_core::OrbideskCore;
use orbidesk_proto::{BrowserAction, InputEvent, MouseBtn};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

/// JSON-RPC 2.0 stdio MCP server exposing Orbidesk to Antigravity, Orbiter, and Orbiter Harness.
pub async fn run_mcp_stdio(core: OrbideskCore) -> Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) if !l.trim().is_empty() => l,
            Ok(_) => continue,
            Err(_) => break,
        };
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                write_json(
                    &mut stdout,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("Parse error: {e}") }
                    }),
                )?;
                continue;
            }
        };
        let Some(id) = req.get("id").cloned() else {
            continue;
        };
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let resp = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "orbidesk",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions() }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match dispatch(&core, name, args).await {
                    Ok(val) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&val).unwrap_or_default() }]
                        }
                    }),
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "isError": true,
                            "content": [{ "type": "text", "text": e.to_string() }]
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };
        write_json(&mut stdout, &resp)?;
    }
    Ok(())
}

fn write_json(out: &mut io::Stdout, val: &Value) -> Result<()> {
    writeln!(out, "{}", serde_json::to_string(val)?)?;
    out.flush()?;
    Ok(())
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "orbidesk_status",
            "description": "Return local Peer ID, fingerprint, listening port, relay status, and active E2EE sessions.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "orbidesk_peers",
            "description": "List saved devices and LAN-discovered Orbidesk peers.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "orbidesk_connect",
            "description": "Open an E2EE Noise_XX remote session to a Peer ID or IP:port. remote_browser requires explicit host approval.",
            "inputSchema": {
                "type": "object",
                "required": ["target"],
                "properties": {
                    "target": { "type": "string" },
                    "view_only": { "type": "boolean", "default": false },
                    "with_browser": { "type": "boolean", "default": false },
                    "password": { "type": "string" }
                }
            }
        },
        {
            "name": "orbidesk_wake",
            "description": "Broadcast a Wake-on-LAN Magic Packet to power on a sleeping machine on the local network.",
            "inputSchema": {
                "type": "object",
                "required": ["mac"],
                "properties": {
                    "mac": { "type": "string" },
                    "broadcast": { "type": "string" }
                }
            }
        },
        {
            "name": "orbidesk_disconnect",
            "description": "Disconnect an active Orbidesk session immediately.",
            "inputSchema": {
                "type": "object",
                "required": ["session_id"],
                "properties": { "session_id": { "type": "string" } }
            }
        },
        {
            "name": "orbidesk_observe",
            "description": "Fetch the latest decoded JPEG frame from a connected remote desktop session.",
            "inputSchema": {
                "type": "object",
                "required": ["session_id"],
                "properties": { "session_id": { "type": "string" } }
            }
        },
        {
            "name": "orbidesk_act",
            "description": "Send a batched list of remote desktop input actions (move, click, type, key, scroll, release_all).",
            "inputSchema": {
                "type": "object",
                "required": ["session_id", "actions"],
                "properties": {
                    "session_id": { "type": "string" },
                    "actions": { "type": "array", "items": { "type": "object" } }
                }
            }
        },
        {
            "name": "orbidesk_browser_state",
            "description": "Read active remote browser tab state (requires remote_browser permission on host).",
            "inputSchema": {
                "type": "object",
                "required": ["session_id"],
                "properties": { "session_id": { "type": "string" } }
            }
        },
        {
            "name": "orbidesk_browser_dom_map",
            "description": "Map interactive DOM elements in the remote browser (password fields are automatically redacted).",
            "inputSchema": {
                "type": "object",
                "required": ["session_id"],
                "properties": { "session_id": { "type": "string" } }
            }
        },
        {
            "name": "orbidesk_browser_act",
            "description": "Execute an allowlisted remote browser action (navigate, read_page, dom_click, dom_type, scroll, screenshot, clear_marks).",
            "inputSchema": {
                "type": "object",
                "required": ["session_id", "action"],
                "properties": {
                    "session_id": { "type": "string" },
                    "action": { "type": "string" },
                    "url": { "type": "string" },
                    "element_id": { "type": "integer" },
                    "selector": { "type": "string" },
                    "text": { "type": "string" },
                    "delta_y": { "type": "integer" }
                }
            }
        }
    ])
}

async fn dispatch(core: &OrbideskCore, name: &str, args: Value) -> Result<Value> {
    match name {
        "orbidesk_status" => Ok(json!({
            "peer_id": core.peer_id(),
            "fingerprint": core.pubkey_fingerprint(),
            "host_listening": core.is_host_listening().await,
            "host_port": core.host_port().await,
            "sessions": core.list_sessions().await,
        })),
        "orbidesk_peers" => {
            let saved = core.config.read().await.saved_peers.clone();
            Ok(json!({
                "saved_peers": saved,
                "lan_peers": core.list_lan_peers().await,
            }))
        }
        "orbidesk_connect" => {
            let target = args
                .get("target")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing target"))?;
            let view_only = args.get("view_only").and_then(|v| v.as_bool()).unwrap_or(false);
            let with_browser = args
                .get("with_browser")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let pw = args.get("password").and_then(|v| v.as_str()).map(|s| s.to_string());
            let snap = core
                .connect_to(target, default_requested_permissions(with_browser, view_only), pw)
                .await?;
            Ok(serde_json::to_value(snap)?)
        }
        "orbidesk_wake" => {
            let mac = args
                .get("mac")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing mac"))?;
            let broadcast = args.get("broadcast").and_then(|v| v.as_str());
            let msg = core.wake_peer(mac, broadcast).await?;
            Ok(json!({ "ok": true, "message": msg }))
        }
        "orbidesk_disconnect" => {
            let sid = args
                .get("session_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing session_id"))?;
            core.disconnect_session(sid).await?;
            Ok(json!({ "ok": true }))
        }
        "orbidesk_observe" => {
            let sid = args
                .get("session_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing session_id"))?;
            if let Some((frame_id, b64)) = core.latest_frame_jpeg_b64(sid).await {
                Ok(json!({ "frame_id": frame_id, "mime": "image/jpeg", "data_b64": b64 }))
            } else {
                Ok(json!({ "frame_id": 0, "message": "No frame received yet." }))
            }
        }
        "orbidesk_act" => {
            let sid = args
                .get("session_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing session_id"))?;
            let actions = args
                .get("actions")
                .and_then(|v| v.as_array())
                .ok_or_else(|| anyhow::anyhow!("missing actions array"))?;
            let mut sent = 0usize;
            for act in actions {
                let kind = act.get("type").and_then(|v| v.as_str()).unwrap_or("");
                match kind {
                    "move" => {
                        let x = act.get("x_norm").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
                        let y = act.get("y_norm").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
                        core.send_input(sid, InputEvent::MouseMove { x_norm: x, y_norm: y }).await?;
                        sent += 1;
                    }
                    "click" => {
                        let x = act.get("x_norm").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
                        let y = act.get("y_norm").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
                        core.send_input(sid, InputEvent::MouseMove { x_norm: x, y_norm: y }).await?;
                        core.send_input(sid, InputEvent::MouseButton { button: MouseBtn::Left, pressed: true }).await?;
                        core.send_input(sid, InputEvent::MouseButton { button: MouseBtn::Left, pressed: false }).await?;
                        sent += 1;
                    }
                    "type" => {
                        if let Some(t) = act.get("text").and_then(|v| v.as_str()) {
                            core.send_input(sid, InputEvent::TypeText { text: t.to_string() }).await?;
                            sent += 1;
                        }
                    }
                    "key" => {
                        if let Some(k) = act.get("key").and_then(|v| v.as_str()) {
                            core.send_input(sid, InputEvent::Key { code: k.to_string(), pressed: true }).await?;
                            core.send_input(sid, InputEvent::Key { code: k.to_string(), pressed: false }).await?;
                            sent += 1;
                        }
                    }
                    "scroll" => {
                        let dy = act.get("delta_y").and_then(|v| v.as_i64()).unwrap_or(-120) as i32;
                        core.send_input(sid, InputEvent::MouseWheel { delta_x: 0, delta_y: dy }).await?;
                        sent += 1;
                    }
                    "release_all" => {
                        core.send_input(sid, InputEvent::ReleaseAll).await?;
                        sent += 1;
                    }
                    _ => {}
                }
            }
            Ok(json!({ "ok": true, "sent": sent }))
        }
        "orbidesk_browser_state" => {
            let sid = args
                .get("session_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing session_id"))?;
            let res = core
                .send_browser_command(sid, BrowserAction::State, None, None, None, None, None)
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "orbidesk_browser_dom_map" => {
            let sid = args
                .get("session_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing session_id"))?;
            let res = core
                .send_browser_command(sid, BrowserAction::DomMap, None, None, None, None, None)
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "orbidesk_browser_act" => {
            let sid = args
                .get("session_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing session_id"))?;
            let action_str = args
                .get("action")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing action"))?;
            let action: BrowserAction = serde_json::from_value(json!(action_str))?;
            let res = core
                .send_browser_command(
                    sid,
                    action,
                    args.get("url").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    args.get("selector").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    args.get("element_id").and_then(|v| v.as_u64()).map(|n| n as u32),
                    args.get("text").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    args.get("delta_y").and_then(|v| v.as_i64()).map(|n| n as i32),
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        other => Err(anyhow::anyhow!("unknown tool: {other}")),
    }
}
