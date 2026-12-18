//! Remove only Flow's obsolete updater credential; public updates never read credentials.
#[cfg(windows)]
pub fn cleanup_legacy_token() {
    use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};
    let target: Vec<u16> = "Flow creator studio/private-updates"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // Best effort: cleanup must not prevent starting or checking public updates.
    unsafe {
        CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0);
    }
}
#[cfg(not(windows))]
pub fn cleanup_legacy_token() {}
