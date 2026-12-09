//! Reading what the service editor needs to know about a program the user
//! picked: its code-signing publisher, whether it asks for admin rights, and
//! the installed Microsoft Store apps to choose from.
//!
//! Everything here runs only when the user asks (picking a file, opening
//! the Store list), reads local data only, and never goes online: the
//! signature check uses cached revocation data and skips revocation checks.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::{PackageManager, PackageTypes};
use windows::Win32::Foundation::{FreeLibrary, HANDLE, HWND};
use windows::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain,
    WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::Win32::System::LibraryLoader::{
    FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW,
    LoadResource, LockResource, SizeofResource,
};
use windows::Win32::UI::WindowsAndMessaging::RT_MANIFEST;
use windows::core::{HSTRING, PCWSTR};

use crate::services::{self, AppMatcher};

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// The subject name of a valid Authenticode signature, e.g. `Valve Corp.`;
/// `None` if the file is unsigned or the signature does not verify.
pub fn signer_of(path: &Path) -> Option<String> {
    let path = wide(path);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let verify = |data: &mut WINTRUST_DATA, action: &mut windows::core::GUID| {
        let ptr = data as *mut WINTRUST_DATA as *mut core::ffi::c_void;
        // SAFETY: `data` and the `file` it points to are alive for the call.
        unsafe { WinVerifyTrust(HWND(-1isize as _), action, ptr) }
    };
    let status = verify(&mut data, &mut action);
    // SAFETY: the VERIFY call succeeded and its state is still open.
    let name = (status == 0)
        .then(|| unsafe { signer_name(data.hWVTStateData) })
        .flatten();
    // Always release the state the VERIFY call opened.
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    verify(&mut data, &mut action);
    name
}

/// SAFETY: `state` must come from a successful WinVerifyTrust VERIFY call
/// that has not been closed yet.
unsafe fn signer_name(state: HANDLE) -> Option<String> {
    unsafe {
        let prov = WTHelperProvDataFromStateData(state);
        if prov.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(prov, 0, false, 0);
        if signer.is_null() || (*signer).csCertChain == 0 || (*signer).pasCertChain.is_null() {
            return None;
        }
        let cert = (*(*signer).pasCertChain).pCert;
        if cert.is_null() {
            return None;
        }
        let mut buf = [0u16; 256];
        let n = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf));
        let name = String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]);
        (!name.trim().is_empty()).then_some(name)
    }
}

/// True if the program's manifest asks Windows to run it as administrator
/// (then a normal-rights app cannot close it).
pub fn requires_admin(path: &Path) -> bool {
    manifest_of(path).is_some_and(|m| manifest_requires_admin(&m))
}

pub fn manifest_requires_admin(manifest: &str) -> bool {
    manifest.contains("requireAdministrator") || manifest.contains("highestAvailable")
}

/// The embedded application manifest (resource type RT_MANIFEST, id 1),
/// read without running any of the program's code.
fn manifest_of(path: &Path) -> Option<String> {
    let path = wide(path);
    unsafe {
        let module = LoadLibraryExW(
            PCWSTR(path.as_ptr()),
            None,
            LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
        )
        .ok()?;
        let text = (|| {
            let res = FindResourceW(Some(module), PCWSTR(1 as _), RT_MANIFEST);
            if res.is_invalid() {
                return None;
            }
            let size = SizeofResource(Some(module), res) as usize;
            let ptr = LockResource(LoadResource(Some(module), res).ok()?) as *const u8;
            if ptr.is_null() || size == 0 {
                return None;
            }
            Some(String::from_utf8_lossy(std::slice::from_raw_parts(ptr, size)).into_owned())
        })();
        let _ = FreeLibrary(module);
        text
    }
}

/// What the editor shows after the user picked a program file.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedProgram {
    pub matcher: AppMatcher,
    /// Asks for admin rights: can only be stopped with the full-screen notice.
    pub requires_admin: bool,
    /// A system program or this app: cannot be added.
    pub protected: bool,
}

/// A signed program is matched by file name + signer in any folder (so
/// updates that move it still match); an unsigned one by its full path.
pub fn describe(path: &Path, windows_dir: &str) -> Option<PickedProgram> {
    let exe = path.file_name()?.to_string_lossy().into_owned();
    let full = path.to_string_lossy().into_owned();
    let publisher = signer_of(path);
    // Protection looks at the real location even when the saved rule
    // leaves the folder open.
    let located = AppMatcher::Win32 {
        exe: exe.clone(),
        path: Some(full.clone()),
        publisher: publisher.clone(),
    };
    let matcher = AppMatcher::Win32 {
        exe,
        path: publisher.is_none().then_some(full),
        publisher,
    };
    Some(PickedProgram {
        protected: services::is_protected(&located, windows_dir),
        requires_admin: requires_admin(path),
        matcher,
    })
}

