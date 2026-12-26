//! At-rest protection for local secrets.
//!
//! On Windows, data is wrapped with DPAPI (`CryptProtectData`, current-user
//! scope), so the file is only readable by the same Windows account on the
//! same machine. Elsewhere it falls back to plaintext.
//!
//! FlowProbe API keys live in `probe_secrets.dat` (DPAPI blob of the same JSON
//! map that used to be stored in plaintext `probe_secrets.json`). The legacy
//! plaintext file is migrated transparently on first read.

use log::{info, warn};
use std::fs;
use std::path::PathBuf;

const MAGIC: &[u8] = b"YVDPAPI1";
const PROBE_SECRETS_FILE: &str = "probe_secrets.dat";
const LEGACY_PROBE_SECRETS_FILE: &str = "probe_secrets.json";

#[cfg(windows)]
mod dpapi {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::core::PCWSTR;

    fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        let out =
            unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) }.to_vec();
        unsafe {
            let _ = LocalFree(HLOCAL(blob.pbData as *mut core::ffi::c_void));
        }
        out
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|e| format!("CryptProtectData failed: {e}"))?;
        Ok(take(output))
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|e| format!("CryptUnprotectData failed: {e}"))?;
        Ok(take(output))
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
        Ok(data.to_vec())
    }
    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        Ok(data.to_vec())
    }
}

/// Wrap `data` for storage on disk.
pub fn seal(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = MAGIC.to_vec();
    out.extend(dpapi::protect(data)?);
    Ok(out)
}

/// Unwrap data produced by [`seal`].
pub fn open(data: &[u8]) -> Result<Vec<u8>, String> {
    match data.strip_prefix(MAGIC) {
        Some(body) => dpapi::unprotect(body),
        None => Err("Not a sealed secret blob".to_string()),
    }
}

fn user_file(name: &str) -> PathBuf {
    let mut path = crate::local_auth::get_active_user_dir();
    path.push(name);
    path
}

pub fn probe_secrets_path() -> PathBuf {
    user_file(PROBE_SECRETS_FILE)
}

pub fn probe_secrets_exist() -> bool {
    probe_secrets_path().exists() || user_file(LEGACY_PROBE_SECRETS_FILE).exists()
}

/// Plaintext JSON bytes of the FlowProbe secrets map, or `None` if absent.
/// Migrates a legacy plaintext `probe_secrets.json` into the sealed file.
pub fn load_probe_secrets_plain() -> Result<Option<Vec<u8>>, String> {
    let sealed_path = probe_secrets_path();
    if sealed_path.exists() {
        let raw = fs::read(&sealed_path).map_err(|e| format!("Failed to read probe secrets: {e}"))?;
        return open(&raw).map(Some);
    }

    let legacy_path = user_file(LEGACY_PROBE_SECRETS_FILE);
    if !legacy_path.exists() {
        return Ok(None);
    }
    let plain =
        fs::read(&legacy_path).map_err(|e| format!("Failed to read legacy probe secrets: {e}"))?;
    match save_probe_secrets_plain(&plain) {
        Ok(()) => {
            if let Err(e) = fs::remove_file(&legacy_path) {
                warn!("[secret_store] Could not remove plaintext {}: {e}", legacy_path.display());
            } else {
                info!("[secret_store] Migrated FlowProbe API keys to encrypted storage");
            }
        }
        Err(e) => warn!("[secret_store] Migration of probe secrets failed: {e}"),
    }
    Ok(Some(plain))
}

/// Persist the FlowProbe secrets map (plaintext JSON bytes) sealed at rest.
pub fn save_probe_secrets_plain(plain: &[u8]) -> Result<(), String> {
    let sealed = seal(plain)?;
    let path = probe_secrets_path();
    fs::write(&path, sealed).map_err(|e| format!("Failed to save probe secrets: {e}"))?;
    let legacy_path = user_file(LEGACY_PROBE_SECRETS_FILE);
    if legacy_path.exists() {
        let _ = fs::remove_file(legacy_path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_roundtrip() {
        let secret = br#"{"cred-1":"sk-test-123"}"#;
        let sealed = seal(secret).unwrap();
        assert!(sealed.starts_with(MAGIC));
        #[cfg(windows)]
        assert!(!sealed.windows(secret.len()).any(|w| w == secret));
        assert_eq!(open(&sealed).unwrap(), secret);
    }

    #[test]
    fn open_rejects_plaintext() {
        assert!(open(b"{}").is_err());
    }
}
