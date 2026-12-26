//! Engineering commands — engine registration, connection, and auth

use crate::AppState;
use yibovibe_core::api::{ApiClient, LoginRequest, RegisterRequest};
use yibovibe_core::ws::WsClient;

#[derive(serde::Serialize)]
pub struct ConnectResult {
    pub success: bool,
    pub role: String,
}

#[tauri::command]
pub async fn register_engine(
    server_url: String,
    username: String,
    password: String,
    password_hint: Option<String>,
) -> Result<bool, String> {
    log::info!(
        "Tauri Command Received: register_engine -> Server: {}, User: {}",
        server_url,
        username
    );

    if server_url == "local" {
        return yibovibe_core::local_auth::register_local_user(&username, &password);
    }

    let kdf_salt = yibovibe_core::crypto::generate_salt();
    let client = ApiClient::new(server_url);
    let req = RegisterRequest {
        username,
        password,
        kdf_salt,
        password_hint: password_hint.unwrap_or_default(),
    };

    let res = client
        .register(req)
        .await
        .map_err(|e| format!("Registration API error: {}", e))?;

    if res.code == 201 || res.code == 200 {
        Ok(true)
    } else {
        Err(format!("Server returned: {}", res.msg))
    }
}

/// Log in. `password` may be omitted to use the password saved in the
/// Windows Credential Manager. `remember`: Some(true) saves the password on
/// success, Some(false) deletes any saved one, None leaves it untouched.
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
    log::info!(
        "Tauri Command: connect_engine -> Server: {}, User: {}",
        server_url,
        username
    );
    let password = crate::cmd_credentials::resolve_password(&server_url, &username, password)?;
    let result = connect_with_password(app, &state, server_url.clone(), username.clone(), password.clone(), device_name).await;
    if result.is_ok() {
        match remember {
            Some(true) => {
                if let Err(e) = crate::cmd_credentials::save(&server_url, &username, &password) {
                    log::warn!("{e}");
                }
            }
            Some(false) => {
                let _ = crate::cmd_credentials::delete(&server_url, &username);
            }
            None => {}
        }
    }
    result
}

/// Make sure a server session exists for re-authenticated pages (Admin,
/// FlowSync). Reuses the live session when connected; otherwise logs in again
/// with the password saved in Credential Manager. The password never reaches JS.
#[tauri::command]
pub async fn reconnect_engine(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    server_url: String,
    username: String,
    device_name: String,
    force: Option<bool>,
) -> Result<ConnectResult, String> {
    if !force.unwrap_or(false) {
        let token = state.runtime_access_token.lock().await.clone();
        let current_url = state.runtime_server_url.lock().await.clone();
        let current_user = state.runtime_username.lock().await.clone();
        if token.is_some()
            && current_url.as_deref() == Some(server_url.as_str())
            && current_user.as_deref() == Some(username.as_str())
        {
            let role = state
                .runtime_role
                .lock()
                .await
                .clone()
                .unwrap_or_else(|| "user".to_string());
            return Ok(ConnectResult { success: true, role });
        }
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

    let config_fingerprint = {
        let cfg = yibovibe_core::config::GLOBAL_CONFIG.read().unwrap();
        cfg.device_fingerprint.clone()
    };
    let runtime_fingerprint = crate::resolve_runtime_device_fingerprint(&config_fingerprint);
    let device_label = if device_name.trim().is_empty() {
        crate::resolve_runtime_device_name(state).await
    } else {
        device_name.trim().to_string()
    };

    let mut client = ApiClient::new(server_url.clone());
    let login_payload = LoginRequest {
        username: username.clone(),
        password: password.clone(),
        device_name: device_label.clone(),
        device_type: "windows".to_string(),
        device_fingerprint: runtime_fingerprint,
    };

    let api_err;
    match client.login(login_payload).await {
        Ok(res) if res.code == 200 && res.data.is_some() => {
            let d = res.data.unwrap();
            let access_token = d
                .get("access_token")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let resp_kdf_salt = d
                .get("kdf_salt")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let resp_device_id = d.get("device_id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

            let resp_user_role = d
                .get("role")
                .and_then(|v| v.as_str())
                .unwrap_or("user")
                .to_string();

            // E2EE master key for clipboard sync (same derivation as the other devices).
            let mk_pwd = password.clone();
            let mk_salt = resp_kdf_salt;
            let master_key = tokio::task::spawn_blocking(move || {
                yibovibe_core::crypto::MasterKey::derive(&mk_pwd, &mk_salt)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("MasterKey derivation failed: {e}"))?;

            let (ws_client, ws_rx) = WsClient::connect(&server_url, &access_token)
                .await
                .map_err(|e| format!("WebSocket connect failed: {e}"))?;

            *state.is_connected.lock().await = true;
            *state.ws_tx.lock().await = Some(ws_client.tx.clone());
            *state.runtime_server_url.lock().await = Some(server_url);
            *state.runtime_username.lock().await = Some(username);
            *state.runtime_device_name.lock().await = Some(device_label);
            *state.runtime_remote_device_id.lock().await = Some(resp_device_id);
            *state.runtime_access_token.lock().await = Some(access_token);
            *state.runtime_role.lock().await = Some(resp_user_role.clone());
            *state.runtime_master_key.lock().await = Some(std::sync::Arc::new(master_key));

            crate::attach_clipboard_sync(&app, ws_client.tx.clone(), ws_rx).await;

            log::info!("Connection succeeded, role: {}", resp_user_role);
            return Ok(ConnectResult {
                success: true,
                role: resp_user_role,
            });
        }
        Ok(res) => {
            if res.code == 403 {
                return Err("账户登录失败: 密码错误".to_string());
            }
            api_err = format!("Login failed: code={} msg={}", res.code, res.msg);
        }
        Err(e) => {
            api_err = format!("Network Error: {}", e);
        }
    }

    // Fallback to offline login
    if server_url == "local" {
        *state.is_connected.lock().await = true;
        *state.runtime_server_url.lock().await = Some(server_url);
        *state.runtime_username.lock().await = Some(username);
        return Ok(ConnectResult {
            success: true,
            role: "user".to_string(),
        });
    }

    Err(api_err)
}

#[tauri::command]
pub async fn logout_engine(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    crate::detach_clipboard_sync(&state).await;
    *state.is_connected.lock().await = false;
    *state.ws_tx.lock().await = None;
    *state.runtime_server_url.lock().await = None;
    *state.runtime_username.lock().await = None;
    *state.runtime_device_name.lock().await = None;
    *state.runtime_remote_device_id.lock().await = None;
    *state.runtime_access_token.lock().await = None;
    *state.runtime_role.lock().await = None;

    yibovibe_core::local_auth::clear_session();
    Ok(true)
}

#[tauri::command]
pub async fn get_user_role(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let role = state
        .runtime_role
        .lock()
        .await
        .clone()
        .unwrap_or_else(|| "user".to_string());
    Ok(role)
}
