use anyhow::Result;
use orbidesk_platform::tray::{spawn_tray, TrayAction};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

/// Launch the lightweight native Rust window backed by WebView2 (zero Electron),
/// with a native System Tray icon so closing or starting with `--background`
/// keeps Orbidesk listening cleanly in the background.
pub fn launch_window(
    url: &str,
    peer_id: &str,
    start_hidden: bool,
    minimize_to_tray: bool,
) -> Result<()> {
    let event_loop = EventLoopBuilder::<TrayAction>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Orbidesk — E2EE Remote Desktop")
        .with_inner_size(LogicalSize::new(1180.0, 740.0))
        .with_min_inner_size(LogicalSize::new(720.0, 500.0))
        .with_visible(!start_hidden)
        .build(&event_loop)?;

    let _webview = WebViewBuilder::new()
        .with_url(url)
        .with_devtools(cfg!(debug_assertions))
        .build(&window)?;

    spawn_tray(format!("Orbidesk — {peer_id}"), move |action| {
        let _ = proxy.send_event(action);
    });

    let mut is_visible = !start_hidden;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(TrayAction::ShowWindow) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
                is_visible = true;
            }
            Event::UserEvent(TrayAction::ToggleWindow) => {
                if is_visible {
                    window.set_visible(false);
                    is_visible = false;
                } else {
                    window.set_visible(true);
                    window.set_minimized(false);
                    window.set_focus();
                    is_visible = true;
                }
            }
            Event::UserEvent(TrayAction::Quit) => {
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if minimize_to_tray && cfg!(windows) {
                    window.set_visible(false);
                    is_visible = false;
                } else {
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    });
}
