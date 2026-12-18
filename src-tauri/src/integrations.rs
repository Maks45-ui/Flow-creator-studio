use crate::err;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::{Mutex, atomic::{AtomicBool, Ordering}}};
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences { pub auto_check_updates: bool, pub discord_enabled: bool }
impl Default for Preferences { fn default() -> Self { Self { auto_check_updates: true, discord_enabled: true } } }
#[derive(Clone)]
pub struct Context { pub page: String, pub architecture: String }
pub struct Integrations {
    pub preferences: Mutex<Preferences>, pub discord_status: Mutex<String>, pub context: Mutex<Context>, pub stopped: AtomicBool,
}
impl Default for Integrations {
    fn default() -> Self { Self { preferences: Mutex::new(Preferences::default()), discord_status: Mutex::new("Подключаемся…".into()), context: Mutex::new(Context { page: "overview".into(), architecture: "sdxl".into() }), stopped: AtomicBool::new(false) } }
}
impl Integrations {
    pub fn load(&self, base: &Path) {
        if let Ok(bytes) = std::fs::read(base.join("integrations.json")) {
            if let Ok(preferences) = serde_json::from_slice(&bytes) { if let Ok(mut stored) = self.preferences.lock() { *stored = preferences; } }
        }
    }
    pub fn save(&self, base: &Path, preferences: Preferences) -> Result<(), String> {
        let mut stored = self.preferences.lock().map_err(err)?;
        std::fs::create_dir_all(base).map_err(err)?;
        std::fs::write(base.join("integrations.json"), serde_json::to_vec_pretty(&preferences).map_err(err)?).map_err(err)?;
        *stored = preferences; Ok(())
    }
    pub fn stop(&self) { self.stopped.store(true, Ordering::SeqCst); }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings { preferences: Preferences, token_configured: bool, discord_status: String, application_id: &'static str }
#[tauri::command]
pub fn get_integration_settings(state: tauri::State<'_, Integrations>) -> Result<Settings, String> {
    Ok(Settings { preferences: state.preferences.lock().map_err(err)?.clone(), token_configured: crate::credentials::read()?.is_some(), discord_status: state.discord_status.lock().map_err(err)?.clone(), application_id: crate::discord::APPLICATION_ID })
}
#[tauri::command]
pub fn save_integration_preferences(app: tauri::AppHandle, state: tauri::State<'_, Integrations>, preferences: Preferences) -> Result<(), String> {
    use tauri::Manager;
    state.save(&app.path().app_local_data_dir().map_err(err)?, preferences)
}
#[tauri::command]
pub fn save_update_token(token: String, state: tauri::State<'_, crate::updates::Updates>) -> Result<(), String> {
    if state.is_busy() { return Err("Дождитесь завершения операции обновлятора.".into()); }
    crate::credentials::save(&token)?; state.clear(); Ok(())
}
#[tauri::command]
pub fn delete_update_token(state: tauri::State<'_, crate::updates::Updates>) -> Result<(), String> {
    if state.is_busy() { return Err("Дождитесь завершения проверки или загрузки обновления.".into()); }
    crate::credentials::delete()?; state.clear(); Ok(())
}
#[tauri::command]
pub fn set_presence_context(page: String, architecture: String, state: tauri::State<'_, Integrations>) -> Result<(), String> {
    if !["overview", "dataset", "training", "settings"].contains(&page.as_str()) || !["sd15", "sdxl"].contains(&architecture.as_str()) { return Err("Неизвестный раздел студии.".into()); }
    *state.context.lock().map_err(err)? = Context { page, architecture }; Ok(())
}
