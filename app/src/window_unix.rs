use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use nup_host_logic::{OrbSettingsStore, ScreenEdge};
use serde_json::{Value, json};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::http::{Response, StatusCode};
use wry::{DragDropEvent, WebViewBuilder};

use crate::assets;
use crate::backdrop::{self, SystemAppearanceState};
use crate::ipc::{
    IpcRouter, IpcSink, WindowCommand, apply_orb_settings_update, build_orb_settings_reply,
    run_extract_single_file_worker,
};

#[derive(Debug)]
enum UserEvent {
    SendJson(String),
    WebMessage(String),
    WindowCmd(WindowCommand),
}

struct WebViewSink {
    proxy: EventLoopProxy<UserEvent>,
}

impl IpcSink for WebViewSink {
    fn send_json(&self, value: Value) {
        let _ = self
            .proxy
            .send_event(UserEvent::SendJson(value.to_string()));
    }

    fn dispatch_window(&self, cmd: WindowCommand) {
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

fn push_system_appearance(sink: &Arc<dyn IpcSink>, appearance: SystemAppearanceState, theme: &str) {
    sink.send_json(json!({
        "type": "system_appearance",
        "reducedMotion": appearance.reduced_motion,
        "highContrast": appearance.high_contrast,
        "transparencyEnabled": appearance.transparency_enabled,
        "theme": theme
    }));
}

pub fn run_app(
    initial_file_path: Option<String>,
    auto_extract_files: Vec<String>,
    _startup_mode_override: Option<String>,
) -> Result<(), String> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let mut settings = OrbSettingsStore::load(None);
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
    let router = Arc::new(IpcRouter::new(
        Arc::clone(&sink),
        initial_file_path,
        auto_extract_files,
    ));

    let proxy_ipc = proxy.clone();
    let proxy_drop = proxy.clone();

    let webview = WebViewBuilder::new()
        .with_initialization_script(IPC_SHIM_SCRIPT)
        .with_custom_protocol("nup".into(), |_webview_id, request| {
            let path = request.uri().path().trim_start_matches('/');
            let asset_path = if path.is_empty() { "index.html" } else { path };
            match assets::get_asset(asset_path) {
                Some((bytes, mime)) => Response::builder()
                    .status(StatusCode::OK)
                    .header("Content-Type", mime)
                    .body(Cow::<'static, [u8]>::Owned(bytes))
                    .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"".as_slice()))),
                None => Response::builder()
                    .status(StatusCode::NOT_FOUND)
                    .body(Cow::Borrowed(b"Not Found".as_slice()))
                    .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"".as_slice()))),
            }
        })
        .with_ipc_handler(move |req| {
            let _ = proxy_ipc.send_event(UserEvent::WebMessage(req.body().to_string()));
        })
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                let strs: Vec<String> = paths
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                if !strs.is_empty() {
                    let _ =
                        proxy_drop.send_event(UserEvent::WindowCmd(WindowCommand::FileDropped {
                            target: "extract".to_string(),
                            paths: strs,
                        }));
                }
            }
            false
        })
        .with_url("nup://localhost/index.html")
        .build(&window)
        .map_err(|e| format!("Failed to initialize WebView: {e}"))?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                router.cancel_all();
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(user_event) => match user_event {
                UserEvent::SendJson(json_str) => {
                    let script = format!("window.__nupReceiveIpcMessage({json_str});");
                    let _ = webview.evaluate_script(&script);
                }
                UserEvent::WebMessage(body) => {
                    router.handle_message(&body, Vec::new());
                }
                UserEvent::WindowCmd(cmd) => match cmd {
                    WindowCommand::WindowClose => {
                        router.cancel_all();
                        *control_flow = ControlFlow::Exit;
                    }
                    WindowCommand::OrbCollapse => {
                        window.set_minimized(true);
                    }
                    WindowCommand::OrbExpand => {
                        window.set_minimized(false);
                        window.set_focus();
                    }
                    WindowCommand::WindowToggleMaximize => {
                        let next = !window.is_maximized();
                        window.set_maximized(next);
                        sink.send_json(json!({
                            "type": "window_maximized_changed",
                            "maximized": next
                        }));
                    }
                    WindowCommand::WindowDragStart => {
                        let _ = window.drag_window();
                    }
                    WindowCommand::OrbDragStart
                    | WindowCommand::OrbDragMove
                    | WindowCommand::OrbDragEnd
                    | WindowCommand::UpdateTooltip(_) => {}
                    WindowCommand::GetOrbSettings { reply_id } => {
                        push_system_appearance(&sink, appearance, &settings.theme);
                        let reply = build_orb_settings_reply(
                            &reply_id,
                            &settings,
                            ScreenEdge::Right,
                            "expanded",
                            Some(appearance),
                        );
                        sink.send_json(reply);
                    }
                    WindowCommand::ThemeOrSettingsChanged {
                        launch_mode,
                        theme,
                        reply_id,
                    } => {
                        let theme_changed =
                            apply_orb_settings_update(&mut settings, launch_mode, theme.as_deref());
                        if theme_changed {
                            push_system_appearance(&sink, appearance, &settings.theme);
                        }
                        let reply = build_orb_settings_reply(
                            &reply_id,
                            &settings,
                            ScreenEdge::Right,
                            "expanded",
                            None,
                        );
                        sink.send_json(reply);
                    }
                    WindowCommand::BrowseFile { reply_id } => {
                        let picked = rfd::FileDialog::new()
                            .set_title("Select Nintendo Switch NUP Container")
                            .add_filter("NUP Game Containers (*.nup)", &["nup"])
                            .add_filter("All files (*.*)", &["*"])
                            .pick_file();
                        sink.send_json(json!({
                            "id": reply_id,
                            "action": "browse_file_result",
                            "success": picked.is_some(),
                            "path": picked.map(|p| p.to_string_lossy().into_owned())
                        }));
                    }
                    WindowCommand::BrowseFolder { reply_id } => {
                        let picked = rfd::FileDialog::new()
                            .set_title("Select Destination Extraction Folder")
                            .pick_folder();
                        sink.send_json(json!({
                            "id": reply_id,
                            "action": "browse_folder_result",
                            "success": picked.is_some(),
                            "path": picked.map(|p| p.to_string_lossy().into_owned())
                        }));
                    }
                    WindowCommand::BrowsePackFolder { reply_id } => {
                        let picked = rfd::FileDialog::new()
                            .set_title("Select Game Folder to Pack into .NUP")
                            .pick_folder();
                        let name = picked
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned());
                        sink.send_json(json!({
                            "id": reply_id,
                            "action": "browse_pack_folder_result",
                            "success": picked.is_some(),
                            "path": picked.map(|p| p.to_string_lossy().into_owned()),
                            "name": name
                        }));
                    }
                    WindowCommand::BrowsePackOutput {
                        reply_id,
                        default_name,
                    } => {
                        let fname = if default_name.to_ascii_lowercase().ends_with(".nup") {
                            default_name
                        } else {
                            format!("{default_name}.nup")
                        };
                        let picked = rfd::FileDialog::new()
                            .set_title("Save .NUP Container As")
                            .set_file_name(&fname)
                            .add_filter("NUP Container (*.nup)", &["nup"])
                            .add_filter("All files (*.*)", &["*"])
                            .save_file();
                        sink.send_json(json!({
                            "id": reply_id,
                            "action": "browse_pack_output_result",
                            "success": picked.is_some(),
                            "path": picked.map(|p| p.to_string_lossy().into_owned())
                        }));
                    }
                    WindowCommand::ExtractSingleFile {
                        reply_id,
                        nup_path,
                        file_index,
                        suggested_name,
                    } => {
                        let picked = rfd::FileDialog::new()
                            .set_title(format!("Save {suggested_name} As"))
                            .set_file_name(&suggested_name)
                            .add_filter("All files (*.*)", &["*"])
                            .save_file();
                        match picked {
                            Some(dest) => {
                                run_extract_single_file_worker(
                                    Arc::clone(&sink),
                                    reply_id,
                                    nup_path,
                                    file_index,
                                    dest.to_string_lossy().into_owned(),
                                );
                            }
                            None => {
                                sink.send_json(json!({
                                    "id": reply_id,
                                    "action": "extract_single_file_result",
                                    "success": false,
                                    "cancelled": true
                                }));
                            }
                        }
                    }
                    WindowCommand::FileDropped { target, paths } => {
                        let mut dropped_nups: Vec<String> = Vec::new();
                        let mut dropped_folder: Option<String> = None;
                        for p in paths {
                            let pb = PathBuf::from(&p);
                            if pb.is_file() && p.to_ascii_lowercase().ends_with(".nup") {
                                if !dropped_nups
                                    .iter()
                                    .any(|existing| existing.eq_ignore_ascii_case(&p))
                                {
                                    dropped_nups.push(p);
                                }
                                continue;
                            }
                            if pb.is_dir() && dropped_folder.is_none() {
                                dropped_folder = Some(p);
                            }
                        }
                        if dropped_nups.len() > 1 {
                            sink.send_json(json!({
                                "type": "batch_extract_dropped_files",
                                "files": dropped_nups
                            }));
                        } else if let Some(nup) = dropped_nups.into_iter().next() {
                            sink.send_json(json!({
                                "type": "load_dropped_file",
                                "filePath": nup
                            }));
                        } else if let Some(folder) = dropped_folder
                            && target == "pack"
                        {
                            sink.send_json(json!({
                                "type": "load_dropped_pack_folder",
                                "folderPath": folder
                            }));
                        }
                    }
                },
            },
            _ => {}
        }
    });
}
