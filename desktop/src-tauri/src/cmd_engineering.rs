//! Engineering commands — engine registration, connection, and auth

use crate::{AppState, NasAuth, NasRuntime};
use std::sync::Arc;
use yibovibe_core::api::{ApiClient, LoginRequest, RegisterRequest};

#[derive(serde::Serialize)]
pub struct ConnectResult {
    pub success: bool,
    pub role: String,
}

#[derive(serde::Serialize)]
pub struct NasSession {
    authenticated: bool,
    connected: bool,
    role: String,
    username: String,
    server_url: String,
}

fn snapshot(runtime: Option<&NasRuntime>) -> NasSession {
    NasSession {
        authenticated: runtime.is_some(),
        connected: runtime.and_then(NasRuntime::sender).is_some(),
        role: runtime.map_or_else(|| "user".into(), |s| s.auth.role.clone()),
        username: runtime.map(|s| s.auth.username.clone()).unwrap_or_default(),
        server_url: runtime
            .map(|s| s.auth.server_url.clone())
            .unwrap_or_default(),
    }
}

#[tauri::command]
pub async fn get_nas_session(state: tauri::State<'_, AppState>) -> Result<NasSession, String> {
    Ok(snapshot(state.nas.lock().await.as_ref()))
}

#[tauri::command]
pub async fn get_user_role(state: tauri::State<'_, AppState>) -> Result<String, String> {
    Ok(get_nas_session(state).await?.role)
}

#[tauri::command]
pub async fn register_engine(
    server_url: String,
    username: String,
    password: String,
    password_hint: Option<String>,
) -> Result<bool, String> {
    if server_url == "local" {
        return yibovibe_core::local_auth::register_local_user(&username, &password);
    }
    let req = RegisterRequest {
        username,
        password,
        kdf_salt: yibovibe_core::crypto::generate_salt(),
        password_hint: password_hint.unwrap_or_default(),
    };
    let res = ApiClient::new(server_url).register(req).await?;
    match res.code {
        200 | 201 => Ok(true),
        409 => Err("User already exists".into()),
        400 => Err("Invalid request payload".into()),
        _ => Err(format!("Registration failed ({})", res.code)),
    }
}

/// An omitted or empty password uses the saved credential for this account only.
#[tauri::command]
pub async fn connect_engine(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    server_url: String,
    username: String,
    password: Option<String>,
    device_name: String,
    remember: Option<bool>,
) -> Result<ConnectResult, String> {
    let _change = state.auth_change.lock().await;
    let password = crate::cmd_credentials::resolve_password(&server_url, &username, password)?;
    let result = connect_with_password(
        app,
        &state,
        server_url.clone(),
        username.clone(),
        password.clone(),
        device_name,
    )
    .await?;
    match remember {
        Some(true) => {
            if crate::cmd_credentials::save(&server_url, &username, &password).is_err() {
                log::warn!("Failed to save credential");
            }
        }
        Some(false) => {
            let _ = crate::cmd_credentials::delete(&server_url, &username);
        }
        None => {}
    }
    Ok(result)
}

#[tauri::command]
pub async fn reconnect_engine(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    server_url: String,
    username: String,
    device_name: String,
    force: Option<bool>,
) -> Result<ConnectResult, String> {
    let _change = state.auth_change.lock().await;
    let current = snapshot(state.nas.lock().await.as_ref());
    if !force.unwrap_or(false)
        && current.authenticated
        && current.server_url == server_url
        && current.username == username
    {
        if !current.connected {
            let _ = crate::reconnect_sync_channel(&app).await;
        }
        return Ok(ConnectResult {
            success: true,
            role: current.role,
        });
    }
    let password = crate::cmd_credentials::resolve_password(&server_url, &username, None)?;
    connect_with_password(app, &state, server_url, username, password, device_name).await
}

