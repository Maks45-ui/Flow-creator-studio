#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod install_process;
mod installer;
mod models;
mod credentials;
mod integrations;
mod discord;
mod updates;

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::Manager;
use std::{
    fs,
    io::{BufReader, Cursor, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    #[serde(default = "default_engine_mode")]
    engine_mode: String,
    name: String,
    trigger: String,
    architecture: String,
    model: String,
    #[serde(default)]
    model_id: String,
    dataset_dir: String,
    output_dir: String,
    python: String,
    scripts_dir: String,
    epochs: u32,
    rank: u32,
    learning_rate: f64,
    repeats: u32,
    precision: String,
}

fn default_engine_mode() -> String { "managed".into() }

#[derive(Clone, Serialize)]
struct DatasetImage {
    name: String,
    preview: String,
    caption: String,
    width: u32,
    height: u32,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Runtime {
    status: String,
    logs: Vec<String>,
    step: u64,
    total: u64,
    started_at: Option<u64>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self { status: "idle".into(), logs: vec![], step: 0, total: 0, started_at: None }
    }
}

#[derive(Default)]
struct TrainingState {
    child: Mutex<Option<Child>>,
    runtime: Arc<Mutex<Runtime>>,
}

fn err(error: impl std::fmt::Display) -> String { error.to_string() }
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}
fn canonical_dir(value: &str) -> Result<PathBuf, String> {
    let path = fs::canonicalize(value).map_err(|e| format!("Папка недоступна: {value}. {e}"))?;
    if !path.is_dir() { return Err(format!("Это не папка: {value}")); }
    Ok(path)
}
fn image_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(err)? {
        let entry = entry.map_err(err)?;
        let path = entry.path();
        if !entry.file_type().map_err(err)?.is_file() { continue; }
        let extension = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
        if ["png", "jpg", "jpeg", "webp"].contains(&extension.as_str()) { files.push(path); }
    }
    files.sort();
    Ok(files)
}

#[tauri::command]
fn scan_dataset(dir: String) -> Result<Vec<DatasetImage>, String> {
    let path = canonical_dir(&dir)?;
    let files = image_files(&path)?;
    if files.len() > 200 { return Err("В этой версии поддерживается до 200 изображений в одном датасете.".into()); }
    let mut results = Vec::new();
    for file in files {
        if fs::metadata(&file).map_err(err)?.len() > 30 * 1024 * 1024 {
            return Err(format!("Файл больше 30 МБ: {}", file.display()));
        }
        let mut reader = image::ImageReader::open(&file).map_err(err)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(256 * 1024 * 1024);
        reader.limits(limits);
        let img = reader.decode().map_err(|e| format!("Не удалось прочитать {}: {e}", file.display()))?;
        let width = img.width();
        let height = img.height();
        let mut bytes = Cursor::new(Vec::new());
        img.thumbnail(440, 440).to_rgb8().write_to(&mut bytes, image::ImageFormat::Jpeg).map_err(err)?;
        let caption = match fs::read_to_string(file.with_extension("txt")) {
            Ok(text) => text.chars().take(8000).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("Не удалось прочитать подпись {}: {e}", file.display())),
        };
        results.push(DatasetImage {
            name: file.file_name().ok_or("Некорректное имя файла")?.to_string_lossy().to_string(),
            preview: format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())),
            caption, width, height,
        });
    }
    Ok(results)
}

#[tauri::command]
fn save_caption(dir: String, name: String, caption: String, state: tauri::State<'_, TrainingState>) -> Result<(), String> {
    let guard = state.child.lock().map_err(err)?;
    if guard.is_some() { return Err("Нельзя менять подписи во время обучения.".into()); }
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains(':') || caption.chars().count() > 8000 {
        return Err("Недопустимое имя или слишком длинная подпись.".into());
    }
    let root = canonical_dir(&dir)?;
    let file = fs::canonicalize(root.join(&name)).map_err(err)?;
    if file.parent() != Some(root.as_path()) || !image_files(&root)?.contains(&file) {
        return Err("Изображение не найдено в датасете.".into());
    }
    let destination = file.with_extension("txt");
    if let Ok(meta) = fs::symlink_metadata(&destination) {
        if meta.file_type().is_symlink() { return Err("Подпись не должна быть символической ссылкой.".into()); }
    }
    fs::write(destination, caption).map_err(err)
}

