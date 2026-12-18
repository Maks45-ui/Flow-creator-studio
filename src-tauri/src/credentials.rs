//! The updater token is scoped to Flow and never stored in project JSON or localStorage.
const TARGET: &str = "Flow creator studio/private-updates";
pub fn validate_token(token: &str) -> Result<&str, String> {
    let token = token.trim();
    if token.len() < 20 || token.len() > 512 || !token.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
        return Err("Укажите GitHub Personal Access Token с доступом Contents: read к приватному репозиторию Flow.".into());
    }
    Ok(token)
}
#[cfg(windows)]
pub fn read() -> Result<Option<String>, String> {
    use windows_sys::Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::{CredReadW, CredFree, CREDENTIALW, CRED_TYPE_GENERIC}};
    let target: Vec<u16> = TARGET.encode_utf16().chain(Some(0)).collect();
    let mut pointer: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut pointer) == 0 {
            let error = std::io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_NOT_FOUND as i32) { Ok(None) } else { Err("Windows не смог прочитать сохранённый токен.".into()) };
        }
        let credential = &*pointer;
        let result = if credential.CredentialBlobSize > 0 && credential.CredentialBlobSize <= 512 && !credential.CredentialBlob.is_null() {
            String::from_utf8(std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize).to_vec()).ok()
        } else { None };
        CredFree(pointer as _); Ok(result)
    }
}
#[cfg(windows)]
pub fn save(token: &str) -> Result<(), String> {
    use windows_sys::Win32::Security::Credentials::{CredWriteW, CREDENTIALW, CRED_TYPE_GENERIC, CRED_PERSIST_LOCAL_MACHINE};
    let token = validate_token(token)?;
    let mut target: Vec<u16> = TARGET.encode_utf16().chain(Some(0)).collect();
    let mut username: Vec<u16> = "GitHub updates".encode_utf16().chain(Some(0)).collect();
    let credential = CREDENTIALW { Type: CRED_TYPE_GENERIC, TargetName: target.as_mut_ptr(), UserName: username.as_mut_ptr(),
        CredentialBlobSize: token.len() as u32, CredentialBlob: token.as_ptr() as *mut u8, Persist: CRED_PERSIST_LOCAL_MACHINE, ..CREDENTIALW::default() };
    if unsafe { CredWriteW(&credential, 0) } == 0 { return Err("Windows не смог сохранить токен в диспетчере учётных данных.".into()); }
    Ok(())
}
#[cfg(windows)]
pub fn delete() -> Result<(), String> {
    use windows_sys::Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC}};
    let target: Vec<u16> = TARGET.encode_utf16().chain(Some(0)).collect();
    if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 && std::io::Error::last_os_error().raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
        return Err("Не удалось удалить токен из Windows.".into());
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn read() -> Result<Option<String>, String> { Ok(None) }
#[cfg(not(windows))]
pub fn save(_: &str) -> Result<(), String> { Err("Хранение токена поддерживается в Windows.".into()) }
#[cfg(not(windows))]
pub fn delete() -> Result<(), String> { Ok(()) }
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_cannot_inject_http_headers() {
        assert!(validate_token("github_pat_example_read_only_token").is_ok());
        assert!(validate_token("github_pat_example\r\nHost: evil.example").is_err());
        assert!(validate_token("short").is_err());
    }
}