async fn connect_with_password(
    app: tauri::AppHandle,
    state: &tauri::State<'_, AppState>,
    server_url: String,
    username: String,
    password: String,
    device_name: String,
) -> Result<ConnectResult, String> {
    if server_url == "local" {
        // Legacy local mode is not a NAS login and must not retain a prior NAS role.
        replace_session(state, None).await;
        return Ok(ConnectResult {
            success: true,
            role: "user".into(),
        });
    }
    let url = reqwest::Url::parse(&server_url).map_err(|_| "Invalid server URL")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || username.trim().is_empty()
    {
        return Err("Invalid server URL or username".into());
    }
    let fingerprint = yibovibe_core::config::GLOBAL_CONFIG
        .read()
        .unwrap()
        .device_fingerprint
        .clone();
    let device_name = if device_name.trim().is_empty() {
        crate::resolve_runtime_device_name(state).await
    } else {
        device_name.trim().to_string()
    };
    let mut client = ApiClient::new(server_url.clone());
    let res = client
        .login(LoginRequest {
            username: username.clone(),
            password: password.clone(),
            device_name: device_name.clone(),
            device_type: "windows".to_string(),
            device_fingerprint: crate::resolve_runtime_device_fingerprint(&fingerprint),
        })
        .await?;
    let token = client.access_token.ok_or("Invalid NAS login response")?;
    let data = res.data.ok_or("Invalid NAS login response")?;
    let salt = data["kdf_salt"]
        .as_str()
        .ok_or("Missing NAS key salt")?
        .to_owned();
    let role = if data["role"] == "admin" {
        "admin"
    } else {
        "user"
    }
    .to_owned();
    let device_id = data["device_id"]
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .unwrap_or_default();
    let master_key = tokio::task::spawn_blocking(move || {
        yibovibe_core::crypto::MasterKey::derive(&password, &salt)
    })
    .await
    .map_err(|_| "NAS key initialization failed")?
    .map_err(|_| "NAS key initialization failed")?;
    let auth = NasAuth {
        server_url,
        username,
        role: role.clone(),
        token,
        device_name,
        device_id,
        master_key: Arc::new(master_key),
    };
    replace_session(
        state,
        Some(NasRuntime {
            auth: Arc::new(auth),
            channel: None,
        }),
    )
    .await;
    // HTTP authentication remains valid when only the sync channel is unavailable.
    if let Err(err) = crate::reconnect_sync_channel(&app).await {
        log::warn!("[SyncChannel] {err}; will retry");
    }
    Ok(ConnectResult {
        success: true,
        role,
    })
}

async fn replace_session(state: &AppState, next: Option<NasRuntime>) {
    swap_nas(&mut *state.nas.lock().await, next);
}

// NAS lifecycle never selects, persists, or reloads the local user profile.
fn swap_nas(nas: &mut Option<NasRuntime>, next: Option<NasRuntime>) {
    if let Some(previous) = nas.as_mut() {
        previous.disconnect();
    }
    *nas = next;
}

#[tauri::command]
pub async fn logout_engine(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    let _change = state.auth_change.lock().await;
    replace_session(&state, None).await;
    Ok(true)
}

#[test]
fn nas_snapshot_distinguishes_auth_from_transport() {
    let logged_out = serde_json::to_value(snapshot(None)).unwrap();
    assert_eq!(
        logged_out,
        serde_json::json!({
            "authenticated":false, "connected":false, "role":"user", "username":"", "server_url":""
        })
    );
    let key =
        yibovibe_core::crypto::MasterKey::derive("fixture", "MDEyMzQ1Njc4OWFiY2RlZg").unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let task = tauri::async_runtime::spawn(std::future::pending());
    let mut session = NasRuntime {
        auth: Arc::new(NasAuth {
            server_url: "https://nas.invalid".into(),
            username: "test".into(),
            role: "admin".into(),
            token: "never-export".into(),
            device_name: "fixture".into(),
            device_id: 1,
            master_key: Arc::new(key),
        }),
        channel: Some((tx, task)),
    };
    assert!(snapshot(Some(&session)).connected);
    drop(rx);
    assert_eq!(
        serde_json::to_value(snapshot(Some(&session))).unwrap(),
        serde_json::json!({
            "authenticated":true, "connected":false, "role":"admin", "username":"test", "server_url":"https://nas.invalid"
        })
    );
    session.disconnect();
    assert!(!snapshot(Some(&session)).connected);
    let mut nas = Some(session);
    swap_nas(&mut nas, None);
    assert_eq!(serde_json::to_value(snapshot(nas.as_ref())).unwrap(), logged_out);
}
