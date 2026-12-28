use log::warn;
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
    // Serialize explicit login/logout, but never block session queries on network I/O.
    auth_change: Mutex<()>,
    nas: Mutex<Option<NasRuntime>>,
    /// Process-wide clipboard monitor: local history capture runs from app
    /// start; NAS sync is attached per connection after NAS authentication.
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
    if let Some(device_name) = state
        .nas
        .lock()
        .await
        .as_ref()
        .map(|s| s.auth.device_name.clone())
    {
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
    let nas = state.nas.lock().await;
    let session = nas.as_ref().ok_or("Not authenticated")?;
    Ok((session.auth.server_url.clone(), session.auth.token.clone()))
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

use std::sync::Arc;
use yibovibe_core::clipboard::{set_sync_context, SyncContext};
use yibovibe_core::ws::{WsClient, WsMessage};

type WsSender = tokio::sync::mpsc::Sender<WsMessage>;

struct NasAuth {
    server_url: String,
    username: String,
    role: String,
    token: String,
    device_name: String,
    device_id: u32,
    master_key: Arc<yibovibe_core::crypto::MasterKey>,
}

struct NasRuntime {
    auth: Arc<NasAuth>,
    channel: Option<(WsSender, tauri::async_runtime::JoinHandle<()>)>,
}

impl NasRuntime {
    fn sender(&self) -> Option<WsSender> {
        self.channel
            .as_ref()
            .filter(|(tx, _)| !tx.is_closed())
            .map(|(tx, _)| tx.clone())
    }

    fn disconnect(&mut self) {
        if let Some((_, task)) = self.channel.take() {
            set_sync_context(None);
            task.abort();
        }
    }
}

impl AppState {
    async fn ws_sender(&self) -> Option<WsSender> {
        self.nas.lock().await.as_ref().and_then(NasRuntime::sender)
    }
}

async fn reconnect_sync_channel(app: &tauri::AppHandle) -> Result<(), &'static str> {
    let state = app.state::<AppState>();
    let auth = {
        let nas = state.nas.lock().await;
        let Some(session) = nas.as_ref() else {
            return Ok(());
        };
        if session.sender().is_some() {
            return Ok(());
        }
        session.auth.clone()
    };
    let (client, rx) = time::timeout(
        Duration::from_secs(5),
        WsClient::connect(&auth.server_url, &auth.token),
    )
    .await
    .map_err(|_| "WS timeout")?
    .map_err(|_| "WS unavailable")?;
    let mut nas = state.nas.lock().await;
    // A logout or another login may have completed during the handshake.
    let Some(session) = nas
        .as_mut()
        .filter(|s| Arc::ptr_eq(&s.auth, &auth) && s.sender().is_none())
    else {
        return Ok(());
    };
    session.disconnect();
    let ctx = SyncContext {
        server_url: auth.server_url.clone(),
        token: auth.token.clone(),
        master_key: auth.master_key.clone(),
        ws_tx: client.tx.clone(),
        device_label: auth.device_name.clone(),
    };
    set_sync_context(Some(ctx.clone()));
    let monitor = state.clipboard_monitor.clone();
    let handle = app.clone();
    let own = client.tx.downgrade();
    let task = tauri::async_runtime::spawn(async move {
        monitor.receive(rx, ctx).await;
        let state = handle.state::<AppState>();
        let mut nas = state.nas.lock().await;
        if let Some(session) = nas.as_mut() {
            if let (Some((current, _)), Some(own)) = (&session.channel, own.upgrade()) {
                if current.same_channel(&own) {
                    session.channel = None;
                    set_sync_context(None);
                }
            }
        }
    });
    session.channel = Some((client.tx, task));
    Ok(())
}

fn spawn_sync_channel_guard(app_handle: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            time::sleep(Duration::from_secs(30)).await;
            if let Err(err) = reconnect_sync_channel(&app_handle).await {
                warn!("[SyncChannel] Reconnect failed: {}", err);
            }
        }
    });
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
            auth_change: Mutex::new(()),
            nas: Mutex::new(None),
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
            cmd_engineering::get_nas_session,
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
