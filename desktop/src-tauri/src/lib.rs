use log::{info, warn};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};
use tokio::sync::Mutex;
use tokio::time::{self, Duration};

mod probe;

// ── Extracted command modules (see corresponding cmd_*.rs) ──
mod cmd_admin;
mod cmd_clipboard;
mod cmd_credentials;
mod cmd_engineering;
mod cmd_flowsync;
mod cmd_probe;
mod cmd_rules;
mod cmd_settings;
mod cmd_window;

pub use cmd_settings::{DesktopBuildLabel, SettingsPayload};

#[tauri::command]
fn set_brand_language(app: tauri::AppHandle, chinese: bool) -> tauri::Result<()> {
    let name = if chinese { "拾巧 · YiboKit" } else { "YiboKit" };
    if let Some(window) = app.get_webview_window("main") {
        let suffix = if app.config().identifier == "com.yibovibe.desktop.sim2" {
            " Sim 2"
        } else {
            ""
        };
        window.set_title(&format!("{name}{suffix}"))?;
    }
    if let Some(tray) = app.tray_by_id("main") {
        tray.set_tooltip(Some(name))?;
    }
    Ok(())
}

const MAIN_WINDOW_DEFAULT_WIDTH: f64 = 1440.0;
const MAIN_WINDOW_DEFAULT_HEIGHT: f64 = 900.0;
const START_MINIMIZED_ARG: &str = "--minimized";

// ── Global lazy statics ──
lazy_static::lazy_static! {
    pub(crate) static ref LAST_HINT_ANCHOR: std::sync::Mutex<(i32, i32)> = std::sync::Mutex::new((0, 0));
    pub(crate) static ref HINT_WINDOW_CFG: std::sync::Mutex<(i32, i32, i32, i32, i32)> = std::sync::Mutex::new((0, -1, -1, 0, 20));
}

// ── Shared state struct ──
pub struct AppState {
    pub is_connected: Mutex<bool>,
    pub ws_tx: Mutex<Option<tokio::sync::mpsc::Sender<yibovibe_core::ws::WsMessage>>>,
    pub runtime_server_url: Mutex<Option<String>>,
    pub runtime_username: Mutex<Option<String>>,
    pub runtime_device_name: Mutex<Option<String>>,
    pub runtime_remote_device_id: Mutex<Option<u32>>,
    pub persistent_device_fingerprint: Mutex<Option<String>>,
    pub runtime_device_fingerprint: Mutex<Option<String>>,
    pub runtime_access_token: Mutex<Option<String>>,
    pub runtime_role: Mutex<Option<String>>,
    /// E2EE master key for clipboard sync, derived at login; kept so the
    /// background guard can re-attach sync after a WebSocket drop.
    pub runtime_master_key: Mutex<Option<std::sync::Arc<yibovibe_core::crypto::MasterKey>>>,
    /// Broker task draining the current NAS WebSocket (aborted on logout).
    pub sync_broker: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Process-wide clipboard monitor: local history capture runs from app
    /// start; NAS sync is attached per connection via `attach_clipboard_sync`.
    pub clipboard_monitor: std::sync::Arc<yibovibe_core::clipboard::ClipboardMonitor>,
}

// ── Shared types ──
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterDevice {
    pub id: String,
    pub name: String,
    pub is_online: bool,
    pub is_local: bool,
    pub device_type: String,
}

// ═══════════════════════════════════════════════════════════════════════════
// Shared helper functions — used by cmd_*.rs modules
// ═══════════════════════════════════════════════════════════════════════════

