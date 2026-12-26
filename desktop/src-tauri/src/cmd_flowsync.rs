//! FlowSync commands — sync, staging, devices, transfers

use crate::AppState;
use crate::{
    current_unix_ms, ensure_history_runtime_ready, require_runtime_server_auth,
    resolve_runtime_device_name, sanitize_stage_name, stage_expire_at_ms, unique_path,
    ClusterDevice,
};
use log::info;
use yibovibe_core::api::ApiClient;

#[derive(serde::Serialize)]
pub struct FlowSyncRuntimeState {
    pub receive_only_mode: bool,
}

#[derive(serde::Serialize)]
pub struct FlowSyncDiagnostics {
    pub build_id: String,
    pub build_git_commit: String,
    pub build_git_dirty: bool,
    pub build_unix_ts: String,
    pub build_profile: String,
    pub build_target_dir: String,
    pub exe_path: String,
    pub global_dir: String,
    pub active_user_dir: String,
    pub active_user: Option<String>,
    pub is_connected: bool,
    pub receive_only_mode: bool,
    pub server_url: Option<String>,
    pub username: Option<String>,
    pub device_name: Option<String>,
    pub remote_device_id: Option<u32>,
    pub persistent_device_fingerprint: String,
    pub runtime_device_fingerprint: String,
    pub activity_total_entries: Option<i64>,
    pub activity_sample_query_count: Option<usize>,
    pub activity_query_error: Option<String>,
}

#[tauri::command]
pub fn get_flowsync_runtime_state() -> Result<FlowSyncRuntimeState, String> {
    Ok(FlowSyncRuntimeState {
        receive_only_mode: yibovibe_core::clipboard::is_receive_only_mode(),
    })
}

#[tauri::command]
pub fn set_flowsync_receive_only_mode(enabled: bool) -> Result<bool, String> {
    yibovibe_core::clipboard::set_receive_only_mode(enabled);
    Ok(enabled)
}

#[tauri::command]
pub async fn get_flowsync_diagnostics(
    state: tauri::State<'_, AppState>,
) -> Result<FlowSyncDiagnostics, String> {
    let build_id = env!("YIBOVIBE_BUILD_ID").to_string();
    let build_git_commit = env!("YIBOVIBE_BUILD_GIT_COMMIT").to_string();
    let build_git_dirty = env!("YIBOVIBE_BUILD_GIT_DIRTY") == "1";
    let build_unix_ts = env!("YIBOVIBE_BUILD_UNIX_TS").to_string();
    let build_profile = env!("YIBOVIBE_BUILD_PROFILE").to_string();
    let build_target_dir = env!("YIBOVIBE_BUILD_TARGET_DIR").to_string();

    let exe_path = std::env::current_exe()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let global_dir = yibovibe_core::backup::get_data_dir()
        .to_string_lossy()
        .to_string();
    let active_user_dir = yibovibe_core::backup::get_data_dir()
        .join("users")
        .to_string_lossy()
        .to_string();
    let active_user = state.runtime_username.lock().await.clone();
    let is_connected = *state.is_connected.lock().await;
    let server_url = state.runtime_server_url.lock().await.clone();
    let username = state.runtime_username.lock().await.clone();
    let device_name = state.runtime_device_name.lock().await.clone();
    let remote_device_id = *state.runtime_remote_device_id.lock().await;
    let persistent_fp = {
        let cfg = yibovibe_core::config::GLOBAL_CONFIG.read().unwrap();
        cfg.device_fingerprint.clone()
    };
    let runtime_fp = crate::resolve_runtime_device_fingerprint(&persistent_fp);
    let receive_only = yibovibe_core::clipboard::is_receive_only_mode();

    let (activity_total, activity_count, activity_err) = {
        let flow_store_lock = yibovibe_core::flow_store::FLOW_STORE_MANAGER
            .read()
            .unwrap();
        match flow_store_lock.as_ref() {
            Some(store) => match store.counts() {
                Ok(c) => (Some(c.0), Some(c.0 as usize), None),
                Err(e) => (None, None, Some(e)),
            },
            None => (None, None, None),
        }
    };

    Ok(FlowSyncDiagnostics {
        build_id,
        build_git_commit,
        build_git_dirty,
        build_unix_ts,
        build_profile,
        build_target_dir,
        exe_path,
        global_dir,
        active_user_dir,
        active_user,
        is_connected,
        receive_only_mode: receive_only,
        server_url,
        username,
        device_name,
        remote_device_id,
        persistent_device_fingerprint: persistent_fp,
        runtime_device_fingerprint: runtime_fp,
        activity_total_entries: activity_total,
        activity_sample_query_count: activity_count,
        activity_query_error: activity_err,
    })
}

