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
fn model_path(base: &Path, model: &Model) -> PathBuf { base.join("models").join(&model.file_name) }
fn partial_path(base: &Path, model: &Model) -> PathBuf { model_path(base, model).with_extension("safetensors.partial") }
fn receipt_path(base: &Path, model: &Model) -> PathBuf { model_path(base, model).with_extension("verified.json") }
#[derive(Deserialize, Serialize)]
struct Receipt { sha256: String, size: u64, modified: u128 }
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
    if !ready(base, &model) { return Err("Загрузите и проверьте базовую модель в разделе «Обучение».".into()); }
    Ok(model_path(base, &model))
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelState { #[serde(flatten)] model: Model, ready: bool, path: String, partial_bytes: u64 }
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer { id: String, status: String, downloaded: u64, total: u64, error: Option<String> }
#[derive(Serialize)]
pub struct Snapshot { models: Vec<ModelState>, transfer: Transfer }
#[derive(Clone, Default)]
pub struct Downloader { running: Arc<AtomicBool>, cancel: Arc<AtomicBool>, transfer: Arc<Mutex<Transfer>> }
impl Downloader {
    pub fn is_running(&self) -> bool { self.running.load(Ordering::SeqCst) }
    pub fn snapshot(&self, base: &Path) -> Result<Snapshot, String> {
        Ok(Snapshot { models: catalog().into_iter().map(|model| {
            let path = model_path(base, &model).to_string_lossy().into();
            let partial_bytes = fs::metadata(partial_path(base, &model)).map(|m| m.len().min(model.size)).unwrap_or(0);
            ModelState { ready: ready(base, &model), path, partial_bytes, model }
        }).collect(), transfer: self.transfer.lock().map_err(err)?.clone() })
    }
    pub fn start(&self, base: PathBuf, id: &str) -> Result<Snapshot, String> {
        let model = find(id)?;
        if self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() { return Err("Дождитесь завершения текущей загрузки.".into()); }
        self.cancel.store(false, Ordering::SeqCst);
        if let Err(error) = self.transfer.lock().map(|mut state| *state = Transfer { id: model.id.clone(), status: "downloading".into(), total: model.size, ..Transfer::default() }) {
            self.running.store(false, Ordering::SeqCst); return Err(err(error));
        }
        let worker = self.clone(); let root = base.clone();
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
        fs::create_dir_all(base.join("models")).map_err(err)?;
        let destination = model_path(base, model); let partial = partial_path(base, model);
        if ready(base, model) { return Ok(()); }
        if destination.is_file() {
            if fs::metadata(&destination).map_err(err)?.len() == model.size && self.verify(&destination, model)? { return self.write_receipt(base, model); }
            // Only a fixed catalog filename inside Flow's model directory can be replaced.
            fs::remove_file(&destination).map_err(err)?;
        }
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
            return Err("SHA-256 не совпал. Повреждённая загрузка удалена; скачайте модель повторно.".into());
        }
        self.check_cancel()?;
        fs::rename(partial, destination).map_err(err)?;
        self.write_receipt(base, model)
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
        Downloader::default().download(&base, &model).unwrap(); server.join().unwrap();
        assert_eq!(fs::read(model_path(&base, &model)).unwrap(), data); assert!(ready(&base, &model));
        fs::write(model_path(&base, &model), b"changed").unwrap(); assert!(!ready(&base, &model));
    }
    #[test]
    fn ignores_no_range_response_without_appending_it() {
        let (model, server) = mock(b"original model".to_vec(), true); let base = temp();
        fs::write(partial_path(&base, &model), b"ori").unwrap();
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
    #[ignore = "Downloads both checkpoints; run only in CI"]
    fn base_models_download_smoke() {
        let base = PathBuf::from(std::env::var_os("RUNNER_TEMP").expect("CI only")).join("flow-base-model-smoke");
        let worker = Downloader::default();
        for model in catalog() {
            println!("Downloading {} ({} bytes)", model.name, model.size);
            worker.download(&base, &model).unwrap(); assert!(ready(&base, &model));
            assert!(selected_path(&base, &model.id, &model.architecture).is_ok());
            assert!(selected_path(&base, &model.id, "incorrect").is_err());
            worker.download(&base, &model).unwrap();
            fs::remove_file(model_path(&base, &model)).unwrap(); fs::remove_file(receipt_path(&base, &model)).unwrap();
        }
    }
}
