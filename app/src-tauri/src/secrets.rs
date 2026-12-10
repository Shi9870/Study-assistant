//! Secrets (bot tokens, API keys) live only in Windows Credential Manager,
//! under the current user, never in settings, the database, code or logs
//! (CLAUDE.md). Errors never carry the secret itself.

use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    /// The user's own Discord bot, for the phone reminder.
    DiscordBot,
    #[cfg(test)]
    Test,
}

impl Secret {
    fn target(self) -> &'static str {
        match self {
            Self::DiscordBot => "StudyAssistant/discord-bot",
            #[cfg(test)]
            Self::Test => "StudyAssistant/test-only",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretError {
    /// Empty, too long, or with characters that cannot be a key.
    Invalid,
    /// Credential Manager refused; the Windows error code.
    System(i32),
}

impl std::fmt::Display for SecretError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid => write!(f, "invalid secret"),
            Self::System(code) => write!(f, "Credential Manager error {code:#x}"),
        }
    }
}

/// Keys are printable ASCII without spaces, as tokens and API keys are.
pub fn validate(value: &str) -> Result<(), SecretError> {
    let ok = !value.is_empty()
        && value.len() <= CRED_MAX_CREDENTIAL_BLOB_SIZE as usize
        && value.bytes().all(|b| b.is_ascii_graphic());
    if ok {
        Ok(())
    } else {
        Err(SecretError::Invalid)
    }
}

fn system(e: windows::core::Error) -> SecretError {
    SecretError::System(e.code().0)
}

fn not_found(e: &windows::core::Error) -> bool {
    e.code() == ERROR_NOT_FOUND.to_hresult()
}

pub fn write(secret: Secret, value: &str) -> Result<(), SecretError> {
    validate(value)?;
    let target = HSTRING::from(secret.target());
    let mut blob = value.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_ptr() as *mut u16),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: every pointer in `cred` outlives the call.
    let result = unsafe { CredWriteW(&cred, 0) };
    blob.fill(0);
    result.map_err(system)
}

/// The stored value, or None if there is none.
pub fn read(secret: Secret) -> Result<Option<String>, SecretError> {
    let target = HSTRING::from(secret.target());
    let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: on success `cred` points to a block freed below with CredFree.
    match unsafe { CredReadW(&target, CRED_TYPE_GENERIC, None, &mut cred) } {
        Ok(()) => {}
        Err(e) if not_found(&e) => return Ok(None),
        Err(e) => return Err(system(e)),
    }
    // SAFETY: CredReadW succeeded, so `cred` and its blob are valid.
    let value = unsafe {
        let c = &*cred;
        let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let value = String::from_utf8(bytes.to_vec()).ok();
        CredFree(cred as *const _);
        value
    };
    value.map(Some).ok_or(SecretError::Invalid)
}

pub fn exists(secret: Secret) -> bool {
    matches!(read(secret), Ok(Some(_)))
}

/// Removes the secret; nothing stored is not an error.
pub fn delete(secret: Secret) -> Result<(), SecretError> {
    let target = HSTRING::from(secret.target());
    // SAFETY: a plain call with a valid string.
    match unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(e) if not_found(&e) => Ok(()),
        Err(e) => Err(system(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_key_like_values_are_accepted() {
        assert!(validate("MTA2.abc-DEF_123").is_ok());
        assert_eq!(validate(""), Err(SecretError::Invalid));
        assert_eq!(validate("has space"), Err(SecretError::Invalid));
        assert_eq!(validate("換行\n"), Err(SecretError::Invalid));
        assert_eq!(validate(&"x".repeat(2561)), Err(SecretError::Invalid));
    }

    /// Touches the real Credential Manager under a test-only name.
    /// Run with `cargo test --lib -- --ignored secrets`.
    #[test]
    #[ignore]
    fn stores_reads_and_deletes_in_credential_manager() {
        delete(Secret::Test).unwrap();
        assert_eq!(read(Secret::Test).unwrap(), None);
        write(Secret::Test, "abc.DEF-123").unwrap();
        assert_eq!(read(Secret::Test).unwrap().as_deref(), Some("abc.DEF-123"));
        assert!(exists(Secret::Test));
        delete(Secret::Test).unwrap();
        assert!(!exists(Secret::Test));
        delete(Secret::Test).unwrap(); // already gone: fine
    }
}