fn quiet_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

fn engine_paths(python: &str, scripts_dir: &str) -> Result<(PathBuf, PathBuf), String> {
    let python = fs::canonicalize(python).map_err(|e| format!("Интерпретатор недоступен: {e}"))?;
    if !python.is_file() { return Err("Укажите файл интерпретатора среды Kohya.".into()); }
    let scripts = canonical_dir(scripts_dir)?;
    for name in ["train_network.py", "sdxl_train_network.py"] {
        if !scripts.join(name).is_file() { return Err(format!("В папке sd-scripts не найден {name}")); }
    }
    Ok((python, scripts))
}

#[tauri::command]
fn get_engine_status(app: tauri::AppHandle, installer: tauri::State<'_, installer::Installer>) -> Result<installer::Snapshot, String> {
    installer.restore(&app.path().app_local_data_dir().map_err(err)?)
}

#[tauri::command]
fn install_engine(app: tauri::AppHandle, installer: tauri::State<'_, installer::Installer>, training: tauri::State<'_, TrainingState>) -> Result<installer::Snapshot, String> {
    let guard = training.child.lock().map_err(err)?;
    if app.state::<updates::Updates>().applying.load(std::sync::atomic::Ordering::SeqCst) { return Err("Дождитесь завершения обновления приложения.".into()); }
    if guard.is_some() { return Err("Дождитесь окончания обучения перед установкой среды.".into()); }
    installer.start(app.path().app_local_data_dir().map_err(err)?)
}

#[tauri::command]
fn cancel_engine_install(installer: tauri::State<'_, installer::Installer>) -> Result<installer::Snapshot, String> {
    installer.stop(); installer.snapshot()
}

#[tauri::command]
fn set_engine_directory(directory: Option<String>, app: tauri::AppHandle, installer: tauri::State<'_, installer::Installer>, training: tauri::State<'_, TrainingState>) -> Result<installer::Snapshot, String> {
    let guard = training.child.lock().map_err(err)?;
    if guard.is_some() { return Err("Дождитесь окончания обучения перед сменой папки Kohya.".into()); }
    if app.state::<updates::Updates>().applying.load(std::sync::atomic::Ordering::SeqCst) { return Err("Дождитесь завершения обновления приложения.".into()); }
    installer.set_directory(&app.path().app_local_data_dir().map_err(err)?, directory)
}

#[tauri::command]
fn get_models(app: tauri::AppHandle, models: tauri::State<'_, models::Downloader>) -> Result<models::Snapshot, String> {
    models.snapshot(&app.path().app_local_data_dir().map_err(err)?)
}
#[tauri::command]
fn download_model(id: String, app: tauri::AppHandle, models: tauri::State<'_, models::Downloader>) -> Result<models::Snapshot, String> {
    let training = app.state::<TrainingState>(); let _guard = training.child.lock().map_err(err)?;
    if app.state::<updates::Updates>().applying.load(std::sync::atomic::Ordering::SeqCst) { return Err("Дождитесь завершения обновления приложения.".into()); }
    models.start(app.path().app_local_data_dir().map_err(err)?, &id)
}
#[tauri::command]
fn pause_model_download(models: tauri::State<'_, models::Downloader>) {
    models.stop();
}

#[tauri::command]
fn set_models_directory(directory: Option<String>, app: tauri::AppHandle, models: tauri::State<'_, models::Downloader>, training: tauri::State<'_, TrainingState>) -> Result<models::Snapshot, String> {
    let guard = training.child.lock().map_err(err)?;
    if guard.is_some() { return Err("Дождитесь окончания обучения перед сменой папки моделей.".into()); }
    if app.state::<updates::Updates>().applying.load(std::sync::atomic::Ordering::SeqCst) { return Err("Дождитесь завершения обновления приложения.".into()); }
    models.set_directory(&app.path().app_local_data_dir().map_err(err)?, directory)
}

