//! Saved NAS login password, kept in Windows Credential Manager (keyring).
//!
//! The password only travels JS -> Rust once (at login / legacy migration).
//! Re-logins read it from the keyring inside the backend; there is no command
//! that returns the password to the frontend.

const SERVICE: &str = "YiboVibe";

fn account(server_url: &str, username: &str) -> String {
    format!(
        "{}|{}",
        server_url.trim().trim_end_matches('/'),
        username.trim()
    )
}

fn entry(server_url: &str, username: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &account(server_url, username))
        .map_err(|_| "Credential store unavailable".to_string())
}

pub(crate) fn save(server_url: &str, username: &str, password: &str) -> Result<(), String> {
    entry(server_url, username)?
        .set_password(password)
        .map_err(|_| "Failed to save credential".to_string())
}

pub(crate) fn load(server_url: &str, username: &str) -> Result<Option<String>, String> {
    match entry(server_url, username)?.get_password() {
        Ok(p) => Ok(Some(p).filter(|p| !p.is_empty())),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("Failed to read credential".to_string()),
    }
}

pub(crate) fn delete(server_url: &str, username: &str) -> Result<(), String> {
    match entry(server_url, username)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("Failed to delete credential".to_string()),
    }
}

/// Use the given password, or fall back to the saved one.
pub(crate) fn resolve_password(
    server_url: &str,
    username: &str,
    password: Option<String>,
) -> Result<String, String> {
    password_or_saved(password, || load(server_url, username))
}

fn password_or_saved(
    password: Option<String>,
    saved: impl FnOnce() -> Result<Option<String>, String>,
) -> Result<String, String> {
    match password.filter(|p| !p.is_empty()) {
        Some(p) => Ok(p),
        None => saved()?.ok_or_else(|| "NO_SAVED_CREDENTIAL".to_string()),
    }
}

#[test]
fn nas_password_fallback_is_lazy_and_account_scoped() {
    for empty in [None, Some(String::new())] {
        assert_eq!(
            password_or_saved(empty.clone(), || Ok(Some("saved".into()))).unwrap(),
            "saved"
        );
        assert_eq!(
            password_or_saved(empty, || Ok(None)).unwrap_err(),
            "NO_SAVED_CREDENTIAL"
        );
    }
    assert_eq!(
        password_or_saved(Some(" typed ".into()), || panic!()).unwrap(),
        " typed "
    );
    assert_eq!(account("https://a/", "u"), account("https://a", "u"));
    assert_ne!(account("https://a", "u"), account("https://b", "u"));
    assert_ne!(account("https://a", "u"), account("https://a", "v"));
}

#[tauri::command]
pub fn has_saved_credential(server_url: String, username: String) -> Result<bool, String> {
    Ok(load(&server_url, &username)?.is_some())
}

/// Store a password (used for one-time migration of the legacy localStorage value).
#[tauri::command]
pub fn save_credential(
    server_url: String,
    username: String,
    password: String,
) -> Result<(), String> {
    save(&server_url, &username, &password)
}

#[tauri::command]
pub fn delete_saved_credential(server_url: String, username: String) -> Result<(), String> {
    delete(&server_url, &username)
}