pub(crate) fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub(crate) async fn resolve_runtime_device_name(state: &tauri::State<'_, AppState>) -> String {
    if let Some(device_name) = state.runtime_device_name.lock().await.clone() {
        let trimmed = device_name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(instance_tag) = std::env::var("YIBOFLOW_INSTANCE_TAG") {
        let trimmed = instance_tag.trim();
        if !trimmed.is_empty() {
            return format!("YiboKit-{trimmed}");
        }
    }
    "YiboKit Desktop Native".to_string()
}

pub(crate) fn resolve_runtime_device_fingerprint(base_fingerprint: &str) -> String {
    let instance_tag = std::env::var("YIBOFLOW_INSTANCE_TAG")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    match instance_tag {
        Some(tag) => format!("{base_fingerprint}::{tag}"),
        None => base_fingerprint.to_string(),
    }
}

pub(crate) async fn require_runtime_server_auth(
    state: &tauri::State<'_, AppState>,
) -> Result<(String, String), String> {
    let token = state
        .runtime_access_token
        .lock()
        .await
        .clone()
        .ok_or("Not authenticated".to_string())?;
    let server_url = state
        .runtime_server_url
        .lock()
        .await
        .clone()
        .ok_or("Not connected to server".to_string())?;
    Ok((server_url, token))
}

pub(crate) fn sanitize_stage_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "flowsync-object".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn unique_path(root: &Path, preferred_name: &str) -> PathBuf {
    let candidate = root.join(preferred_name);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(preferred_name)
        .file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or("flowsync-object");
    let ext = Path::new(preferred_name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("");
    for idx in 2..1000 {
        let name = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let next = root.join(name);
        if !next.exists() {
            return next;
        }
    }
    root.join(format!("{stem}-{}", uuid::Uuid::new_v4()))
}

pub(crate) fn stage_expire_at_ms(ttl_seconds: i32) -> i64 {
    current_unix_ms() + (ttl_seconds.max(0) as i64 * 1000)
}

pub(crate) fn normalize_main_window_size(window: &tauri::WebviewWindow) {
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        if window.is_maximized().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
            return;
        }
        let Ok(size) = window.inner_size() else {
            return;
        };
        if (size.width as f64) < MAIN_WINDOW_DEFAULT_WIDTH
            || (size.height as f64) < MAIN_WINDOW_DEFAULT_HEIGHT
        {
            let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
                MAIN_WINDOW_DEFAULT_WIDTH,
                MAIN_WINDOW_DEFAULT_HEIGHT,
            )));
            let _ = window.center();
        }
    });
}

pub(crate) fn refresh_hint_window_cfg() {
    let cfg = yibovibe_core::config::GLOBAL_CONFIG.read().unwrap();
    let mut hint_cfg = HINT_WINDOW_CFG.lock().unwrap();
    *hint_cfg = (
        cfg.hint_window.pos_type,
        cfg.hint_window.fixed_x,
        cfg.hint_window.fixed_y,
        cfg.hint_window.offset_x,
        cfg.hint_window.offset_y,
    );
}

pub(crate) fn parse_feature(s: &str) -> Result<yibovibe_core::rules::Feature, String> {
    match s.to_lowercase().as_str() {
        "flowsnap" => Ok(yibovibe_core::rules::Feature::FlowSnap),
        "flowhint" => Ok(yibovibe_core::rules::Feature::FlowHint),
        "flowsync" => Ok(yibovibe_core::rules::Feature::FlowSync),
        "flowkeys" => Ok(yibovibe_core::rules::Feature::FlowKeys),
        _ => Err(format!("Unknown feature: {}", s)),
    }
}

pub(crate) fn ensure_history_runtime_ready() -> Result<(), String> {
    if yibovibe_core::flow_store::FLOW_STORE_MANAGER
        .read()
        .unwrap()
        .is_some()
        || yibovibe_core::cache::HISTORY_MANAGER
            .read()
            .unwrap()
            .is_some()
    {
        return Ok(());
    }
    yibovibe_core::cache::init_cache_and_history()
}

pub(crate) fn format_size_bytes(size_bytes: i64) -> String {
    let size = size_bytes.max(0) as f64;
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    if size >= GB {
        format!("{:.2} GB", size / GB)
    } else if size >= MB {
        format!("{:.2} MB", size / MB)
    } else if size >= KB {
        format!("{:.2} KB", size / KB)
    } else {
        format!("{} B", size as i64)
    }
}

pub(crate) fn build_flow_object_preview(
    record: &yibovibe_core::flow_store::FlowHistoryEntryRecord,
) -> Result<serde_json::Value, String> {
    match record.entry.entry_type.as_str() {
        "text" => {
            let path = record
                .local_storage_path
                .clone()
                .ok_or("Local content path missing")?;
            let content =
                std::fs::read_to_string(&path).map_err(|e| format!("Failed to read: {}", e))?;
            Ok(serde_json::json!({"type": "text", "content": content}))
        }
        "image" => {
            let path = record
                .local_storage_path
                .clone()
                .ok_or("Local content path missing")?;
            let data = std::fs::read(&path).map_err(|e| format!("Failed to read: {}", e))?;
            if data.len() < 16 {
                return Err("Invalid image cache data".into());
            }
            let w = u64::from_le_bytes(data[0..8].try_into().unwrap()) as u32;
            let h = u64::from_le_bytes(data[8..16].try_into().unwrap()) as u32;
            use base64::{engine::general_purpose::STANDARD, Engine as _};
            if let Some(img_buffer) = image::RgbaImage::from_raw(w, h, data[16..].to_vec()) {
                let mut buf = std::io::Cursor::new(Vec::new());
                if image::DynamicImage::ImageRgba8(img_buffer)
                    .write_to(&mut buf, image::ImageFormat::Png)
                    .is_ok()
                {
                    return Ok(
                        serde_json::json!({"type": "image", "content": format!("data:image/png;base64,{}", STANDARD.encode(buf.into_inner())), "width": w, "height": h}),
                    );
                }
            }
            Err("Failed to decode image".into())
        }
        _ => Ok(
            serde_json::json!({"type": record.entry.entry_type, "preview": record.entry.preview}),
        ),
    }
}
pub(crate) fn dismiss_hint_window_internal() {
    yibovibe_core::hook_manager::dismiss_hint();
}