#[tauri::command]
async fn check_engine(python: String, scripts_dir: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (python, scripts) = engine_paths(&python, &scripts_dir)?;
        let output = quiet_command(&python).current_dir(scripts)
            .args(["-c", "import torch, accelerate, safetensors; print('PyTorch ' + torch.__version__ + ' | CUDA: ' + str(torch.cuda.is_available()))"])
            .output().map_err(err)?;
        if !output.status.success() {
            return Err(format!("Среда не готова: {}", String::from_utf8_lossy(&output.stderr).chars().take(2000).collect::<String>()));
        }
        Ok(format!("Среда отвечает: {}", String::from_utf8_lossy(&output.stdout).trim()))
    }).await.map_err(err)?
}

fn validate_config(c: &Config) -> Result<(), String> {
    let name = c.name.trim();
    if name.is_empty() || name.chars().count() > 80 || !name.chars().all(|ch| ch.is_alphanumeric() || "_ -".contains(ch)) {
        return Err("Название должно содержать до 80 букв, цифр, пробелов, дефисов или подчёркиваний.".into());
    }
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];
    if reserved.contains(&name.to_uppercase().as_str()) { return Err("Выберите другое имя LoRA: это системное имя Windows.".into()); }
    if !["sdxl", "sd15"].contains(&c.architecture.as_str()) { return Err("Неизвестная архитектура.".into()); }
    if c.trigger.trim().is_empty() || c.trigger.chars().count() > 100 { return Err("Укажите триггер длиной до 100 символов.".into()); }
    if !(1..=100).contains(&c.epochs) || !(1..=100).contains(&c.repeats) || ![16, 32, 64, 128].contains(&c.rank) {
        return Err("Недопустимые эпохи, повторы или ранг LoRA.".into());
    }
    if !c.learning_rate.is_finite() || c.learning_rate <= 0.0 || c.learning_rate > 0.01 { return Err("Некорректный learning rate.".into()); }
    if !["fp16", "bf16"].contains(&c.precision.as_str()) { return Err("Неизвестная точность.".into()); }
    Ok(())
}

#[derive(Serialize)]
struct DatasetConfig { general: General, datasets: Vec<Dataset> }
#[derive(Serialize)]
struct General { caption_extension: &'static str, shuffle_caption: bool, keep_tokens: u8 }
#[derive(Serialize)]
struct Dataset { resolution: u32, batch_size: u8, enable_bucket: bool, subsets: Vec<Subset> }
#[derive(Serialize)]
struct Subset { image_dir: String, num_repeats: u32, class_tokens: String }

fn dataset_toml(c: &Config, dir: &Path) -> Result<String, String> {
    toml::to_string_pretty(&DatasetConfig {
        general: General { caption_extension: ".txt", shuffle_caption: true, keep_tokens: 1 },
        datasets: vec![Dataset {
            resolution: if c.architecture == "sdxl" { 1024 } else { 512 }, batch_size: 1, enable_bucket: true,
            subsets: vec![Subset { image_dir: dir.to_string_lossy().to_string(), num_repeats: c.repeats, class_tokens: c.trigger.trim().to_owned() }],
        }],
    }).map_err(err)
}

fn append_log(runtime: &Arc<Mutex<Runtime>>, text: String) {
    if text.trim().is_empty() { return; }
    if let Ok(mut runtime) = runtime.lock() {
        // tqdm prints progress as “123/1000”; ignore any surrounding terminal formatting.
        for token in text.split_whitespace() {
            if let Some((left, right)) = token.split_once('/') {
                if let (Ok(step), Ok(total)) = (left.parse::<u64>(), right.trim_end_matches([',', ']']).parse::<u64>()) {
                    if total == runtime.total && step <= total { runtime.step = step; }
                }
            }
        }
        runtime.logs.push(text);
        if runtime.logs.len() > 500 { runtime.logs.remove(0); }
    }
}

fn stream_logs(reader: impl Read + Send + 'static, runtime: Arc<Mutex<Runtime>>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buffer = [0_u8; 4096];
        let mut line = Vec::new();
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => for byte in &buffer[..count] {
                    if *byte == b'\n' || *byte == b'\r' || line.len() >= 16000 {
                        append_log(&runtime, String::from_utf8_lossy(&line).to_string()); line.clear();
                    } else { line.push(*byte); }
                },
            }
        }
        append_log(&runtime, String::from_utf8_lossy(&line).to_string());
    });
}