/// Opens the file picker and describes the chosen program; `None` if the
/// user cancelled.
#[tauri::command]
pub async fn pick_program(app: AppHandle) -> Result<Option<PickedProgram>, String> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("選擇要加入的程式")
            .add_filter("程式", &["exe"])
            .blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    Ok(describe(&path, &crate::service_store::windows_dir()))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreApp {
    pub name: String,
    pub matcher: AppMatcher,
}

/// Microsoft Store apps installed for the current user, by display name.
/// Windows components (system-signed packages) are left out.
pub fn store_apps() -> windows::core::Result<Vec<StoreApp>> {
    let manager = PackageManager::new()?;
    let mut apps = Vec::new();
    for p in
        manager.FindPackagesByUserSecurityIdWithPackageTypes(&HSTRING::new(), PackageTypes::Main)?
    {
        let skip = p.IsFramework()?
            || p.IsResourcePackage()?
            || p.SignatureKind()? == PackageSignatureKind::System;
        if skip {
            continue;
        }
        let id = p.Id()?;
        let name = p.DisplayName().map(|n| n.to_string()).unwrap_or_default();
        let family = id.FamilyName()?.to_string();
        apps.push(StoreApp {
            name: if name.trim().is_empty() {
                family.clone()
            } else {
                name
            },
            matcher: AppMatcher::Store {
                package_family_name: family,
                publisher: id.Publisher()?.to_string(),
            },
        });
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    Ok(apps)
}

#[tauri::command]
pub async fn store_apps_list() -> Result<Vec<StoreApp>, String> {
    tauri::async_runtime::spawn_blocking(store_apps)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_levels_that_need_admin() {
        let level = |l: &str| format!(r#"<requestedExecutionLevel level="{l}" uiAccess="false"/>"#);
        assert!(manifest_requires_admin(&level("requireAdministrator")));
        assert!(manifest_requires_admin(&level("highestAvailable")));
        assert!(!manifest_requires_admin(&level("asInvoker")));
    }

    #[test]
    fn reads_the_signer_and_manifest_of_a_windows_program() {
        let dir = crate::service_store::windows_dir();
        let notepad = Path::new(&dir).join("System32").join("notepad.exe");
        if !notepad.exists() {
            return;
        }
        // Inbox programs are catalog-signed, not embedded-signed, so this
        // only checks that reading does not fail or crash.
        let _ = signer_of(&notepad);
        assert!(!requires_admin(&notepad));
        let picked = describe(&notepad, &dir).unwrap();
        assert!(
            picked.protected,
            "programs in the Windows folder are protected"
        );
    }

    /// Checks the built-in templates against programs installed on this
    /// machine. Run by hand with `cargo test --lib -- --ignored`.
    #[test]
    #[ignore = "needs HoYoPlay, Steam, Discord and Store apps installed"]
    fn templates_match_locally_installed_programs() {
        let check = |path: &str, signer: &str, admin: bool| {
            let p = Path::new(path);
            assert!(p.exists(), "{path} not installed");
            assert_eq!(signer_of(p).as_deref(), Some(signer), "{path}");
            assert_eq!(requires_admin(p), admin, "{path}");
        };
        let hoyo = "COGNOSPHERE PTE. LTD.";
        check(r"C:\Program Files\HoYoPlay\launcher.exe", hoyo, false);
        check(
            r"C:\Program Files\HoYoPlay\games\Genshin Impact game\GenshinImpact.exe",
            hoyo,
            true,
        );
        check(
            r"C:\Program Files (x86)\Steam\steam.exe",
            "Valve Corp.",
            false,
        );
        let local = std::env::var("LOCALAPPDATA").unwrap();
        let discord = std::fs::read_dir(Path::new(&local).join("Discord"))
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path().join("Discord.exe"))
            .find(|p| p.exists())
            .unwrap();
        check(&discord.to_string_lossy(), "Discord Inc.", false);

        // Every Store app in the templates is installed here with exactly
        // the same family name and publisher.
        let store = store_apps().unwrap();
        let templates = services::builtin_templates();
        let template_store_apps = templates
            .iter()
            .flat_map(|t| &t.apps)
            .filter(|a| matches!(a, AppMatcher::Store { .. }));
        for t in template_store_apps {
            assert!(
                store.iter().any(|a| &a.matcher == t),
                "{t:?} not installed as written"
            );
        }
    }

    #[test]
    fn unsigned_files_fall_back_to_their_full_path() {
        let dir = std::env::temp_dir().join(format!("sa-prog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("game.exe");
        std::fs::write(&fake, b"not really a program").unwrap();
        let picked = describe(&fake, r"C:\Windows").unwrap();
        let AppMatcher::Win32 {
            exe,
            path,
            publisher,
        } = picked.matcher
        else {
            panic!("expected a Win32 program")
        };
        assert_eq!(exe, "game.exe");
        assert_eq!(publisher, None);
        assert_eq!(path.as_deref(), Some(fake.to_string_lossy().as_ref()));
        assert!(!picked.requires_admin && !picked.protected);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
