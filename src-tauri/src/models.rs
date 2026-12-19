use crate::err;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::{self, File, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, UNIX_EPOCH}};

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String, pub name: String, pub architecture: String, pub description: String,
    pub file_name: String, pub size: u64, pub sha256: String, pub url: String,
    pub source: String, pub publisher: String, pub license: String, pub license_url: String,
}
pub fn catalog() -> Vec<Model> { serde_json::from_str(include_str!("model-catalog.json")).expect("Invalid model catalog") }
fn find(id: &str) -> Result<Model, String> { catalog().into_iter().find(|m| m.id == id).ok_or_else(|| "Неизвестная базовая модель.".into()) }
fn model_path(directory: &Path, model: &Model) -> PathBuf { directory.join(&model.file_name) }
fn partial_path(base: &Path, model: &Model) -> PathBuf { model_path(base, model).with_extension("safetensors.partial") }
fn receipt_path(base: &Path, model: &Model) -> PathBuf { model_path(base, model).with_extension("verified.json") }
#[derive(Deserialize, Serialize)]
struct Receipt { sha256: String, size: u64, modified: u128 }
#[derive(Deserialize, Serialize)]
struct Location { directory: PathBuf }
#[derive(Deserialize, Serialize)]
struct PartialOwner { sha256: String, size: u64 }
fn configured_directory(base: &Path) -> Result<PathBuf, String> {
    match fs::read(base.join("model-location.json")) {
        Ok(bytes) => {
            let location: Location = serde_json::from_slice(&bytes).map_err(|_| "Не удалось прочитать папку моделей. Выберите папку заново или нажмите «По умолчанию».".to_string())?;
            if !location.directory.is_absolute() { return Err("Папка моделей должна быть абсолютным путём.".into()); }
            Ok(location.directory)
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(base.join("models")),
        Err(error) => Err(format!("Не удалось прочитать настройки папки моделей: {error}")),
    }
}
fn partial_owner_path(directory: &Path, model: &Model) -> PathBuf { model_path(directory, model).with_extension("flow-download.json") }
fn owns_partial(directory: &Path, model: &Model) -> bool {
    fs::read(partial_owner_path(directory, model)).ok().and_then(|bytes| serde_json::from_slice::<PartialOwner>(&bytes).ok())
        .is_some_and(|owner| owner.sha256 == model.sha256 && owner.size == model.size)
}
fn mark_partial(directory: &Path, model: &Model) -> Result<(), String> {
    let path = partial_owner_path(directory, model);
    let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
    fs::write(&temporary, serde_json::to_vec(&PartialOwner { sha256: model.sha256.clone(), size: model.size }).map_err(err)?).map_err(err)?;
    fs::rename(temporary, path).map_err(err)
}
fn adopt_legacy_partial(base: &Path, directory: &Path, model: &Model) -> Result<(), String> {
    if directory == base.join("models") && partial_path(directory, model).is_file() && !partial_owner_path(directory, model).exists() { mark_partial(directory, model)?; }
    Ok(())
}
fn stamp(path: &Path) -> Result<(u64, u128), String> {
    let meta = fs::metadata(path).map_err(err)?;
    if !meta.is_file() { return Err("Файл модели недоступен.".into()); }
    Ok((meta.len(), meta.modified().map_err(err)?.duration_since(UNIX_EPOCH).map_err(err)?.as_nanos()))
}
fn ready(base: &Path, model: &Model) -> bool {
    let Ok((size, modified)) = stamp(&model_path(base, model)) else { return false; };
    let Ok(bytes) = fs::read(receipt_path(base, model)) else { return false; };
    let Ok(receipt) = serde_json::from_slice::<Receipt>(&bytes) else { return false; };
    receipt.sha256 == model.sha256 && size == model.size && receipt.size == size && receipt.modified == modified
}
pub fn selected_path(base: &Path, id: &str, architecture: &str) -> Result<PathBuf, String> {
    let model = find(id)?;
    if model.architecture != architecture { return Err("Архитектура не совпадает с выбранной базовой моделью.".into()); }
    let directory = configured_directory(base)?;
    if !ready(&directory, &model) { return Err("Загрузите и проверьте базовую модель в разделе «Обучение».".into()); }
    Ok(model_path(&directory, &model))
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelState { #[serde(flatten)] model: Model, ready: bool, path: String, partial_bytes: u64, can_verify: bool }
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer { id: String, status: String, downloaded: u64, total: u64, error: Option<String> }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot { models: Vec<ModelState>, transfer: Transfer, directory: String, default_directory: String }
#[derive(Clone, Default)]
pub struct Downloader { running: Arc<AtomicBool>, cancel: Arc<AtomicBool>, transfer: Arc<Mutex<Transfer>>, location_lock: Arc<Mutex<()>> }
impl Downloader {
    pub fn is_running(&self) -> bool { self.running.load(Ordering::SeqCst) }
    pub fn snapshot(&self, base: &Path) -> Result<Snapshot, String> {
        let directory = configured_directory(base)?;
        Ok(Snapshot { models: catalog().into_iter().map(|model| {
            let path = model_path(&directory, &model).to_string_lossy().into();
            let partial_bytes = fs::metadata(partial_path(&directory, &model)).map(|m| m.len().min(model.size)).unwrap_or(0);
            let can_verify = fs::metadata(model_path(&directory, &model)).is_ok_and(|meta| meta.is_file() && meta.len() == model.size);
            ModelState { ready: ready(&directory, &model), path, partial_bytes, can_verify, model }
        }).collect(), transfer: self.transfer.lock().map_err(err)?.clone(), directory: directory.to_string_lossy().into(), default_directory: base.join("models").to_string_lossy().into() })
    }
    pub fn start(&self, base: PathBuf, id: &str) -> Result<Snapshot, String> {
        let _location = self.location_lock.lock().map_err(err)?;
        let model = find(id)?;
        if self.is_running() { return Err("Дождитесь завершения текущей загрузки.".into()); }
        let directory = configured_directory(&base)?;
        // Adopt partial downloads made by older Flow versions only in its original private data directory.
        adopt_legacy_partial(&base, &directory, &model)?;
        if self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() { return Err("Дождитесь завершения текущей загрузки.".into()); }
        self.cancel.store(false, Ordering::SeqCst);
        if let Err(error) = self.transfer.lock().map(|mut state| *state = Transfer { id: model.id.clone(), status: "downloading".into(), total: model.size, ..Transfer::default() }) {
            self.running.store(false, Ordering::SeqCst); return Err(err(error));
        }
        let worker = self.clone(); let root = directory;
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.download(&root, &model)));
            if let Ok(mut state) = worker.transfer.lock() {
                match result {
                    Ok(Ok(())) => { state.status = "completed".into(); state.downloaded = model.size; },
                    Ok(Err(error)) => { state.status = if worker.cancel.load(Ordering::SeqCst) { "paused" } else { "failed" }.into(); state.error = Some(error); },
                    Err(_) => { state.status = "failed".into(); state.error = Some("Загрузка прервана. Повторите попытку.".into()); },
                }
            }
            worker.running.store(false, Ordering::SeqCst);
        });
        self.snapshot(&base)
    }
    pub fn set_directory(&self, base: &Path, directory: Option<String>) -> Result<Snapshot, String> {
        let _location = self.location_lock.lock().map_err(err)?;
        if self.is_running() { return Err("Дождитесь завершения или приостановки загрузки перед сменой папки моделей.".into()); }
        let directory = match directory {
            Some(value) => { let path = PathBuf::from(value.trim()); if !path.is_absolute() || !path.is_dir() { return Err("Выберите существующую папку для базовых моделей.".into()); } path },
            None => { let path = base.join("models"); fs::create_dir_all(&path).map_err(err)?; path },
        };
        let probe = directory.join(format!(".flow-model-write-check-{}-{}", std::process::id(), crate::now_ms()));
        let file = OpenOptions::new().write(true).create_new(true).open(&probe).map_err(|e| format!("В выбранную папку нельзя записать модели: {e}"))?;
        drop(file); fs::remove_file(probe).map_err(err)?;
        fs::create_dir_all(base).map_err(err)?;
        let temporary = base.join(format!("model-location.{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_vec_pretty(&Location { directory }).map_err(err)?).map_err(err)?;
        fs::rename(temporary, base.join("model-location.json")).map_err(err)?;
        *self.transfer.lock().map_err(err)? = Transfer::default();
        self.snapshot(base)
    }
    pub fn stop(&self) { self.cancel.store(true, Ordering::SeqCst); }
    fn check_cancel(&self) -> Result<(), String> { if self.cancel.load(Ordering::SeqCst) { Err("Загрузка приостановлена. Скачанная часть сохранена.".into()) } else { Ok(()) } }
    fn progress(&self, status: &str, downloaded: u64) {
        if let Ok(mut state) = self.transfer.lock() { state.status = status.into(); state.downloaded = downloaded; }
    }
    fn verify(&self, path: &Path, model: &Model) -> Result<bool, String> {
        self.progress("verifying", model.size);
        let mut file = File::open(path).map_err(err)?; let mut hash = Sha256::new(); let mut buffer = [0_u8; 256 * 1024];
        loop { self.check_cancel()?; let count = file.read(&mut buffer).map_err(err)?; if count == 0 { break; } hash.update(&buffer[..count]); }
        Ok(format!("{:x}", hash.finalize()) == model.sha256)
    }
    fn write_receipt(&self, base: &Path, model: &Model) -> Result<(), String> {
        let (size, modified) = stamp(&model_path(base, model))?;
        fs::write(receipt_path(base, model), serde_json::to_vec(&Receipt { sha256: model.sha256.clone(), size, modified }).map_err(err)?).map_err(err)
    }
    fn download(&self, base: &Path, model: &Model) -> Result<(), String> {
        self.check_cancel()?;
        fs::create_dir_all(base).map_err(err)?;
        let destination = model_path(base, model); let partial = partial_path(base, model);
        if ready(base, model) { return Ok(()); }
        if destination.is_file() {
            if fs::metadata(&destination).map_err(err)?.len() == model.size && self.verify(&destination, model)? { return self.write_receipt(base, model); }
            return Err("В выбранной папке уже есть другой или повреждённый файл с таким названием. Он сохранён без изменений. Выберите другую папку или переименуйте файл.".into());
        }
        if destination.exists() { return Err("На месте файла модели находится папка. Выберите другую папку загрузки.".into()); }
        if partial.exists() && !owns_partial(base, model) { return Err("Частичный файл в этой папке создан другой программой или не имеет метаданных Flow. Он сохранён без изменений; выберите другую папку.".into()); }
        mark_partial(base, model)?;
        let mut offset = fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
        if offset > model.size { fs::remove_file(&partial).map_err(err)?; offset = 0; }
        let client = reqwest::blocking::Client::builder().user_agent("Flow-Creator-Studio/0.4")
            .connect_timeout(Duration::from_secs(20)).timeout(Duration::from_secs(180)).https_only(!cfg!(test)).build().map_err(err)?;
        let mut file = OpenOptions::new().create(true).append(true).open(&partial).map_err(err)?;
        let mut buffer = [0_u8; 256 * 1024];
        while offset < model.size {
            self.check_cancel()?; self.progress("downloading", offset);
            let end = (offset + 64 * 1024 * 1024 - 1).min(model.size - 1);
            let mut response = client.get(&model.url).header(reqwest::header::RANGE, format!("bytes={offset}-{end}"))
                .send().map_err(|e| format!("Не удалось скачать модель: {e}. Повторите для продолжения."))?;
            if response.status() == reqwest::StatusCode::UNAUTHORIZED || response.status() == reqwest::StatusCode::FORBIDDEN {
                return Err("Источник ограничил доступ к файлу. Попробуйте позже или подключите свой checkpoint.".into());
            }
            if response.status() != reqwest::StatusCode::PARTIAL_CONTENT || response.headers().get(reqwest::header::CONTENT_RANGE).and_then(|h| h.to_str().ok()) != Some(format!("bytes {offset}-{end}/{}", model.size).as_str()) {
                return Err(format!("Источник вернул неожиданный ответ ({}). Скачанная часть сохранена; повторите позже.", response.status()));
            }
            let expected = end + 1; let mut received = offset;
            loop {
                self.check_cancel()?;
                let count = response.read(&mut buffer).map_err(|e| format!("Соединение прервано: {e}. Повторите для продолжения."))?;
                if count == 0 { break; }
                if received + count as u64 > expected { return Err("Источник вернул неверный размер данных.".into()); }
                file.write_all(&buffer[..count]).map_err(|e| format!("Не удалось записать модель. Проверьте свободное место: {e}"))?;
                received += count as u64; self.progress("downloading", received);
            }
            if received != expected { return Err("Загрузка оборвалась. Скачанная часть сохранена; повторите для продолжения.".into()); }
            offset = received;
        }
        file.sync_all().map_err(err)?; drop(file); self.check_cancel()?;
        if !self.verify(&partial, model)? {
            fs::remove_file(&partial).map_err(err)?;
            let _ = fs::remove_file(partial_owner_path(base, model));
            return Err("SHA-256 не совпал. Повреждённая загрузка удалена; скачайте модель повторно.".into());
        }
        self.check_cancel()?;
        fs::rename(partial, destination).map_err(err)?;
        self.write_receipt(base, model)?;
        let _ = fs::remove_file(partial_owner_path(base, model));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, io::BufRead};
    fn mock(data: Vec<u8>, reject_range: bool) -> (Model, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap(); let port = listener.local_addr().unwrap().port();
        let mut model = catalog().remove(0); model.url = format!("http://127.0.0.1:{port}/model"); model.size = data.len() as u64; model.sha256 = format!("{:x}", Sha256::digest(&data));
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(socket.try_clone().unwrap()); let mut offset = 0; let mut end = data.len() - 1;
            loop { let mut line = String::new(); reader.read_line(&mut line).unwrap(); if line == "\r\n" || line.is_empty() { break; }
                if let Some(value) = line.to_lowercase().strip_prefix("range: bytes=") { let pair: Vec<_> = value.trim().split('-').map(|s| s.parse::<usize>().unwrap()).collect(); offset = pair[0]; end = pair[1]; }
            }
            if reject_range { write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap(); }
            else { write!(socket, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {offset}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len(), end + 1 - offset).unwrap(); socket.write_all(&data[offset..=end]).unwrap(); }
        }); (model, server)
    }
    fn temp() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!("flow-model-test-{}-{}-{}", crate::now_ms(), std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(p.join("models")).unwrap(); p
    }
    #[test]
    fn resumes_partial_checks_hash_and_rejects_modified_files() {
        let data = b"complete model weights".to_vec(); let (model, server) = mock(data.clone(), false); let base = temp();
        fs::write(partial_path(&base, &model), &data[..7]).unwrap();
        mark_partial(&base, &model).unwrap();
        Downloader::default().download(&base, &model).unwrap(); server.join().unwrap();
        assert_eq!(fs::read(model_path(&base, &model)).unwrap(), data); assert!(ready(&base, &model));
        fs::write(model_path(&base, &model), b"changed").unwrap(); assert!(!ready(&base, &model));
    }
    #[test]
    fn ignores_no_range_response_without_appending_it() {
        let (model, server) = mock(b"original model".to_vec(), true); let base = temp();
        fs::write(partial_path(&base, &model), b"ori").unwrap();
        mark_partial(&base, &model).unwrap();
        assert!(Downloader::default().download(&base, &model).is_err()); server.join().unwrap();
        assert_eq!(fs::read(partial_path(&base, &model)).unwrap(), b"ori"); assert!(!ready(&base, &model));
    }
    #[test]
    fn corrupted_download_is_never_ready() {
        let (mut model, server) = mock(b"model bytes".to_vec(), false); model.sha256 = "00".repeat(32); let base = temp();
        assert!(Downloader::default().download(&base, &model).is_err()); server.join().unwrap();
        assert!(!partial_path(&base, &model).exists()); assert!(!ready(&base, &model));
        assert!(find("../invalid").is_err());
    }
    #[test]
    fn model_directory_survives_restart_and_reset_preserves_files() {
        let base = temp(); let custom = base.join("Модели на другом диске"); fs::create_dir_all(&custom).unwrap();
        let downloader = Downloader::default(); let chosen = downloader.set_directory(&base, Some(custom.to_string_lossy().into())).unwrap();
        assert_eq!(PathBuf::from(&chosen.directory), custom);
        assert!(Path::new(&chosen.models[0].path).starts_with(&custom));
        assert_eq!(Downloader::default().snapshot(&base).unwrap().directory, chosen.directory);
        fs::write(custom.join("my-model.safetensors"), b"keep user data").unwrap();
        let reset = downloader.set_directory(&base, None).unwrap();
        assert_eq!(PathBuf::from(reset.directory), base.join("models"));
        assert_eq!(fs::read(custom.join("my-model.safetensors")).unwrap(), b"keep user data");
        downloader.running.store(true, Ordering::SeqCst);
        assert!(downloader.set_directory(&base, Some(custom.to_string_lossy().into())).is_err());
        downloader.running.store(false, Ordering::SeqCst);
        assert!(downloader.set_directory(&base, Some("relative".into())).is_err());
    }
    #[test]
    fn existing_foreign_full_and_partial_files_are_not_overwritten() {
        let base = temp(); let mut model = catalog().remove(0); model.size = 10; model.sha256 = "00".repeat(32);
        let original = b"other data"; fs::write(model_path(&base, &model), original).unwrap();
        let worker = Downloader::default(); assert!(worker.download(&base, &model).is_err());
        assert_eq!(fs::read(model_path(&base, &model)).unwrap(), original);
        fs::remove_file(model_path(&base, &model)).unwrap(); fs::write(partial_path(&base, &model), b"other partial").unwrap();
        assert!(worker.download(&base, &model).is_err());
        assert_eq!(fs::read(partial_path(&base, &model)).unwrap(), b"other partial");
    }
    #[test]
    fn existing_correct_file_is_verified_without_network() {
        let base = temp(); let data = b"already downloaded weights";
        let mut model = catalog().remove(0); model.size = data.len() as u64; model.sha256 = format!("{:x}", Sha256::digest(data));
        model.url = "http://127.0.0.1:9/not-a-download".into();
        fs::write(model_path(&base, &model), data).unwrap();
        Downloader::default().download(&base, &model).unwrap(); assert!(ready(&base, &model));
    }
    #[test]
    fn legacy_partial_downloads_are_adopted_only_in_the_original_app_directory() {
        let base = temp(); let model = catalog().remove(0); let original = base.join("models");
        fs::write(partial_path(&original, &model), b"old partial").unwrap();
        adopt_legacy_partial(&base, &original, &model).unwrap(); assert!(owns_partial(&original, &model));
        let custom = base.join("custom"); fs::create_dir_all(&custom).unwrap(); fs::write(partial_path(&custom, &model), b"foreign partial").unwrap();
        adopt_legacy_partial(&base, &custom, &model).unwrap(); assert!(!owns_partial(&custom, &model));
        assert_eq!(fs::read(partial_path(&custom, &model)).unwrap(), b"foreign partial");
    }
    #[test]
    #[ignore = "Downloads both checkpoints; run only in CI"]
    fn base_models_download_smoke() {
        let base = PathBuf::from(std::env::var_os("RUNNER_TEMP").expect("CI only")).join("flow-base-model-smoke");
        let directory = PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap()).join("Flow базовые модели на другом диске");
        fs::create_dir_all(&directory).unwrap();
        let worker = Downloader::default();
        worker.set_directory(&base, Some(directory.to_string_lossy().into())).unwrap();
        for model in catalog() {
            println!("Downloading {} ({} bytes)", model.name, model.size);
            worker.download(&directory, &model).unwrap(); assert!(ready(&directory, &model));
            assert!(selected_path(&base, &model.id, &model.architecture).unwrap().starts_with(&directory));
            assert!(selected_path(&base, &model.id, "incorrect").is_err());
            assert!(Downloader::default().snapshot(&base).unwrap().models.iter().find(|m| m.model.id == model.id).unwrap().ready);
            // Existing files without a receipt are verified without HTTP, rather than downloaded again.
            fs::remove_file(receipt_path(&directory, &model)).unwrap();
            let mut local = model.clone(); local.url = "http://127.0.0.1:9/not-a-download".into();
            worker.download(&directory, &local).unwrap(); assert!(ready(&directory, &model));
            fs::remove_file(model_path(&directory, &model)).unwrap(); fs::remove_file(receipt_path(&directory, &model)).unwrap();
        }
    }
}
