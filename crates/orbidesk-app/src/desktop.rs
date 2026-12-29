use anyhow::Result;
use orbidesk_core::CoreEvent;
use orbidesk_platform::tray::{spawn_tray, TrayAction};
use std::collections::HashMap;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Window, WindowBuilder, WindowId};
use tokio::sync::broadcast;
use wry::{WebView, WebViewBuilder};

#[derive(Debug, Clone)]
enum DesktopEvent {
    Tray(TrayAction),
    OpenIncomingPopup { session_id: String, title: String },
    CloseIncomingPopup { session_id: String },
}

/// Launch the lightweight native Rust window backed by WebView2 (zero Electron),
/// with a native System Tray icon AND system-wide always-on-top incoming connection
/// popups that appear above any application in the OS (even when minimized to tray).
pub fn launch_window(
    url: &str,
    peer_id: &str,
    start_hidden: bool,
    minimize_to_tray: bool,
    mut events_rx: broadcast::Receiver<CoreEvent>,
) -> Result<()> {
    let event_loop = EventLoopBuilder::<DesktopEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let main_window = WindowBuilder::new()
        .with_title("Orbidesk — E2EE Remote Desktop")
        .with_window_icon(crate::icon::orbidesk_window_icon())
        .with_inner_size(LogicalSize::new(1180.0, 740.0))
        .with_min_inner_size(LogicalSize::new(720.0, 500.0))
        .with_visible(!start_hidden)
        .build(&event_loop)?;

    let main_window_id = main_window.id();

    let _main_webview = WebViewBuilder::new()
        .with_url(url)
        .with_devtools(cfg!(debug_assertions))
        .build(&main_window)?;

    let tray_proxy = proxy.clone();
    spawn_tray(format!("Orbidesk — {peer_id}"), move |action| {
        let _ = tray_proxy.send_event(DesktopEvent::Tray(action));
    });

    // Bridge CoreEvent incoming connection notifications to OS-level always-on-top popups
    let ev_proxy = proxy.clone();
    tokio::spawn(async move {
        while let Ok(ev) = events_rx.recv().await {
            match ev {
                CoreEvent::IncomingRequest(req) => {
                    let title = format!(
                        "Orbidesk — Incoming: {} ({})",
                        req.display_name, req.peer_id
                    );
                    let _ = ev_proxy.send_event(DesktopEvent::OpenIncomingPopup {
                        session_id: req.session_id,
                        title,
                    });
                }
                CoreEvent::IncomingResolved { session_id } => {
                    let _ = ev_proxy.send_event(DesktopEvent::CloseIncomingPopup { session_id });
                }
                _ => {}
            }
        }
    });

    let base_url = url.to_string();
    let mut is_visible = !start_hidden;
    let mut popups: HashMap<String, (WindowId, Window, WebView)> = HashMap::new();

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(DesktopEvent::Tray(TrayAction::ShowWindow)) => {
                main_window.set_visible(true);
                main_window.set_minimized(false);
                main_window.set_focus();
                is_visible = true;
            }
            Event::UserEvent(DesktopEvent::Tray(TrayAction::ToggleWindow)) => {
                if is_visible {
                    main_window.set_visible(false);
                    is_visible = false;
                } else {
                    main_window.set_visible(true);
                    main_window.set_minimized(false);
                    main_window.set_focus();
                    is_visible = true;
                }
            }
            Event::UserEvent(DesktopEvent::Tray(TrayAction::Quit)) => {
                popups.clear();
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(DesktopEvent::OpenIncomingPopup { session_id, title }) => {
                if let Some((_, win, _)) = popups.get(&session_id) {
                    win.set_visible(true);
                    win.set_focus();
                    return;
                }
                let popup_url = format!("{base_url}/?mode=incoming&session_id={session_id}");
                if let Ok(popup_win) = WindowBuilder::new()
                    .with_title(&title)
                    .with_window_icon(crate::icon::orbidesk_window_icon())
                    .with_inner_size(LogicalSize::new(440.0, 520.0))
                    .with_resizable(false)
                    .with_always_on_top(true)
                    .with_visible(true)
                    .build(target)
                {
                    if let Ok(popup_wv) = WebViewBuilder::new()
                        .with_url(&popup_url)
                        .with_devtools(cfg!(debug_assertions))
                        .build(&popup_win)
                    {
                        popup_win.set_focus();
                        let wid = popup_win.id();
                        popups.insert(session_id, (wid, popup_win, popup_wv));
                    }
                }
            }
            Event::UserEvent(DesktopEvent::CloseIncomingPopup { session_id }) => {
                popups.remove(&session_id);
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == main_window_id {
                    if minimize_to_tray && cfg!(windows) {
                        main_window.set_visible(false);
                        is_visible = false;
                    } else {
                        popups.clear();
                        *control_flow = ControlFlow::Exit;
                    }
                } else {
                    popups.retain(|_, (wid, _, _)| *wid != window_id);
                }
            }
            _ => {}
        }
    });
}