#[tauri::command]
pub async fn get_cluster_devices(
    state: tauri::State<'_, AppState>,
    server_url: String,
    username: String,
    password: String,
) -> Result<Vec<ClusterDevice>, String> {
    if server_url.is_empty() || server_url == "local" || username.is_empty() {
        return Ok(vec![ClusterDevice {
            id: "local_win".to_string(),
            name: "本地模式".to_string(),
            is_online: true,
            is_local: true,
            device_type: "windows".to_string(),
        }]);
    }

    let config_fingerprint = {
        let cfg = yibovibe_core::config::GLOBAL_CONFIG.read().unwrap();
        cfg.device_fingerprint.clone()
    };
    let runtime_fingerprint = crate::resolve_runtime_device_fingerprint(&config_fingerprint);
    let runtime_device_name = resolve_runtime_device_name(&state).await;

    let mut client = ApiClient::new(server_url.clone());
    let login_payload = yibovibe_core::api::LoginRequest {
        username: username.clone(),
        password: password.clone(),
        device_name: runtime_device_name,
        device_type: "windows".to_string(),
        device_fingerprint: runtime_fingerprint,
    };

    let login_result = client
        .login(login_payload)
        .await
        .map_err(|e| format!("Network Connection Error: {}", e))?;
    if login_result.code != 200 || login_result.data.is_none() {
        return Err(format!("Auth Failed: {}", login_result.msg));
    }
    let d = login_result.data.unwrap();
    let access_token = d
        .get("access_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let resp_device_id = d.get("device_id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

    let devices_res = client
        .get_devices(&access_token)
        .await
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for dev in devices_res {
        out.push(ClusterDevice {
            id: dev.id.to_string(),
            name: dev.name,
            is_online: dev.is_online,
            is_local: dev.id == resp_device_id,
            device_type: dev.r#type,
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn list_flowsync_online_devices(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ClusterDevice>, String> {
    let server_url = state
        .runtime_server_url
        .lock()
        .await
        .clone()
        .ok_or("FlowSync is not connected to a remote server")?;
    let access_token = state
        .runtime_access_token
        .lock()
        .await
        .clone()
        .ok_or("FlowSync access token is unavailable")?;
    let local_device_id = *state.runtime_remote_device_id.lock().await;

    let client = ApiClient::new(server_url);
    let devices = client
        .get_devices(&access_token)
        .await
        .map_err(|e| e.to_string())?;
    Ok(devices
        .into_iter()
        .map(|device| ClusterDevice {
            id: device.id.to_string(),
            name: device.name,
            is_online: device.is_online,
            is_local: Some(device.id) == local_device_id,
            device_type: device.r#type,
        })
        .collect())
}

// Vault sync status
#[derive(serde::Serialize)]
pub struct VaultSyncStatus {
    pub server_url: String,
    pub username: String,
    pub local_updated_at: u64,
    pub remote_updated_at: Option<u64>,
    pub remote_manifest_size: usize,
    pub status_msg: String,
}

#[tauri::command]
pub async fn get_vault_sync_status(
    state: tauri::State<'_, AppState>,
    server_url: String,
    username: String,
) -> Result<VaultSyncStatus, String> {
    let local_updated_at = {
        let cfg = yibovibe_core::config::GLOBAL_CONFIG.read().unwrap();
        cfg.sync_meta.global_updated_at
    };

    if server_url.is_empty() || server_url == "local" || username.is_empty() {
        return Ok(VaultSyncStatus {
            server_url: "Local Only".to_string(),
            username: "Offline".to_string(),
            local_updated_at,
            remote_updated_at: None,
            remote_manifest_size: 0,
            status_msg: "未连接至远程 Vault 云端".to_string(),
        });
    }
    // Password comes from Credential Manager, never from the frontend.
    let password = crate::cmd_credentials::resolve_password(&server_url, &username, None)?;

    let config_fingerprint = {
        let cfg = yibovibe_core::config::GLOBAL_CONFIG.read().unwrap();
        cfg.device_fingerprint.clone()
    };
    let runtime_fingerprint = crate::resolve_runtime_device_fingerprint(&config_fingerprint);
    let runtime_device_name = resolve_runtime_device_name(&state).await;

    let mut client = ApiClient::new(server_url.clone());
    let login_payload = yibovibe_core::api::LoginRequest {
        username: username.clone(),
        password: password.clone(),
        device_name: runtime_device_name,
        device_type: "windows".to_string(),
        device_fingerprint: runtime_fingerprint,
    };

    let login_result = client
        .login(login_payload)
        .await
        .map_err(|e| format!("Network Connection Error: {}", e))?;
    if login_result.code != 200 || login_result.data.is_none() {
        return Err(format!("Auth Failed: {}", login_result.msg));
    }
    let d = login_result.data.unwrap();
    let resp_kdf_salt = d
        .get("kdf_salt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let vault_key = tokio::task::spawn_blocking(move || {
        yibovibe_core::sync::crypto::derive_vault_key(&password, &resp_kdf_salt)
    })
    .await
    .map_err(|e| e.to_string())??;

    let remote_manifest =
        yibovibe_core::sync::transport::fetch_remote_manifest(&client, &vault_key)
            .await
            .map_err(|e| e.to_string())?;

    let mut remote_date = None;
    let mut remote_size = 0;
    let mut status_str = "与云端状态一致".to_string();
    if let Some(manifest) = remote_manifest {
        remote_date = Some(manifest.last_synced_at);
        remote_size = manifest.files.len();
        if manifest.last_synced_at > local_updated_at {
            status_str = "云端数据更新 (Remote is Newer)".to_string();
        } else if manifest.last_synced_at < local_updated_at {
            status_str = "本地数据更新 (Local is Newer)".to_string();
        }
    } else {
        status_str = "云端为空 (Remote is Empty)".to_string();
    }

    Ok(VaultSyncStatus {
        server_url,
        username,
        local_updated_at,
        remote_updated_at: remote_date,
        remote_manifest_size: remote_size,
        status_msg: status_str,
    })
}

#[tauri::command]
pub async fn resolve_sync_conflict(
    state: tauri::State<'_, AppState>,
    action: String,
    server_url: String,
    username: String,
) -> Result<bool, String> {
    if action != "pull_remote" && action != "push_local" {
        return Err(format!("Unknown sync conflict action: {action}"));
    }
    // Password comes from Credential Manager, never from the frontend.
    let password = crate::cmd_credentials::resolve_password(&server_url, &username, None)?;
    info!("Resolving sync conflict with action: {}", action);

    // Log in again: the vault key is derived from the password + server KDF salt,
    // and the ApiClient keeps the token for the vault file endpoints.
    let config_fingerprint = {
        let cfg = yibovibe_core::config::GLOBAL_CONFIG.read().unwrap();
        cfg.device_fingerprint.clone()
    };
    let runtime_fingerprint = crate::resolve_runtime_device_fingerprint(&config_fingerprint);
    let runtime_device_name = resolve_runtime_device_name(&state).await;

    let mut client = ApiClient::new(server_url.clone());
    let login_result = client
        .login(yibovibe_core::api::LoginRequest {
            username: username.clone(),
            password: password.clone(),
            device_name: runtime_device_name,
            device_type: "windows".to_string(),
            device_fingerprint: runtime_fingerprint,
        })
        .await?;
    if login_result.code != 200 || login_result.data.is_none() {
        return Err(format!(
            "Login failed during sync resolve: {}",
            login_result.msg
        ));
    }
    let resp_kdf_salt = login_result
        .data
        .as_ref()
        .and_then(|d| d.get("kdf_salt"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let vault_key = tokio::task::spawn_blocking(move || {
        yibovibe_core::sync::crypto::derive_vault_key(&password, &resp_kdf_salt)
    })
    .await
    .map_err(|e| e.to_string())??;

    let sandbox_root = yibovibe_core::backup::get_data_dir();

    if action == "pull_remote" {
        yibovibe_core::sync::transport::pull_and_replay_vault(&client, &vault_key, &sandbox_root)
            .await?;
        yibovibe_core::config::AppConfig::reload();
        yibovibe_core::rules::reload();
        yibovibe_core::dictionary::reload();
    } else {
        let packager = yibovibe_core::sync::packager::VaultPackager::new(vault_key, sandbox_root);
        let new_ts = yibovibe_core::sync::transport::push_full_vault(&client, &packager).await?;
        let mut cfg = yibovibe_core::config::GLOBAL_CONFIG.write().unwrap();
        cfg.sync_meta.global_updated_at = new_ts;
        cfg.save();
    }

    Ok(true)
}

// Create flowsync entry from file path
#[tauri::command]
pub async fn create_flowsync_entry_from_path(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<serde_json::Value, String> {
    yibovibe_core::cache::init_cache_and_history()?;
    let created_at = current_unix_ms();
    let (id, record) = {
        let flow_store_lock = yibovibe_core::flow_store::FLOW_STORE_MANAGER
            .read()
            .unwrap();
        let flow_store = flow_store_lock
            .as_ref()
            .ok_or("FlowSync store not initialized")?;
        let id = flow_store.create_local_path_entry(
            std::path::Path::new(&path),
            "manual_pick",
            created_at,
        )?;
        let record = flow_store
            .get_history_record_compat(id)?
            .ok_or("FlowSync entry was created but could not be reloaded")?;
        (id, record)
    };

    let sync_enabled = {
        let cfg = yibovibe_core::config::GLOBAL_CONFIG.read().unwrap();
        cfg.is_sync_enabled
    };
    if sync_enabled {
        let device_label = resolve_runtime_device_name(&state).await;
        let ws_tx = state.ws_tx.lock().await.clone();
        if let Some(tx) = ws_tx {
            yibovibe_core::clipboard::ClipboardMonitor::send_flow_entry_offer(
                &record,
                &tx,
                &device_label,
            )
            .await;
        }
    }
    Ok(serde_json::json!({ "id": id }))
}

#[tauri::command]
pub fn get_flowsync_entry_transfer_state(
    entry_id: i64,
) -> Result<Option<yibovibe_core::flow_store::FlowEntryTransferState>, String> {
    let flow_store_lock = yibovibe_core::flow_store::FLOW_STORE_MANAGER
        .read()
        .unwrap();
    let flow_store = flow_store_lock
        .as_ref()
        .ok_or("FlowSync store not initialized")?;
    flow_store.get_entry_transfer_state(entry_id)
}

#[tauri::command]
pub async fn get_flowsync_staging_preferences(
    state: tauri::State<'_, AppState>,
) -> Result<yibovibe_core::api::FlowSyncStagingPreference, String> {
    let (server_url, access_token) = require_runtime_server_auth(&state).await?;
    let client = ApiClient::new(server_url);
    client.get_flowsync_staging_preferences(&access_token).await
}

#[tauri::command]
pub async fn set_flowsync_staging_preferences(
    state: tauri::State<'_, AppState>,
    default_ttl_seconds: i32,
) -> Result<yibovibe_core::api::FlowSyncStagingPreference, String> {
    let (server_url, access_token) = require_runtime_server_auth(&state).await?;
    let client = ApiClient::new(server_url);
    client
        .update_flowsync_staging_preferences(&access_token, default_ttl_seconds)
        .await
}

#[tauri::command]
pub async fn download_flowsync_entry(
    state: tauri::State<'_, AppState>,
    entry_id: i64,
) -> Result<serde_json::Value, String> {
    let (record, transfer_state) = {
        let flow_store_lock = yibovibe_core::flow_store::FLOW_STORE_MANAGER
            .read()
            .unwrap();
        let flow_store = flow_store_lock
            .as_ref()
            .ok_or("FlowSync store not initialized")?;
        let record = flow_store
            .get_history_record_compat(entry_id)?
            .ok_or(format!("FlowSync entry {} not found", entry_id))?;
        let transfer_state = flow_store
            .get_entry_transfer_state(entry_id)?
            .ok_or(format!(
                "FlowSync transfer state for entry {} not found",
                entry_id
            ))?;
        (record, transfer_state)
    };

    if !matches!(record.entry.entry_type.as_str(), "file" | "bundle") {
        return Err("Only file or folder entries support on-demand download".to_string());
    }
    if transfer_state.has_local_content {
        return Ok(serde_json::json!({ "transfer_id": null, "status": "completed" }));
    }

    // Prefer a NAS-staged copy when one exists; otherwise ask the source device.
    if let Ok((server_url, access_token)) = require_runtime_server_auth(&state).await {
        let client = ApiClient::new(server_url);
        if let Some(stage) = client
            .lookup_flowsync_staged_object(
                &access_token,
                &record.entry.entry_type,
                &record.entry.hash,
            )
            .await?
        {
            return download_from_nas_stage(&state, &client, &access_token, entry_id, &record, stage)
                .await;
        }
    }

    let source_device_id = transfer_state
        .source_device_id
        .as_deref()
        .ok_or("This FlowSync entry does not know which device owns the content")?
        .parse::<u32>()
        .map_err(|_| "Invalid source device id for FlowSync entry".to_string())?;
    if source_device_id == 0 {
        return Err("FlowSync entry source device id is invalid".to_string());
    }

    let transfer_id = uuid::Uuid::new_v4().to_string();
    let device_label = resolve_runtime_device_name(&state).await;
    with_flow_store(|flow_store| {
        flow_store.upsert_transfer_session(
            entry_id,
            &transfer_id,
            "inbound",
            "accepted",
            transfer_state.source_device_name.as_deref(),
            Some(&device_label),
            record.entry.size,
            0,
            current_unix_ms(),
        )
    })?;

    let tx = state
        .ws_tx
        .lock()
        .await
        .clone()
        .ok_or("FlowSync websocket is not connected")?;
    tx.send(yibovibe_core::ws::WsMessage {
        sender_uid: 0,
        sender_device_id: 0,
        target_devices: vec![source_device_id],
        r#type: "flow_entry_accept".to_string(),
        payload: serde_json::json!({
            "transfer_id": transfer_id,
            "kind": record.entry.entry_type,
            "root_hash": record.entry.hash,
            "title": record.title,
            "requester_device_name": device_label,
        }),
    })
    .await
    .map_err(|e| format!("Failed to request FlowSync download: {}", e))?;

    Ok(serde_json::json!({ "transfer_id": transfer_id, "status": "accepted" }))
}

/// Chunk size for NAS staging uploads (server appends raw chunk bodies).
const FLOWSYNC_STAGE_CHUNK_BYTES: usize = 4 * 1024 * 1024;

fn with_flow_store<T>(
    f: impl FnOnce(&yibovibe_core::flow_store::FlowStoreManager) -> Result<T, String>,
) -> Result<T, String> {
    let flow_store_lock = yibovibe_core::flow_store::FLOW_STORE_MANAGER
        .read()
        .unwrap();
    let flow_store = flow_store_lock
        .as_ref()
        .ok_or("FlowSync store not initialized")?;
    f(flow_store)
}

/// Loads a file/folder entry that has local content (push / NAS staging source).
fn load_local_transferable_entry(
    entry_id: i64,
    action: &str,
) -> Result<yibovibe_core::flow_store::FlowHistoryEntryRecord, String> {
    ensure_history_runtime_ready()?;
    let record = with_flow_store(|flow_store| flow_store.get_history_record_compat(entry_id))?
        .ok_or(format!("FlowSync entry {} not found", entry_id))?;
    if !matches!(record.entry.entry_type.as_str(), "file" | "bundle") {
        return Err(format!("Only file or folder entries support {action}"));
    }
    if record.local_storage_path.is_none() {
        return Err(format!("This FlowSync entry has no local content for {action}"));
    }
    Ok(record)
}

async fn download_from_nas_stage(
    state: &tauri::State<'_, AppState>,
    client: &ApiClient,
    access_token: &str,
    entry_id: i64,
    record: &yibovibe_core::flow_store::FlowHistoryEntryRecord,
    stage: yibovibe_core::api::FlowSyncStagedObjectInfo,
) -> Result<serde_json::Value, String> {
    let transfer_id = uuid::Uuid::new_v4().to_string();
    let device_label = resolve_runtime_device_name(state).await;
    with_flow_store(|flow_store| {
        flow_store.upsert_transfer_session(
            entry_id,
            &transfer_id,
            "inbound",
            "transferring",
            Some("NAS 暂存"),
            Some(&device_label),
            record.entry.size,
            0,
            current_unix_ms(),
        )
    })?;

    let bytes = client
        .download_flowsync_staged_object(access_token, &stage.id)
        .await?;
    let download_root = with_flow_store(|flow_store| Ok(flow_store.root_dir().join("downloads")))?;
    std::fs::create_dir_all(&download_root)
        .map_err(|e| format!("Failed to create FlowSync downloads dir: {}", e))?;
    let title = if stage.title.trim().is_empty() {
        record
            .title
            .clone()
            .unwrap_or_else(|| "flowsync-object".to_string())
    } else {
        stage.title.clone()
    };

    let (final_path, manifest_json) = if record.entry.entry_type == "bundle" {
        let archive_path = unique_path(
            &download_root,
            &format!("{}.zip", sanitize_stage_name(&title)),
        );
        std::fs::write(&archive_path, &bytes)
            .map_err(|e| format!("Failed to write staged bundle archive: {}", e))?;
        let extract_dir = unique_path(&download_root, &sanitize_stage_name(&title));
        yibovibe_core::p2p::extract_bundle_archive(&archive_path, &extract_dir)?;
        let _ = std::fs::remove_file(&archive_path);
        let manifest = yibovibe_core::flow_store::build_bundle_manifest(&extract_dir)?;
        let manifest_json = serde_json::to_string_pretty(&manifest)
            .map_err(|e| format!("Failed to encode staged bundle manifest: {}", e))?;
        let verified_hash = blake3::hash(manifest_json.as_bytes()).to_hex().to_string();
        if verified_hash != record.entry.hash {
            return Err("Downloaded NAS bundle hash verification failed".to_string());
        }
        (extract_dir, Some(manifest_json))
    } else {
        let final_path = unique_path(&download_root, &sanitize_stage_name(&title));
        std::fs::write(&final_path, &bytes)
            .map_err(|e| format!("Failed to write staged file: {}", e))?;
        let verified_hash = yibovibe_core::flow_store::compute_file_blake3(&final_path)?;
        if verified_hash != record.entry.hash {
            return Err("Downloaded NAS file hash verification failed".to_string());
        }
        (final_path, None)
    };

    with_flow_store(|flow_store| {
        flow_store.finalize_downloaded_entry(
            entry_id,
            &final_path,
            manifest_json.as_deref(),
            &transfer_id,
            current_unix_ms(),
        )
    })?;

    Ok(serde_json::json!({
        "transfer_id": transfer_id,
        "status": "completed",
        "source": "nas_staged",
        "stage_object_id": stage.id,
    }))
}

/// Offer a local file/folder entry to one device; the target auto-accepts and
/// pulls it over the P2P transfer path.
#[tauri::command]
pub async fn push_flowsync_entry_to_device(
    state: tauri::State<'_, AppState>,
    entry_id: i64,
    target_device: u32,
    target_device_name: String,
) -> Result<serde_json::Value, String> {
    let record = load_local_transferable_entry(entry_id, "device push")?;
    let tx = state
        .ws_tx
        .lock()
        .await
        .clone()
        .ok_or("FlowSync websocket is not connected")?;

    let transfer_id = uuid::Uuid::new_v4().to_string();
    let device_label = resolve_runtime_device_name(&state).await;
    with_flow_store(|flow_store| {
        flow_store.upsert_transfer_session(
            entry_id,
            &transfer_id,
            "outbound",
            "offered",
            Some(&device_label),
            Some(&target_device_name),
            record.entry.size,
            0,
            current_unix_ms(),
        )
    })?;

    yibovibe_core::clipboard::ClipboardMonitor::send_flow_entry_offer_to(
        &record,
        &tx,
        &device_label,
        vec![target_device],
        true,
    )
    .await;

    Ok(serde_json::json!({ "transfer_id": transfer_id, "status": "offered" }))
}

#[tauri::command]
pub async fn upload_flowsync_entry_to_nas(
    state: tauri::State<'_, AppState>,
    entry_id: i64,
    ttl_seconds: Option<i32>,
) -> Result<serde_json::Value, String> {
    let record = load_local_transferable_entry(entry_id, "NAS staging")?;
    let local_path = std::path::PathBuf::from(record.local_storage_path.clone().unwrap_or_default());

    let (server_url, access_token) = require_runtime_server_auth(&state).await?;
    let client = ApiClient::new(server_url);

    let (send_path, cleanup_path) = if record.entry.entry_type == "bundle" {
        let archive_path =
            std::env::temp_dir().join(format!("yibovibe-stage-{}.zip", uuid::Uuid::new_v4()));
        yibovibe_core::p2p::package_bundle_archive(&local_path, &archive_path)?;
        (archive_path.clone(), Some(archive_path))
    } else {
        (local_path.clone(), None)
    };

    let result = upload_stage_payload(&client, &access_token, &record, &local_path, &send_path, ttl_seconds).await;
    if let Some(path) = cleanup_path {
        let _ = std::fs::remove_file(path);
    }
    let completed = result?;

    with_flow_store(|flow_store| {
        flow_store.mark_entry_nas_staged(
            entry_id,
            &completed.id,
            stage_expire_at_ms(completed.ttl_seconds),
            current_unix_ms(),
        )
    })?;

    Ok(serde_json::json!({
        "stage_object_id": completed.id,
        "availability": "nas_staged",
        "ttl_seconds": completed.ttl_seconds,
    }))
}

async fn upload_stage_payload(
    client: &ApiClient,
    access_token: &str,
    record: &yibovibe_core::flow_store::FlowHistoryEntryRecord,
    local_path: &std::path::Path,
    send_path: &std::path::Path,
    ttl_seconds: Option<i32>,
) -> Result<yibovibe_core::api::FlowSyncStagedObjectInfo, String> {
    let payload = std::fs::read(send_path).map_err(|e| {
        format!(
            "Failed to read staging payload {}: {}",
            send_path.display(),
            e
        )
    })?;
    let size_bytes = payload.len() as i64;
    let chunk_count = payload.len().max(1).div_ceil(FLOWSYNC_STAGE_CHUNK_BYTES) as i32;
    let title = record.title.clone().unwrap_or_else(|| {
        local_path
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or("flowsync-object")
            .to_string()
    });
    let stage = client
        .create_flowsync_staged_object(
            access_token,
            &yibovibe_core::api::FlowSyncCreateStageRequest {
                kind: record.entry.entry_type.clone(),
                root_hash: record.entry.hash.clone(),
                title,
                manifest_json: record.manifest_json.clone().unwrap_or_default(),
                size_bytes,
                chunk_count,
                ttl_seconds: ttl_seconds.unwrap_or(0),
            },
        )
        .await?;

    for (idx, chunk) in payload.chunks(FLOWSYNC_STAGE_CHUNK_BYTES).enumerate() {
        client
            .upload_flowsync_staged_chunk(access_token, &stage.id, idx as i32, chunk.to_vec())
            .await?;
    }
    client
        .complete_flowsync_staged_object(access_token, &stage.id)
        .await
}

#[tauri::command]
pub async fn list_my_flowsync_staged_objects(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<yibovibe_core::api::FlowSyncStagedObjectInfo>, String> {
    let (server_url, access_token) = require_runtime_server_auth(&state).await?;
    let client = ApiClient::new(server_url);
    client.list_flowsync_staged_objects(&access_token).await
}

#[tauri::command]
pub async fn delete_my_flowsync_staged_object(
    state: tauri::State<'_, AppState>,
    stage_object_id: String,
) -> Result<(), String> {
    let (server_url, access_token) = require_runtime_server_auth(&state).await?;
    let client = ApiClient::new(server_url);
    client
        .delete_flowsync_staged_object(&access_token, &stage_object_id)
        .await?;
    ensure_history_runtime_ready()?;
    with_flow_store(|flow_store| {
        flow_store.clear_stage_object(&stage_object_id, current_unix_ms())
    })?;
    Ok(())
}

#[tauri::command]
pub async fn list_my_flowsync_share_links(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<yibovibe_core::api::FlowSyncShareLinkInfo>, String> {
    let (server_url, access_token) = require_runtime_server_auth(&state).await?;
    let client = ApiClient::new(server_url);
    client.list_flowsync_share_links(&access_token).await
}

#[tauri::command]
pub async fn create_flowsync_share_link(
    state: tauri::State<'_, AppState>,
    stage_object_id: String,
    ttl_seconds: i32,
    max_downloads: i32,
) -> Result<yibovibe_core::api::FlowSyncShareLinkInfo, String> {
    let (server_url, access_token) = require_runtime_server_auth(&state).await?;
    let client = ApiClient::new(server_url);
    client
        .create_flowsync_share_link(
            &access_token,
            &yibovibe_core::api::FlowSyncCreateShareLinkRequest {
                stage_object_id,
                ttl_seconds,
                max_downloads,
            },
        )
        .await
}

#[tauri::command]
pub async fn disable_my_flowsync_share_link(
    state: tauri::State<'_, AppState>,
    share_link_id: u32,
) -> Result<yibovibe_core::api::FlowSyncShareLinkInfo, String> {
    let (server_url, access_token) = require_runtime_server_auth(&state).await?;
    let client = ApiClient::new(server_url);
    client
        .disable_flowsync_share_link(&access_token, share_link_id)
        .await
}
