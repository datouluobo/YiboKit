//! Saved NAS login password, kept in Windows Credential Manager (keyring).
//!
//! The password only travels JS -> Rust once (at login / legacy migration).
//! Re-logins read it from the keyring inside the backend; there is no command
//! that returns the password to the frontend.

const SERVICE: &str = "YiboVibe";

fn account(server_url: &str, username: &str) -> String {
    format!("{}|{}", server_url.trim().trim_end_matches('/'), username.trim())
}

fn entry(server_url: &str, username: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &account(server_url, username))
        .map_err(|e| format!("Credential store unavailable: {e}"))
}

pub(crate) fn save(server_url: &str, username: &str, password: &str) -> Result<(), String> {
    entry(server_url, username)?
        .set_password(password)
        .map_err(|e| format!("Failed to save credential: {e}"))
}

pub(crate) fn load(server_url: &str, username: &str) -> Result<Option<String>, String> {
    match entry(server_url, username)?.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Failed to read credential: {e}")),
    }
}

pub(crate) fn delete(server_url: &str, username: &str) -> Result<(), String> {
    match entry(server_url, username)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to delete credential: {e}")),
    }
}

/// Use the given password, or fall back to the saved one.
pub(crate) fn resolve_password(
    server_url: &str,
    username: &str,
    password: Option<String>,
) -> Result<String, String> {
    match password.filter(|p| !p.is_empty()) {
        Some(p) => Ok(p),
        None => load(server_url, username)?.ok_or_else(|| "NO_SAVED_CREDENTIAL".to_string()),
    }
}

#[tauri::command]
pub fn has_saved_credential(server_url: String, username: String) -> Result<bool, String> {
    Ok(load(&server_url, &username)?.is_some())
}

/// Store a password (used for one-time migration of the legacy localStorage value).
#[tauri::command]
pub fn save_credential(server_url: String, username: String, password: String) -> Result<(), String> {
    save(&server_url, &username, &password)
}

#[tauri::command]
pub fn delete_saved_credential(server_url: String, username: String) -> Result<(), String> {
    delete(&server_url, &username)
}
