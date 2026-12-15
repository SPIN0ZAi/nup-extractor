use std::path::PathBuf;
use std::sync::Arc;

use nup_host_logic::OrbSettingsStore;
use serde_json::json;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::http::{Response, StatusCode};
use wry::{DragDropEvent, WebViewBuilder};

use crate::assets;
use crate::backdrop;
use crate::ipc::{IpcRouter, IpcSink, WindowCommand, run_extract_single_file_worker};

#[derive(Debug)]
enum UserEvent {
    SendJson(String),
    WindowCmd(WindowCommand),
}

struct WebViewSink {
    proxy: EventLoopProxy<UserEvent>,
}

impl IpcSink for WebViewSink {
    fn send_json(&self, json: String) {
        let _ = self.proxy.send_event(UserEvent::SendJson(json));
    }

    fn send_window_command(&self, cmd: WindowCommand) {
        let _ = self.proxy.send_event(UserEvent::WindowCmd(cmd));
    }
}

const IPC_SHIM_SCRIPT: &str = r#"
(function() {
    if (!window.chrome) window.chrome = {};
    if (!window.chrome.webview) {
        const listeners = [];
        window.chrome.webview = {
            postMessage: function(msg) {
                const payload = typeof msg === 'string' ? msg : JSON.stringify(msg);
                if (window.ipc && window.ipc.postMessage) {
                    window.ipc.postMessage(payload);
                }
            },
            addEventListener: function(type, fn) {
                if (type === 'message' && typeof fn === 'function') {
                    listeners.push(fn);
                }
            },
            removeEventListener: function(type, fn) {
                if (type === 'message') {
                    const idx = listeners.indexOf(fn);
                    if (idx !== -1) listeners.splice(idx, 1);
                }
            }
        };
        window.__nupReceiveIpcMessage = function(data) {
            const event = { data: data };
            for (const fn of listeners) {
                try { fn(event); } catch (e) { console.error(e); }
            }
        };
    }
})();
"#;

pub fn run_app(
    initial_file_path: Option<String>,
    auto_extract_files: Vec<String>,
    _startup_mode_override: Option<String>,
) -> Result<(), String> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let settings_store = OrbSettingsStore::default();
    let _settings = settings_store.load();
    let appearance = backdrop::query_system_appearance();

    let window = WindowBuilder::new()
        .with_title("NUP Extractor")
        .with_inner_size(LogicalSize::new(1120.0, 740.0))
        .with_min_inner_size(LogicalSize::new(900.0, 600.0))
        .build(&event_loop)
        .map_err(|e| format!("Failed to create window: {e}"))?;

    let sink: Arc<dyn IpcSink> = Arc::new(WebViewSink {
        proxy: proxy.clone(),
    });
    let router = Arc::new(IpcRouter::new(Arc::clone(&sink), appearance));

    let router_ipc = Arc::clone(&router);
    let sink_drop = Arc::clone(&sink);

    let webview = WebViewBuilder::new()
        .with_initialization_script(IPC_SHIM_SCRIPT)
        .with_custom_protocol("nup".into(), |_webview_id, request| {
            let path = request.uri().path().trim_start_matches('/');
            let asset_path = if path.is_empty() { "index.html" } else { path };
            match assets::get_asset(asset_path) {
                Some((bytes, mime)) => Response::builder()
                    .status(StatusCode::OK)
                    .header("Content-Type", mime)
                    .body(bytes.to_vec().into())
                    .unwrap_or_else(|_| Response::new(Vec::new().into())),
                None => Response::builder()
                    .status(StatusCode::NOT_FOUND)
                    .body(b"Not Found".to_vec().into())
                    .unwrap_or_else(|_| Response::new(Vec::new().into())),
            }
        })
        .with_ipc_handler(move |req| {
            let router = Arc::clone(&router_ipc);
            let body = req.body().to_string();
            std::thread::spawn(move || {
                router.handle_message(&body);
            });
        })
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                let strs: Vec<String> = paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                if !strs.is_empty() {
                    let msg = json!({
                        "type": "nativeDropPaths",
                        "paths": strs,
                    });
                    sink_drop.send_json(msg.to_string());
                }
            }
            false
        })
        .with_url("nup://localhost/index.html")
        .build(&window)
        .map_err(|e| format!("Failed to initialize WebView: {e}"))?;

    if let Some(path) = initial_file_path {
        let sink_init = Arc::clone(&sink);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            let msg = json!({
                "type": "openFile",
                "filePath": path,
            });
            sink_init.send_json(msg.to_string());
        });
    } else if !auto_extract_files.is_empty() {
        let sink_auto = Arc::clone(&sink);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            for file in auto_extract_files {
                let p = PathBuf::from(&file);
                if p.exists() {
                    run_extract_single_file_worker(&p, &sink_auto);
                }
            }
        });
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(user_event) => match user_event {
                UserEvent::SendJson(json_str) => {
                    let script = format!("window.__nupReceiveIpcMessage({json_str});");
                    let _ = webview.evaluate_script(&script);
                }
                UserEvent::WindowCmd(cmd) => match cmd {
                    WindowCommand::Close => {
                        *control_flow = ControlFlow::Exit;
                    }
                    WindowCommand::Minimize => {
                        window.set_minimized(true);
                    }
                    WindowCommand::MaximizeRestore => {
                        window.set_maximized(!window.is_maximized());
                    }
                    WindowCommand::StartDrag => {
                        let _ = window.drag_window();
                    }
                    _ => {}
                },
            },
            _ => {}
        }
    });
}
