//! Registers the extension relay with Chrome, only after consent.
//!
//! Chrome finds a native host through a key under the current user's
//! registry hive (no admin rights): its default value is the path of a
//! small JSON manifest naming the exe and the one extension allowed to use
//! it. Withdrawing consent removes the key, so Chrome can no longer start
//! the relay. The manifest is rewritten on every start, so it always points
//! at the exe actually installed.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::native::{EXTENSION_ID, HOST_NAME};

const CHROME_KEY: &str = r"Software\Google\Chrome\NativeMessagingHosts";

pub fn manifest(exe: &Path) -> serde_json::Value {
    json!({
        "name": HOST_NAME,
        "description": "Study Assistant: site blocking rules for the browser extension",
        "path": exe.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION_ID}/")],
    })
}

fn manifest_path(data_dir: &Path) -> PathBuf {
    data_dir.join("native-host.json")
}

/// Writes the manifest and points Chrome at it.
pub fn register(data_dir: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let path = manifest_path(data_dir);
    let text = serde_json::to_string_pretty(&manifest(&exe)).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    registry::set_default(
        &format!(r"{CHROME_KEY}\{HOST_NAME}"),
        &path.to_string_lossy(),
    )
}

/// Removes the registration and the manifest.
pub fn unregister(data_dir: &Path) -> Result<(), String> {
    let _ = std::fs::remove_file(manifest_path(data_dir));
    registry::delete(&format!(r"{CHROME_KEY}\{HOST_NAME}"))
}

#[cfg(windows)]
pub(crate) mod registry {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegDeleteKeyW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    /// Sets the default value of `HKCU\<subkey>`, creating the key.
    pub fn set_default(subkey: &str, value: &str) -> Result<(), String> {
        let mut key = HKEY::default();
        // SAFETY: plain Win32 calls on a key handle we open and close here.
        unsafe {
            let r = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(subkey),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            );
            if r != ERROR_SUCCESS {
                return Err(format!("registry: {r:?}"));
            }
            let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
            let r = RegSetValueExW(key, PCWSTR::null(), None, REG_SZ, Some(bytes));
            let _ = RegCloseKey(key);
            if r != ERROR_SUCCESS {
                return Err(format!("registry: {r:?}"));
            }
        }
        Ok(())
    }

    /// Deletes `HKCU\<subkey>`; a missing key is fine.
    pub fn delete(subkey: &str) -> Result<(), String> {
        // SAFETY: plain Win32 call.
        let r = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(subkey)) };
        if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("registry: {r:?}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_allows_only_our_extension() {
        let m = manifest(Path::new(r"C:\Apps\study-assistant.exe"));
        assert_eq!(m["name"], HOST_NAME);
        assert_eq!(m["type"], "stdio");
        assert_eq!(m["path"], r"C:\Apps\study-assistant.exe");
        assert_eq!(
            m["allowed_origins"],
            json!([format!("chrome-extension://{EXTENSION_ID}/")])
        );
    }

    #[test]
    fn the_host_name_is_valid_for_chrome() {
        // Chrome: lowercase letters, digits, underscores and dots; no
        // leading/trailing dot, no "..".
        assert!(
            HOST_NAME
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
        );
        assert!(!HOST_NAME.starts_with('.') && !HOST_NAME.ends_with('.'));
        assert!(!HOST_NAME.contains(".."));
    }

    #[test]
    fn the_extension_id_is_a_chrome_id() {
        assert_eq!(EXTENSION_ID.len(), 32);
        assert!(EXTENSION_ID.bytes().all(|b| (b'a'..=b'p').contains(&b)));
    }
}
