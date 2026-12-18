use crate::{credentials, err};
use serde::{Deserialize, Serialize};
use std::{sync::{Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};
use tauri::Manager;
use tauri_plugin_updater::{Update, UpdaterExt};
pub const REPOSITORY: &str = "Maks45-ui/Flow-creator-studio";
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot { pub status: String, pub current_version: String, pub version: Option<String>, pub notes: Option<String>, pub error: Option<String>, pub downloaded: u64, pub total: Option<u64>, pub checked_at: Option<u64> }
#[derive(Default)]
pub struct Updates { busy: AtomicBool, pub applying: AtomicBool, snapshot: Mutex<Snapshot>, pending: Mutex<Option<Update>> }
struct BusyGuard<'a>(&'a AtomicBool);
impl Drop for BusyGuard<'_> { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }
impl Updates {
    pub fn is_busy(&self) -> bool { self.busy.load(Ordering::SeqCst) }
    fn reserve(&self) -> Result<BusyGuard<'_>, String> {
        self.busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).map_err(|_| "Обновлятор уже выполняет операцию.".to_string())?;
        Ok(BusyGuard(&self.busy))
    }
    pub fn clear(&self) {
        if let Ok(mut pending) = self.pending.lock() { *pending = None; }
        if let Ok(mut snapshot) = self.snapshot.lock() { *snapshot = Snapshot { status: "idle".into(), current_version: env!("CARGO_PKG_VERSION").into(), ..Snapshot::default() }; }
    }
    fn snapshot(&self) -> Result<Snapshot, String> { Ok(self.snapshot.lock().map_err(err)?.clone()) }
    fn failure(&self, error: String) -> Result<Snapshot, String> {
        let mut state = self.snapshot.lock().map_err(err)?; state.status = "error".into(); state.error = Some(error); Ok(state.clone())
    }
    async fn check(&self, app: &tauri::AppHandle) -> Result<Snapshot, String> {
        let _busy = self.reserve()?;
        if let Ok(mut state) = self.snapshot.lock() { state.status = "checking".into(); state.error = None; state.downloaded = 0; state.total = None; }
        let result = self.check_inner(app).await;
        match result { Ok(snapshot) => Ok(snapshot), Err(error) => self.failure(error) }
    }
    async fn check_inner(&self, app: &tauri::AppHandle) -> Result<Snapshot, String> {
        let Some(token) = credentials::read()? else {
            self.clear(); let mut state = self.snapshot.lock().map_err(err)?;
            state.status = "auth_required".into(); return Ok(state.clone());
        };
        let release = latest_release(&token).await?;
        *self.pending.lock().map_err(err)? = None;
        let mut update = None;
        if let Some(release) = release {
            let asset = release.assets.iter().find(|asset| asset.name == "latest.json").ok_or("У последней версии нет подписанного пакета обновления. Попробуйте позже.")?;
            let endpoint = asset_url(asset.id);
            let before_exit = app.clone();
            let builder = app.updater_builder().endpoints(vec![endpoint.parse().map_err(err)?]).map_err(err)?
                .header("Authorization", format!("Bearer {token}")).map_err(|_| "Некорректный токен".to_string())?
                .header("Accept", "application/octet-stream").map_err(err)?
                .header("X-GitHub-Api-Version", "2022-11-28").map_err(err)?
                .timeout(Duration::from_secs(300))
                .on_before_exit(move || { before_exit.state::<crate::integrations::Integrations>().stop(); before_exit.state::<crate::installer::Installer>().stop(); before_exit.state::<crate::models::Downloader>().stop(); });
            update = builder.build().map_err(|_| "Не удалось настроить проверку подписи обновления.".to_string())?
                .check().await.map_err(|_| "Не удалось прочитать подписанное обновление. Проверьте токен и соединение.".to_string())?;
            if let Some(candidate) = &update {
                if !valid_asset_url(candidate.download_url.as_str()) || !release.assets.iter().any(|asset| asset_url(asset.id) == candidate.download_url.as_str() && asset.name == "Flow-Creator-Studio-Setup.exe") {
                    return Err("Пакет обновления ссылается на неизвестный источник.".into());
                }
            }
        }
        let mut state = self.snapshot.lock().map_err(err)?;
        state.current_version = env!("CARGO_PKG_VERSION").into(); state.checked_at = Some(crate::now_ms()); state.error = None;
        state.version = update.as_ref().map(|u| u.version.clone()); state.notes = update.as_ref().and_then(|u| u.body.clone());
        state.status = if update.is_some() { "available" } else { "up_to_date" }.into();
        *self.pending.lock().map_err(err)? = update;
        Ok(state.clone())
    }
}
fn asset_url(id: u64) -> String { format!("https://api.github.com/repos/{REPOSITORY}/releases/assets/{id}") }
pub fn valid_asset_url(url: &str) -> bool {
    let prefix = format!("https://api.github.com/repos/{REPOSITORY}/releases/assets/");
    url.strip_prefix(&prefix).is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
}
#[derive(Deserialize)]
struct Release { assets: Vec<Asset> }
#[derive(Deserialize)]
struct Asset { id: u64, name: String }
async fn latest_release(token: &str) -> Result<Option<Release>, String> {
    let response = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().map_err(err)?
        .get(format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"))
        .bearer_auth(token).header("Accept", "application/vnd.github+json").header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "Flow-Creator-Studio").send().await.map_err(|_| "Не удалось связаться с GitHub. Проверьте интернет.".to_string())?;
    match response.status().as_u16() {
        200 => {
            let bytes = response.bytes().await.map_err(|_| "Не удалось прочитать ответ GitHub.".to_string())?;
            if bytes.len() > 2 * 1024 * 1024 { return Err("Ответ GitHub слишком большой.".into()); }
            Ok(Some(serde_json::from_slice(&bytes).map_err(|_| "GitHub вернул некорректное описание версии.".to_string())?))
        },
        // GitHub hides private repositories behind 404 too; never report this as up-to-date.
        401 | 403 | 404 => Err("Нет доступа к приватным обновлениям. Нужен действующий GitHub-токен с Contents: read для Maks45-ui/Flow-creator-studio. Проверьте срок действия токена.".into()),
        code => Err(format!("GitHub временно недоступен (HTTP {code}). Попробуйте позже.")),
    }
}
#[tauri::command]
pub fn get_update_status(state: tauri::State<'_, Updates>) -> Result<Snapshot, String> { state.snapshot() }
#[tauri::command]
pub async fn check_updates(app: tauri::AppHandle, state: tauri::State<'_, Updates>) -> Result<Snapshot, String> { state.check(&app).await }
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle, state: tauri::State<'_, Updates>) -> Result<Snapshot, String> {
    let _busy = state.reserve()?;
    let update = state.pending.lock().map_err(err)?.clone().ok_or("Сначала проверьте наличие обновлений.")?;
    {
        let training = app.state::<crate::TrainingState>(); let guard = training.child.lock().map_err(err)?;
        if guard.is_some() || app.state::<crate::installer::Installer>().is_running() || app.state::<crate::models::Downloader>().is_running() {
            return Err("Завершите обучение, установку среды и загрузку моделей перед обновлением приложения.".into());
        }
        state.applying.store(true, Ordering::SeqCst);
    }
    let _applying = BusyGuard(&state.applying);
    {
        let mut snapshot = state.snapshot.lock().map_err(err)?; snapshot.status = "downloading".into(); snapshot.error = None; snapshot.downloaded = 0; snapshot.total = None;
    }
    let result = update.download(|chunk, total| {
        if let Ok(mut snapshot) = state.snapshot.lock() { snapshot.downloaded += chunk as u64; snapshot.total = total; }
    }, || { if let Ok(mut snapshot) = state.snapshot.lock() { snapshot.status = "verifying".into(); } }).await;
    match result {
        Err(_) => state.failure("Не удалось загрузить или проверить подпись обновления. Установка не запускалась. Повторите проверку версии.".into()),
        Ok(bytes) => {
            if let Ok(mut snapshot) = state.snapshot.lock() { snapshot.status = "installing".into(); }
            // The official plugin verifies signature AND signed version again before installing.
            match update.install(bytes) {
                Err(_) => state.failure("Не удалось запустить установщик обновления. Попробуйте снова после проверки версии.".into()),
                Ok(()) => state.snapshot(),
            }
        }
    }
}
pub fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        loop {
            let settings = app.state::<crate::integrations::Integrations>();
            if settings.stopped.load(Ordering::SeqCst) { break; }
            let enabled = settings.preferences.lock().map(|p| p.auto_check_updates).unwrap_or(false);
            let updater = app.state::<Updates>();
            if enabled && !updater.is_busy() { let _ = updater.check(&app).await; }
            tokio::time::sleep(Duration::from_secs(6 * 60 * 60)).await;
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authenticated_downloads_are_pinned_to_this_repository() {
        assert!(valid_asset_url(&asset_url(123)));
        for invalid in ["https://evil.example/123", "http://api.github.com/repos/Maks45-ui/Flow-creator-studio/releases/assets/123", "https://api.github.com/repos/another/repo/releases/assets/123", "https://api.github.com/repos/Maks45-ui/Flow-creator-studio/releases/assets/123?redirect=evil"] { assert!(!valid_asset_url(invalid)); }
    }
    #[test]
    fn update_operations_cannot_overlap() {
        let updater = Updates::default(); let guard = updater.reserve().unwrap(); assert!(updater.reserve().is_err()); drop(guard); assert!(updater.reserve().is_ok());
    }
    #[test]
    #[ignore = "Verifies the freshly built installer without running it"]
    fn updater_signature_smoke() {
        use base64::Engine;
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let installer = std::env::var("FLOW_SIGNED_INSTALLER").expect("CI only");
        let decode = |text: &str| String::from_utf8(base64::engine::general_purpose::STANDARD.decode(text.trim()).unwrap()).unwrap();
        let public_key = minisign_verify::PublicKey::decode(&decode(config["plugins"]["updater"]["pubkey"].as_str().unwrap())).unwrap();
        let signature = minisign_verify::Signature::decode(&decode(&std::fs::read_to_string(format!("{installer}.sig")).unwrap())).unwrap();
        let mut bytes = std::fs::read(installer).unwrap(); public_key.verify(&bytes, &signature, true).unwrap();
        assert!(signature.trusted_comment().split('\t').any(|field| field == format!("version:{}", env!("CARGO_PKG_VERSION"))));
        bytes[0] ^= 1; assert!(public_key.verify(&bytes, &signature, true).is_err());
    }
}