// ── Sync channel (NAS WebSocket used by FlowSync / device presence) ──

/// Re-establishes the NAS WebSocket when it dropped, so FlowSync offers,
/// history requests and server-side device presence keep working.
pub(crate) async fn reconnect_sync_channel(app: &tauri::AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    if state.ws_tx.lock().await.is_some() {
        return Ok(());
    }
    let server_url = state
        .runtime_server_url
        .lock()
        .await
        .clone()
        .ok_or("missing runtime server url".to_string())?;
    let access_token = state
        .runtime_access_token
        .lock()
        .await
        .clone()
        .ok_or("missing runtime access token".to_string())?;
    let (ws_client, ws_rx) = yibovibe_core::ws::WsClient::connect(&server_url, &access_token)
        .await
        .map_err(|e| format!("websocket reconnect failed: {e}"))?;
    *state.is_connected.lock().await = true;
    *state.ws_tx.lock().await = Some(ws_client.tx.clone());
    attach_clipboard_sync(app, ws_client.tx.clone(), ws_rx).await;
    info!("[SyncChannel] Reconnected NAS sync channel.");
    Ok(())
}

/// Wires a freshly opened NAS WebSocket into clipboard sync: inbound messages
/// go to the clipboard monitor's receiver, and outbound sync uses the stored
/// master key. Without a master key (no password-based login in this process)
/// only presence / FlowSync offers work; clipboard E2EE sync stays off.
pub(crate) async fn attach_clipboard_sync(
    app: &tauri::AppHandle,
    ws_tx: tokio::sync::mpsc::Sender<yibovibe_core::ws::WsMessage>,
    ws_rx: tokio::sync::mpsc::Receiver<yibovibe_core::ws::WsMessage>,
) {
    let state = app.state::<AppState>();
    let (clipboard_tx, clipboard_rx) = tokio::sync::mpsc::channel(100);
    let broker = spawn_ws_broker(ws_rx, clipboard_tx, ws_tx.downgrade(), app.clone());
    if let Some(old) = state.sync_broker.lock().await.replace(broker) {
        old.abort();
    }
    state.clipboard_monitor.start_receiving(clipboard_rx);

    let master_key = state.runtime_master_key.lock().await.clone();
    let server_url = state.runtime_server_url.lock().await.clone();
    let token = state.runtime_access_token.lock().await.clone();
    match (master_key, server_url, token) {
        (Some(master_key), Some(server_url), Some(token)) => {
            let device_label = resolve_runtime_device_name(&state).await;
            yibovibe_core::clipboard::set_sync_context(Some(
                yibovibe_core::clipboard::SyncContext {
                    server_url,
                    token,
                    master_key,
                    ws_tx,
                    device_label,
                },
            ));
        }
        _ => {
            warn!("[SyncChannel] No master key in this session; clipboard sync not attached.");
            yibovibe_core::clipboard::set_sync_context(None);
        }
    }
}

/// Stops clipboard sync for the current connection (logout). Local history
/// capture keeps running.
pub(crate) async fn detach_clipboard_sync(state: &tauri::State<'_, AppState>) {
    yibovibe_core::clipboard::set_sync_context(None);
    if let Some(broker) = state.sync_broker.lock().await.take() {
        broker.abort();
    }
    *state.runtime_master_key.lock().await = None;
}

pub(crate) fn spawn_sync_channel_guard(app_handle: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = time::interval(Duration::from_secs(30));
        loop {
            ticker.tick().await;
            let state = app_handle.state::<AppState>();
            if state.runtime_access_token.lock().await.is_none() {
                continue;
            }
            if let Err(err) = reconnect_sync_channel(&app_handle).await {
                warn!("[SyncChannel] Reconnect failed: {}", err);
            }
        }
    });
}