#[tauri::command]
fn start_training(mut config: Config, app: tauri::AppHandle, installer: tauri::State<'_, installer::Installer>, state: tauri::State<'_, TrainingState>) -> Result<Runtime, String> {
    let mut child_slot = state.child.lock().map_err(err)?;
    if app.state::<updates::Updates>().applying.load(std::sync::atomic::Ordering::SeqCst) { return Err("Дождитесь завершения обновления приложения.".into()); }
    if child_slot.is_some() { return Err("Обучение уже запущено.".into()); }
    if installer.is_running() { return Err("Дождитесь завершения установки Kohya.".into()); }
    if config.engine_mode == "managed" {
        let managed = installer.restore(&app.path().app_local_data_dir().map_err(err)?)?;
        if managed.status != "installed" { return Err("Установите Kohya в настройках приложения.".into()); }
        if !managed.health.as_ref().is_some_and(|health| health.cuda_available) {
            return Err("Среда установлена, но CUDA не готова. Нужны NVIDIA Turing или новее и актуальный драйвер. После обновления нажмите «Проверить и восстановить».".into());
        }
        config.python = managed.python; config.scripts_dir = managed.scripts_dir;
        if config.output_dir.trim().is_empty() { config.output_dir = managed.output_dir; }
    } else if config.engine_mode != "external" { return Err("Неизвестный режим среды обучения.".into()); }
    if !config.model_id.is_empty() {
        config.model = models::selected_path(&app.path().app_local_data_dir().map_err(err)?, &config.model_id, &config.architecture)?.to_string_lossy().into();
    }
    validate_config(&config)?;
    let (python, scripts) = engine_paths(&config.python, &config.scripts_dir)?;
    let dataset = canonical_dir(&config.dataset_dir)?;
    let files = image_files(&dataset)?;
    if files.is_empty() || files.len() > 200 { return Err("В папке должно быть от 1 до 200 изображений.".into()); }
    for file in &files {
        if fs::metadata(file).map_err(err)?.len() > 30 * 1024 * 1024 { return Err(format!("Файл больше 30 МБ: {}", file.display())); }
    }
    let model = fs::canonicalize(&config.model).map_err(|e| format!("Базовая модель недоступна: {e}"))?;
    if !model.is_file() { return Err("Укажите файл базовой модели.".into()); }
    let output = canonical_dir(&config.output_dir)?;
    // Each run gets a fresh directory: an existing LoRA is never overwritten.
    let run_dir = output.join(format!("{}_{}", config.name.trim(), now_ms()));
    fs::create_dir(&run_dir).map_err(err)?;
    let dataset_config = run_dir.join("dataset.toml");
    fs::write(&dataset_config, dataset_toml(&config, &dataset)?).map_err(err)?;
    let script = scripts.join(if config.architecture == "sdxl" { "sdxl_train_network.py" } else { "train_network.py" });
    let mut command = quiet_command(&python);
    command.current_dir(&scripts).env("PYTHONUNBUFFERED", "1").env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8")
        .arg("-u").arg(script)
        .arg("--pretrained_model_name_or_path").arg(model)
        .arg("--dataset_config").arg(&dataset_config)
        .arg("--output_dir").arg(&run_dir)
        .arg("--output_name").arg(config.name.trim())
        .args(["--save_model_as", "safetensors", "--network_module", "networks.lora"])
        .arg("--network_dim").arg(config.rank.to_string())
        .arg("--network_alpha").arg((config.rank / 2).to_string())
        .arg("--learning_rate").arg(config.learning_rate.to_string())
        .arg("--max_train_epochs").arg(config.epochs.to_string())
        .args(["--save_every_n_epochs", "1", "--optimizer_type", "AdamW", "--lr_scheduler", "constant"])
        .arg("--mixed_precision").arg(&config.precision)
        .args(["--gradient_checkpointing", "--cache_latents", "--sdpa", "--max_data_loader_n_workers", "0"])
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if config.architecture == "sdxl" { command.arg("--no_half_vae"); }
    let mut child = command.spawn().map_err(|e| format!("Не удалось запустить движок: {e}"))?;
    let runtime = Runtime {
        status: "running".into(),
        logs: vec![format!("Результат: {}", run_dir.display()), "Запущен процесс sd-scripts. Инициализация модели может занять несколько минут.".into()],
        step: 0,
        total: files.len() as u64 * config.repeats as u64 * config.epochs as u64,
        started_at: Some(now_ms()),
    };
    *state.runtime.lock().map_err(err)? = runtime.clone();
    if let Some(stdout) = child.stdout.take() { stream_logs(stdout, state.runtime.clone()); }
    if let Some(stderr) = child.stderr.take() { stream_logs(stderr, state.runtime.clone()); }
    *child_slot = Some(child);
    Ok(runtime)
}

