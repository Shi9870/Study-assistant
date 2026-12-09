//! Running programs: listing them, matching them against the service
//! library, and closing one. Used only after the user agreed to program
//! monitoring (see `consent`).
//!
//! Matching is generic and data-driven: a Win32 rule matches by file name
//! plus signer and/or full path, a Store rule by Package Family Name (which
//! already encodes the publisher). The signer is only read for processes
//! whose file name matches some rule, and is cached by path.

use std::collections::HashMap;
use std::path::Path;

use windows::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, ERROR_SUCCESS, HANDLE, STILL_ACTIVE,
};
use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
};
use windows::core::PWSTR;

use crate::services::{AppMatcher, Service};

/// One running program as seen in a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    /// File name, e.g. `steam.exe`.
    pub exe: String,
    /// Full path, if Windows lets a normal-rights app read it.
    pub path: Option<String>,
    /// Set for Microsoft Store (packaged) apps.
    pub package_family_name: Option<String>,
}

fn same_path(a: &str, b: &str) -> bool {
    a.replace('/', "\\")
        .eq_ignore_ascii_case(&b.replace('/', "\\"))
}

/// Whether `m` describes `p`. `signer` reads a file's signer (cached by
/// the caller); it is only called when name and path already match.
pub fn matches(m: &AppMatcher, p: &Proc, signer: &mut impl FnMut(&str) -> Option<String>) -> bool {
    match m {
        AppMatcher::Store {
            package_family_name,
            ..
        } => p.package_family_name.as_deref() == Some(package_family_name.as_str()),
        AppMatcher::Win32 {
            exe,
            path,
            publisher,
        } => {
            if !p.exe.eq_ignore_ascii_case(exe) {
                return false;
            }
            if let Some(want) = path
                && !p.path.as_deref().is_some_and(|got| same_path(got, want))
            {
                return false;
            }
            match publisher {
                None => path.is_some(), // a rule needs a signer or a path
                Some(want) => p
                    .path
                    .as_deref()
                    .and_then(signer)
                    .is_some_and(|got| &got == want),
            }
        }
    }
}

/// The services that list `p`.
pub fn services_for<'a>(
    services: &'a [Service],
    p: &Proc,
    signer: &mut impl FnMut(&str) -> Option<String>,
) -> Vec<&'a Service> {
    services
        .iter()
        .filter(|s| s.apps.iter().any(|m| matches(m, p, signer)))
        .collect()
}

/// Reads signers once per path.
#[derive(Default)]
pub struct SignerCache(HashMap<String, Option<String>>);

impl SignerCache {
    pub fn get(&mut self, path: &str) -> Option<String> {
        self.0
            .entry(path.to_lowercase())
            .or_insert_with(|| crate::programs::signer_of(Path::new(path)))
            .clone()
    }
}

// ---- Windows ---------------------------------------------------------------

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful Open/Create call.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn utf16_until_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Process ids and file names of everything running (cheap; no handles).
pub fn list_names() -> windows::core::Result<Vec<(u32, String)>> {
    // SAFETY: plain Toolhelp snapshot walk; the entry struct is sized first.
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut ok = Process32FirstW(snap.0, &mut entry).is_ok();
        while ok {
            out.push((entry.th32ProcessID, utf16_until_nul(&entry.szExeFile)));
            ok = Process32NextW(snap.0, &mut entry).is_ok();
        }
        Ok(out)
    }
}

/// Full path and package family of one process. Both are `None` when
/// Windows refuses (protected or already exited processes).
pub fn details(pid: u32, exe: String) -> Proc {
    let mut p = Proc {
        pid,
        exe,
        path: None,
        package_family_name: None,
    };
    // SAFETY: the handle is closed by `Handle`; buffers are sized for the calls.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return p;
        };
        let h = Handle(h);
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
            .is_ok()
        {
            p.path = Some(String::from_utf16_lossy(&buf[..len as usize]));
        }
        let mut pfn = [0u16; 256];
        let mut len = pfn.len() as u32;
        if GetPackageFamilyName(h.0, &mut len, Some(PWSTR(pfn.as_mut_ptr()))) == ERROR_SUCCESS {
            p.package_family_name = Some(utf16_until_nul(&pfn));
        }
    }
    p
}

#[derive(Debug, PartialEq, Eq)]
pub enum CloseResult {
    Closed,
    /// Windows refused, usually because the program runs as administrator.
    AccessDenied,
    /// It had already exited.
    Gone,
}

/// Ends a process. Only ever called for programs the user listed in a
/// service; system programs and this app can never be listed.
pub fn close(pid: u32) -> CloseResult {
    // SAFETY: the handle is closed by `Handle`.
    unsafe {
        let access = PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
        let h = match OpenProcess(access, false, pid) {
            Ok(h) => Handle(h),
            Err(e) if e.code() == E_ACCESSDENIED => return CloseResult::AccessDenied,
            Err(_) => return CloseResult::Gone,
        };
        match TerminateProcess(h.0, 1) {
            Ok(()) => CloseResult::Closed,
            // Windows also says "access denied" for a process that has
            // already exited, so check before calling it an admin program.
            Err(_) if has_exited(&h) => CloseResult::Gone,
            Err(e) if e.code() == E_ACCESSDENIED => CloseResult::AccessDenied,
            Err(_) => CloseResult::Gone,
        }
    }
}

fn has_exited(h: &Handle) -> bool {
    let mut code = 0u32;
    // SAFETY: `h` was opened with PROCESS_QUERY_LIMITED_INFORMATION.
    unsafe { GetExitCodeProcess(h.0, &mut code) }.is_ok() && code != STILL_ACTIVE.0 as u32
}

#[cfg(test)]
#[path = "processes_tests.rs"]
mod tests;