/// Drains inbound NAS WebSocket messages, forwards them to the clipboard /
/// FlowSync channel, and clears the connection state when the stream ends.
fn spawn_ws_broker(
    ws_rx: tokio::sync::mpsc::Receiver<yibovibe_core::ws::WsMessage>,
    clipboard_tx: tokio::sync::mpsc::Sender<yibovibe_core::ws::WsMessage>,
    own_ws_tx: tokio::sync::mpsc::WeakSender<yibovibe_core::ws::WsMessage>,
    app_handle: tauri::AppHandle,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut rx = ws_rx;
        while let Some(msg) = rx.recv().await {
            let _ = clipboard_tx.send(msg).await;
        }

        // Only tear down state that still belongs to this connection; a newer
        // login may already have replaced it.
        let state = app_handle.state::<AppState>();
        let mut ws_tx = state.ws_tx.lock().await;
        let is_current = match (ws_tx.as_ref(), own_ws_tx.upgrade()) {
            (Some(current), Some(own)) => current.same_channel(&own),
            _ => false,
        };
        if is_current {
            *ws_tx = None;
            *state.is_connected.lock().await = false;
            yibovibe_core::clipboard::set_sync_context(None);
        }
        info!("[WS Broker] WS receive stream ended, broker shutting down");
    })
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// run() — Application entry point
// ═══════════════════════════════════════════════════════════════════════════

pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    yibovibe_core::local_auth::load_session();
    yibovibe_core::dictionary::init_and_load_dictionaries();
    yibovibe_core::dictionary::load_freq_cache();
    if let Err(e) = yibovibe_core::cache::init_cache_and_history() {
        log::error!("Failed to initialize clipboard history: {}", e);
    }
    yibovibe_core::key_profiles::reload();
    #[cfg(target_os = "windows")]
    yibovibe_core::hook_manager::start_global_hook();

    let is_elevated_relaunch = std::env::args().any(|arg| arg == "--elevated-relaunch");
    let start_minimized = std::env::args_os().any(|arg| arg == START_MINIMIZED_ARG);
    let debug_mode_enabled = yibovibe_core::config::GLOBAL_CONFIG
        .read()
        .map(|cfg| cfg.debug_mode)
        .unwrap_or(false);
    let allow_multi_instance = std::env::var("YIBOFLOW_ALLOW_MULTI_INSTANCE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
        || debug_mode_enabled
        || is_elevated_relaunch;

    // Clipboard capture feeds the UI through this channel ("clipboard-event").
    let (clipboard_ui_tx, mut clipboard_ui_rx) =
        tokio::sync::mpsc::channel::<yibovibe_core::clipboard::ClipboardEvent>(100);
    let clipboard_monitor = std::sync::Arc::new(
        yibovibe_core::clipboard::ClipboardMonitor::new(Some(clipboard_ui_tx)),
    );
    let startup_monitor = clipboard_monitor.clone();

    let context = tauri::generate_context!();
    // Keep the existing Windows Run value instead of registering a second startup entry.
    let startup_name = if context.config().identifier == "com.yibovibe.desktop.sim2" {
        "YiboVibe Desktop Sim 2"
    } else {
        "YiboVibe Desktop"
    };
    let builder = tauri::Builder::default()
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_denylist(&["hint"])
                // Setup restores the geometry and controls startup visibility.
                .skip_initial_state("main")
                .build(),
        )
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name(startup_name)
                .arg(START_MINIMIZED_ARG)
                .build(),
        )
        .manage(AppState {
            is_connected: Mutex::new(false),
            ws_tx: Mutex::new(None),
            runtime_server_url: Mutex::new(None),
            runtime_username: Mutex::new(None),
            runtime_device_name: Mutex::new(None),
            runtime_remote_device_id: Mutex::new(None),
            persistent_device_fingerprint: Mutex::new(None),
            runtime_device_fingerprint: Mutex::new(None),
            runtime_access_token: Mutex::new(None),
            runtime_role: Mutex::new(None),
            runtime_master_key: Mutex::new(None),
            sync_broker: Mutex::new(None),
            clipboard_monitor,
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init());

    let builder = if allow_multi_instance {
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !args.iter().any(|arg| arg == START_MINIMIZED_ARG) {
                show_main_window(app);
            }
        }))
    };

    builder
        .setup(move |app| {
            // Local clipboard history works without NAS login; sync attaches later.
            let emit_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(evt) = clipboard_ui_rx.recv().await {
                    let _ = emit_handle.emit("clipboard-event", evt);
                }
            });
            tauri::async_runtime::spawn(async move {
                startup_monitor.start_monitoring();
            });
            spawn_sync_channel_guard(app.handle().clone());
            tauri::async_runtime::spawn(probe::autostart_proxy_if_configured());

            use tauri::menu::{Menu, MenuItem};
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let show_i = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;

            let _tray = TrayIconBuilder::with_id("main")
                .tooltip("拾巧 · YiboKit")
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => {
                        std::process::exit(0);
                    }
                    "show" => {
                        show_main_window(app);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            let main_window = app.get_webview_window("main").unwrap();
            {
                use tauri_plugin_window_state::{StateFlags, WindowExt};
                let _ = main_window.restore_state(StateFlags::all() - StateFlags::VISIBLE);
            }
            normalize_main_window_size(&main_window);
            let _ = main_window.show();
            if start_minimized {
                let _ = main_window.minimize();
            }
            let window_clone = main_window.clone();
            main_window.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    use tauri_plugin_window_state::{AppHandleExt, StateFlags};
                    let _ = window_clone
                        .app_handle()
                        .save_window_state(StateFlags::all());
                    window_clone.hide().unwrap();
                    api.prevent_close();
                }
            });

            // Create Hint window
            let hint_win = tauri::WebviewWindowBuilder::new(
                app,
                "hint",
                tauri::WebviewUrl::App("/#/hint".into()),
            )
            .title("FlowHint")
            .inner_size(300.0, 280.0)
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .visible(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .shadow(false)
            .build()
            .unwrap();

            #[cfg(target_os = "windows")]
            {
                use windows::Win32::UI::WindowsAndMessaging::{
                    GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
                    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                };
                let raw_hwnd = hint_win.hwnd().unwrap();
                let hwnd = windows::Win32::Foundation::HWND(raw_hwnd.0 as *mut _);
                unsafe {
                    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                    let new_style = (ex_style | 0x08000000i32 | 0x00000080i32) & !0x00000020i32;
                    SetWindowLongW(hwnd, GWL_EXSTYLE, new_style);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
                    );
                }
            }

            // Hint event bridge
            let (hint_tx, hint_rx) = std::sync::mpsc::channel();
            yibovibe_core::hook_manager::set_hint_tx(hint_tx);
            refresh_hint_window_cfg();
            let app_handle = app.handle().clone();
            #[cfg(target_os = "windows")]
            let hint_hwnd_raw = {
                let raw = hint_win.hwnd().unwrap();
                raw.0 as isize
            };
            std::thread::spawn(move || {
                use yibovibe_core::hook_manager::HintEvent;
                while let Ok(event) = hint_rx.recv() {
                    let ev_clone = event.clone();
                    let app_handle_inner = app_handle.clone();
                    let _ = app_handle.run_on_main_thread(move || {
                        #[cfg(target_os = "windows")]
                        {
                            let hint_hwnd =
                                windows::Win32::Foundation::HWND(hint_hwnd_raw as *mut _);
                            use windows::Win32::UI::WindowsAndMessaging::{
                                SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE,
                                SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
                            };
                            match &ev_clone {
                                HintEvent::Show {
                                    candidates, x, y, ..
                                } => {
                                    let visible_count = candidates.len().min(8) as i32;
                                    let (_, _, _, _, _) = *HINT_WINDOW_CFG.lock().unwrap();
                                    let mut pos_x = *x;
                                    let mut pos_y = *y;
                                    // Clamp to screen
                                    unsafe {
                                        let _ = SetWindowPos(
                                            hint_hwnd,
                                            Some(HWND_TOPMOST),
                                            pos_x,
                                            pos_y,
                                            300,
                                            68 + visible_count * 34,
                                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                        );
                                        let _ = ShowWindow(hint_hwnd, SW_SHOWNOACTIVATE);
                                    }
                                }
                                HintEvent::Hide => unsafe {
                                    let _ = ShowWindow(hint_hwnd, SW_HIDE);
                                },
                                _ => {}
                            }
                        }
                    });
                    let _ = app_handle.emit("hint-event", event);
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_brand_language,
            // ── Engineering ──
            cmd_engineering::register_engine,
            cmd_engineering::connect_engine,
            cmd_engineering::reconnect_engine,
            cmd_credentials::has_saved_credential,
            cmd_credentials::save_credential,
            cmd_credentials::delete_saved_credential,
            cmd_engineering::logout_engine,
            cmd_engineering::get_user_role,
            // ── Probe ──
            cmd_probe::get_probe_config,
            cmd_probe::save_probe_config,
            cmd_probe::test_probe_credential,
            cmd_probe::test_probe_route,
            cmd_probe::list_probe_credential_models,
            cmd_probe::list_probe_route_models,
            cmd_probe::start_probe_proxy,
            cmd_probe::stop_probe_proxy,
            cmd_probe::get_probe_dashboard,
            cmd_probe::clear_probe_logs,
            // ── Settings ──
            cmd_settings::get_app_config,
            cmd_settings::get_settings,
            cmd_settings::update_settings,
            cmd_settings::get_flowsync_auto_sync_prefs,
            cmd_settings::set_flowsync_auto_sync_prefs,
            cmd_settings::set_dictionary_order,
            cmd_settings::change_local_password,
            cmd_settings::rename_local_account,
            cmd_settings::export_config,
            cmd_settings::import_config,
            cmd_settings::get_all_dictionaries,
            cmd_settings::save_dictionary,
            cmd_settings::delete_dictionary,
            cmd_settings::regenerate_device_fingerprint,
            cmd_settings::get_desktop_build_label,
            // ── Window / Hint ──
            cmd_window::get_window_under_cursor,
            cmd_window::start_app_picker,
            cmd_window::diagnose_flowhint,
            cmd_window::get_key_profiles,
            cmd_window::save_key_profiles,
            cmd_window::accept_hint_candidate,
            cmd_window::dismiss_hint_window,
            cmd_window::update_hint_position,
            cmd_window::move_hint_window,
            cmd_window::reset_hint_position,
            cmd_window::set_hint_window_mode,
            // ── Clipboard / History ──
            cmd_clipboard::read_clipboard_content,
            cmd_clipboard::write_to_clipboard,
            cmd_clipboard::write_image_to_clipboard,
            cmd_clipboard::init_clipboard_history,
            cmd_clipboard::query_history,
            cmd_clipboard::search_history,
            cmd_clipboard::copy_history_to_clipboard,
            cmd_clipboard::delete_history,
            cmd_clipboard::clear_history,
            cmd_clipboard::toggle_history_pin,
            cmd_clipboard::get_cache_stats,
            cmd_clipboard::set_cache_dir,
            cmd_clipboard::set_cache_max_size,
            cmd_clipboard::get_history_content,
            cmd_clipboard::pull_today_history,
            // ── FlowSync ──
            cmd_flowsync::get_flowsync_runtime_state,
            cmd_flowsync::get_flowsync_diagnostics,
            cmd_flowsync::set_flowsync_receive_only_mode,
            cmd_flowsync::get_cluster_devices,
            cmd_flowsync::list_flowsync_online_devices,
            cmd_flowsync::get_vault_sync_status,
            cmd_flowsync::resolve_sync_conflict,
            cmd_flowsync::create_flowsync_entry_from_path,
            cmd_flowsync::get_flowsync_entry_transfer_state,
            cmd_flowsync::download_flowsync_entry,
            cmd_flowsync::push_flowsync_entry_to_device,
            cmd_flowsync::upload_flowsync_entry_to_nas,
            cmd_flowsync::list_my_flowsync_staged_objects,
            cmd_flowsync::delete_my_flowsync_staged_object,
            cmd_flowsync::list_my_flowsync_share_links,
            cmd_flowsync::create_flowsync_share_link,
            cmd_flowsync::disable_my_flowsync_share_link,
            cmd_flowsync::get_flowsync_staging_preferences,
            cmd_flowsync::set_flowsync_staging_preferences,
            // ── FlowRules ──
            cmd_rules::get_flow_rules,
            cmd_rules::set_default_rules,
            cmd_rules::upsert_app_rule,
            cmd_rules::remove_app_rule,
            cmd_rules::toggle_app_feature,
            cmd_rules::toggle_default_feature,
            // ── Admin ──
            cmd_admin::admin_list_users,
            cmd_admin::admin_update_user_status,
            cmd_admin::admin_delete_user,
            cmd_admin::admin_reset_password,
            cmd_admin::admin_list_devices,
            cmd_admin::admin_kick_device,
            cmd_admin::admin_delete_user_vault,
            cmd_admin::admin_get_flowsync_staging_policy,
            cmd_admin::admin_update_flowsync_staging_policy,
        ])
        .run(context)
        .expect("error while running tauri application");
}