#[tauri::command]
fn get_runtime(state: tauri::State<'_, TrainingState>) -> Result<Runtime, String> {
    let mut slot = state.child.lock().map_err(err)?;
    if let Some(child) = slot.as_mut() {
        if let Some(exit) = child.try_wait().map_err(err)? {
            let mut runtime = state.runtime.lock().map_err(err)?;
            runtime.status = if exit.success() { "completed" } else { "failed" }.into();
            runtime.logs.push(format!("Процесс завершён: {exit}"));
            if exit.success() { runtime.step = runtime.total; }
            *slot = None;
        }
    }
    let runtime = state.runtime.lock().map_err(err)?.clone();
    Ok(runtime)
}

#[tauri::command]
fn stop_training(state: tauri::State<'_, TrainingState>) -> Result<Runtime, String> {
    let mut slot = state.child.lock().map_err(err)?;
    if let Some(child) = slot.as_mut() {
        child.kill().map_err(err)?;
        child.wait().map_err(err)?;
        *slot = None;
        let mut runtime = state.runtime.lock().map_err(err)?;
        runtime.status = "stopped".into();
        runtime.logs.push("Остановлено пользователем. Последний шаг может быть не сохранён.".into());
    }
    let runtime = state.runtime.lock().map_err(err)?.clone();
    Ok(runtime)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(TrainingState::default())
        .manage(installer::Installer::default())
        .manage(models::Downloader::default())
        .manage(integrations::Integrations::default())
        .manage(updates::Updates::default())
        .setup(|app| {
            credentials::cleanup_legacy_token();
            app.state::<integrations::Integrations>().load(&app.path().app_local_data_dir()?);
            app.state::<updates::Updates>().clear();
            discord::start(app.handle().clone()); updates::start(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![scan_dataset, save_caption, check_engine, start_training, get_runtime, stop_training, get_engine_status, install_engine, cancel_engine_install, set_engine_directory, get_models, download_model, pause_model_download, set_models_directory,
            integrations::get_integration_settings, integrations::save_integration_preferences, integrations::set_presence_context,
            updates::get_update_status, updates::check_updates, updates::install_update])
        .build(tauri::generate_context!())
        .expect("Не удалось открыть Flow creator studio")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<installer::Installer>().stop();
                app.state::<models::Downloader>().stop();
                app.state::<integrations::Integrations>().stop();
                let state = app.state::<TrainingState>();
                if let Ok(mut slot) = state.child.lock() {
                    if let Some(child) = slot.as_mut() { let _ = child.kill(); let _ = child.wait(); }
                };
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Config {
        Config { engine_mode: "managed".into(), name: "Мой стиль".into(), trigger: "my_style".into(), architecture: "sdxl".into(), model: String::new(), model_id: String::new(), dataset_dir: String::new(), output_dir: String::new(), python: String::new(), scripts_dir: String::new(), epochs: 10, rank: 32, learning_rate: 0.0001, repeats: 10, precision: "fp16".into() }
    }
    #[test]
    fn paths_are_serialized_as_toml_strings() {
        let text = dataset_toml(&config(), Path::new("C:\\Users\\Максим\\data")).unwrap();
        let value: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(value["datasets"][0]["subsets"][0]["image_dir"].as_str(), Some("C:\\Users\\Максим\\data"));
    }
    #[test]
    fn rejects_output_path_in_name() {
        let mut c = config(); c.name = "../bad".into(); assert!(validate_config(&c).is_err());
        c.name = "CON".into(); assert!(validate_config(&c).is_err());
    }
    #[test]
    fn progress_only_uses_training_total() {
        let r = Arc::new(Mutex::new(Runtime { total: 1000, ..Runtime::default() }));
        append_log(&r, "loading 5/10".into()); assert_eq!(r.lock().unwrap().step, 0);
        append_log(&r, "steps: 10% | 100/1000 [01:00]".into()); assert_eq!(r.lock().unwrap().step, 100);
    }
}
