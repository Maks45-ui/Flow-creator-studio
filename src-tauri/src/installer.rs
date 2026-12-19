use crate::{err, install_process::InstallProcess, now_ms, quiet_command};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub kohya_version: String,
    pub python_version: String,
    pub kohya_commit: String,
    pub scripts_commit: String,
    pub uv_version: String,
    pub archives: Archives,
}
#[derive(Clone, Deserialize)]
pub struct Archives { pub kohya: Archive, pub scripts: Archive, pub uv: Archive }
#[derive(Clone, Deserialize)]
pub struct Archive { pub url: String, pub sha256: String }
pub fn manifest() -> Manifest { serde_json::from_str(include_str!("engine-manifest.json")).expect("Invalid built-in engine manifest") }

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub torch: String,
    pub cuda_available: bool,
    pub device: Option<String>,
    pub problem: Option<String>,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub status: String,
    pub stage: String,
    pub step: u8,
    pub steps: u8,
    pub downloaded_bytes: u64,
    pub download_total: Option<u64>,
    pub logs: Vec<String>,
    pub error: Option<String>,
    pub root: String,
    pub install_directory: String,
    pub default_install_directory: String,
    pub python: String,
    pub scripts_dir: String,
    pub output_dir: String,
    pub version: String,
    pub health: Option<Health>,
    pub supported: bool,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            status: "not_installed".into(), stage: "Среда ещё не установлена".into(), step: 0, steps: 7,
            downloaded_bytes: 0, download_total: None, logs: vec![], error: None,
            root: String::new(), install_directory: String::new(), default_install_directory: String::new(), python: String::new(), scripts_dir: String::new(), output_dir: String::new(),
            version: manifest().kohya_version, health: None,
            supported: cfg!(all(target_os = "windows", target_arch = "x86_64")),
        }
    }
}
#[derive(Clone, Default)]
pub struct Installer {
    pub running: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    snapshot: Arc<Mutex<Snapshot>>,
    process: Arc<Mutex<Option<InstallProcess>>>,
    location_lock: Arc<Mutex<()>>,
}
#[derive(Serialize, Deserialize)]
struct Receipt { id: String, health: Health }
#[derive(Serialize, Deserialize)]
struct Location { directory: PathBuf }
fn configured_paths(base: &Path) -> Result<Snapshot, String> {
    let file = base.join("engine-location.json");
    let directory = match fs::read(&file) {
        Ok(bytes) => {
            let location: Location = serde_json::from_slice(&bytes).map_err(|_| "Не удалось прочитать папку Kohya. Выберите папку заново или нажмите «По умолчанию».".to_string())?;
            if !location.directory.is_absolute() { return Err("Папка установки Kohya должна быть абсолютным путём.".into()); }
            location.directory
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => base.join("engines"),
        Err(error) => return Err(format!("Не удалось прочитать настройки папки Kohya: {error}")),
    };
    Ok(paths_in(base, &directory))
}
fn check_owned_root(root: &Path, default_root: &Path) -> Result<(), String> {
    if !root.exists() { return Ok(()); }
    if !root.is_dir() { return Err("На месте папки среды уже существует файл. Выберите другую папку.".into()); }
    if root == default_root || fs::read_dir(root).map_err(err)?.next().is_none() { return Ok(()); }
    let id = manifest().id;
    if fs::read_to_string(root.join("flow-engine-id.txt")).ok().as_deref() == Some(id.as_str()) { return Ok(()); }
    if fs::read(root.join("installed.json")).ok().and_then(|bytes| serde_json::from_slice::<Receipt>(&bytes).ok()).is_some_and(|receipt| receipt.id == id) { return Ok(()); }
    Err("В этой папке уже есть неизвестные файлы среды. Выберите другую папку, чтобы не перезаписать их.".into())
}
impl Installer {
    pub fn is_running(&self) -> bool { self.running.load(Ordering::SeqCst) }
    pub fn snapshot(&self) -> Result<Snapshot, String> { Ok(self.snapshot.lock().map_err(err)?.clone()) }
    pub fn restore(&self, base: &Path) -> Result<Snapshot, String> {
        if self.is_running() { return self.snapshot(); }
        let mut state = self.snapshot.lock().map_err(err)?;
        // Recheck after locking: a worker may have been reserved by another IPC call.
        if self.is_running() { return Ok(state.clone()); }
        let mut next = configured_paths(base)?;
        let receipt_path = Path::new(&next.root).join("installed.json");
        if let Ok(bytes) = fs::read(receipt_path) {
            if let Ok(receipt) = serde_json::from_slice::<Receipt>(&bytes) {
                if receipt.id == manifest().id && Path::new(&next.python).is_file()
                    && Path::new(&next.scripts_dir).join("train_network.py").is_file()
                    && Path::new(&next.scripts_dir).join("sdxl_train_network.py").is_file() {
                    next.status = "installed".into(); next.stage = "Среда установлена".into(); next.health = Some(receipt.health); next.step = 7;
                }
            }
        }
        if state.root != next.root || state.status == "not_installed" || (state.status == "installed" && next.status != "installed") {
            *state = next;
        }
        Ok(state.clone())
    }
    pub fn start(&self, base: PathBuf) -> Result<Snapshot, String> {
        let _location = self.location_lock.lock().map_err(err)?;
        if !cfg!(all(target_os = "windows", target_arch = "x86_64")) { return Err("Автоустановка поддерживает Windows x64 с NVIDIA. Для другой платформы подключите свою среду.".into()); }
        let mut snapshot = configured_paths(&base)?;
        if self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() { return Err("Установка уже выполняется.".into()); }
        self.cancel.store(false, Ordering::SeqCst);
        snapshot.status = "installing".into(); snapshot.stage = "Подготовка установки".into();
        if let Err(error) = self.snapshot.lock().map(|mut s| *s = snapshot.clone()) { self.running.store(false, Ordering::SeqCst); return Err(err(error)); }
        let worker = self.clone();
        thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.install(&base)));
            if let Ok(mut state) = worker.snapshot.lock() {
                match result {
                    Ok(Ok(health)) => { state.status = "installed".into(); state.stage = "Среда установлена".into(); state.step = 7; state.health = Some(health); },
                    Ok(Err(error)) => { state.status = if worker.cancel.load(Ordering::SeqCst) { "cancelled" } else { "failed" }.into(); state.stage = if state.status == "cancelled" { "Установка отменена" } else { "Не удалось установить среду" }.into(); state.error = Some(error); },
                    Err(_) => { state.status = "failed".into(); state.stage = "Установка прервана".into(); state.error = Some("Внутренняя ошибка установщика. Повторите установку.".into()); },
                }
                state.downloaded_bytes = 0; state.download_total = None;
            }
            worker.running.store(false, Ordering::SeqCst);
        });
        Ok(snapshot)
    }
    pub fn set_directory(&self, base: &Path, directory: Option<String>) -> Result<Snapshot, String> {
        let _location = self.location_lock.lock().map_err(err)?;
        if self.is_running() { return Err("Дождитесь завершения установки перед сменой папки.".into()); }
        let directory = match directory {
            Some(value) => {
                let path = PathBuf::from(value.trim());
                if !path.is_absolute() || !path.is_dir() { return Err("Выберите существующую папку установки Kohya.".into()); }
                path
            },
            None => { let path = base.join("engines"); fs::create_dir_all(&path).map_err(err)?; path },
        };
        let next = paths_in(base, &directory);
        check_owned_root(Path::new(&next.root), Path::new(&paths(base).root))?;
        let probe = directory.join(format!(".flow-write-check-{}-{}", std::process::id(), now_ms()));
        let file = fs::OpenOptions::new().write(true).create_new(true).open(&probe)
            .map_err(|e| format!("В выбранную папку нельзя записать среду Kohya: {e}"))?;
        drop(file); fs::remove_file(probe).map_err(err)?;
        fs::create_dir_all(base).map_err(err)?;
        let temporary = base.join("engine-location.json.tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(&Location { directory }).map_err(err)?).map_err(err)?;
        fs::rename(temporary, base.join("engine-location.json")).map_err(err)?;
        *self.snapshot.lock().map_err(err)? = Snapshot::default();
        self.restore(base)
    }
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if self.is_running() { if let Ok(mut state) = self.snapshot.lock() { state.stage = "Отменяем установку…".into(); } }
        if let Ok(mut process) = self.process.lock() { if let Some(process) = process.as_mut() { process.terminate(); } }
    }
    fn cancelled(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::SeqCst) { Err("Установка отменена. Уже загруженные файлы останутся для повторной попытки.".into()) } else { Ok(()) }
    }
    fn stage(&self, step: u8, stage: &str) {
        if let Ok(mut state) = self.snapshot.lock() { state.step = step; state.stage = stage.into(); state.downloaded_bytes = 0; state.download_total = None; }
        self.log(stage);
    }
    fn log(&self, text: &str) {
        #[cfg(test)]
        println!("{text}");
        let clean: String = text.chars().filter(|c| !c.is_control() || *c == '\t').take(4000).collect();
        if clean.trim().is_empty() { return; }
        if let Ok(mut state) = self.snapshot.lock() { state.logs.push(clean); if state.logs.len() > 300 { state.logs.remove(0); } }
    }
    fn download(&self, source: &Archive, destination: &Path) -> Result<(), String> {
        self.cancelled()?;
        if destination.is_file() && checksum(destination)? == source.sha256 { self.log("Проверенный архив уже загружен."); return Ok(()); }
        let client = reqwest::blocking::Client::builder().user_agent("Flow-Creator-Studio/0.3")
            .connect_timeout(Duration::from_secs(20)).timeout(Duration::from_secs(300)).build().map_err(err)?;
        let mut response = client.get(&source.url).send().map_err(|e| format!("Не удалось загрузить архив: {e}"))?.error_for_status().map_err(err)?;
        let total = response.content_length();
        if total.is_some_and(|n| n > 128 * 1024 * 1024) { return Err("Архив превышает допустимый размер.".into()); }
        let partial = destination.with_extension("partial");
        let mut file = File::create(&partial).map_err(err)?;
        let mut digest = Sha256::new(); let mut received = 0_u64; let mut buffer = [0_u8; 65536];
        loop {
            self.cancelled()?;
            let count = response.read(&mut buffer).map_err(err)?; if count == 0 { break; }
            received += count as u64; if received > 128 * 1024 * 1024 { return Err("Архив превышает допустимый размер.".into()); }
            file.write_all(&buffer[..count]).map_err(err)?; digest.update(&buffer[..count]);
            if let Ok(mut state) = self.snapshot.lock() { state.downloaded_bytes = received; state.download_total = total; }
        }
        file.sync_all().map_err(err)?; drop(file);
        if format!("{:x}", digest.finalize()) != source.sha256 { return Err("Контрольная сумма архива не совпала. Повторите загрузку.".into()); }
        if destination.exists() { fs::remove_file(destination).map_err(err)?; }
        fs::rename(partial, destination).map_err(err)?;
        self.log("Архив загружен; SHA-256 проверен."); Ok(())
    }
    fn command(&self, mut command: Command, timeout: Duration) -> Result<String, String> {
        self.cancelled()?;
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("Не удалось запустить компонент установки: {e}"))?;
        let captured = Arc::new(Mutex::new(String::new()));
        let mut readers = Vec::new();
        if let Some(reader) = child.stdout.take() { readers.push(self.read_output(reader, captured.clone())); }
        if let Some(reader) = child.stderr.take() { readers.push(self.read_output(reader, Arc::new(Mutex::new(String::new())))); }
        *self.process.lock().map_err(err)? = Some(InstallProcess::new(child).map_err(err)?);
        let started = Instant::now();
        let result: Result<(), String> = loop {
            if self.cancel.load(Ordering::SeqCst) || started.elapsed() > timeout {
                if let Ok(mut slot) = self.process.lock() { if let Some(process) = slot.as_mut() { process.terminate(); } }
                break Err(if self.cancel.load(Ordering::SeqCst) { "Установка отменена.".into() } else { "Этап установки превысил время ожидания. Проверьте соединение и повторите.".into() });
            }
            let exit = {
                let mut slot = self.process.lock().map_err(err)?;
                slot.as_mut().ok_or("Процесс установки недоступен")?.child.try_wait().map_err(err)?
            };
            if let Some(exit) = exit { break if exit.success() { Ok(()) } else { Err(format!("Компонент установки завершился с кодом {exit}. Подробности — в журнале.")) }; }
            thread::sleep(Duration::from_millis(100));
        };
        // Closing the job also cleans up descendants before waiting for pipe EOF.
        self.process.lock().map_err(err)?.take();
        for reader in readers { let _ = reader.join(); }
        result?;
        let output = captured.lock().map_err(err)?.clone(); Ok(output)
    }
    fn read_output(&self, reader: impl Read + Send + 'static, output: Arc<Mutex<String>>) -> thread::JoinHandle<()> {
        let worker = self.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(reader); let mut line = Vec::new(); let mut buffer = [0_u8; 4096];
            while let Ok(count) = reader.read(&mut buffer) {
                if count == 0 { break; }
                for byte in &buffer[..count] {
                    if *byte == b'\n' || *byte == b'\r' || line.len() >= 8000 {
                        let text = String::from_utf8_lossy(&line); worker.log(&text);
                        if let Ok(mut output) = output.lock() { if output.len() < 1024 * 1024 { output.push_str(&text); output.push('\n'); } }
                        line.clear();
                    } else { line.push(*byte); }
                }
            }
            if !line.is_empty() { let text = String::from_utf8_lossy(&line); worker.log(&text); if let Ok(mut output) = output.lock() { if output.len() < 1024 * 1024 { output.push_str(&text); } } }
        })
    }
    fn uv(&self, executable: &Path, root: &Path) -> Command {
        let mut command = quiet_command(executable);
        command.current_dir(root.join("kohya"))
            .env_remove("VIRTUAL_ENV").env_remove("PYTHONHOME").env_remove("PYTHONPATH")
            .env("UV_PYTHON_INSTALL_DIR", root.join("python"))
            .env("UV_PYTHON_BIN_DIR", root.join("bin"))
            .env("UV_CACHE_DIR", root.join("cache"))
            .env("TMP", root.join("temp")).env("TEMP", root.join("temp")).env("TMPDIR", root.join("temp"))
            .env("UV_PROJECT_ENVIRONMENT", root.join("kohya/.venv"))
            .env("UV_PYTHON_PREFERENCE", "only-managed")
            .env("UV_LINK_MODE", "copy").env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8");
        command
    }
    pub fn install(&self, base: &Path) -> Result<Health, String> {
        let m = manifest(); let configured = configured_paths(base)?; let root = PathBuf::from(&configured.root);
        check_owned_root(&root, Path::new(&paths(base).root))?;
        fs::create_dir_all(&root).map_err(err)?;
        fs::write(root.join("flow-engine-id.txt"), &m.id).map_err(err)?;
        fs::create_dir_all(root.join("downloads")).map_err(err)?;
        fs::create_dir_all(root.join("temp")).map_err(err)?;
        fs::create_dir_all(&configured.output_dir).map_err(err)?;
        let receipt = root.join("installed.json"); if receipt.is_file() { fs::remove_file(&receipt).map_err(err)?; }
        self.stage(1, "Загружаем менеджер среды uv");
        let uv_zip = root.join("downloads/uv.zip"); self.download(&m.archives.uv, &uv_zip)?;
        let uv_dir = root.join("uv"); self.unpack(&uv_zip, &uv_dir, false)?;
        let uv = uv_dir.join("uv.exe"); if !uv.is_file() { return Err("В архиве uv не найден uv.exe.".into()); }
        self.stage(2, "Загружаем Kohya и скрипты обучения");
        let kohya_zip = root.join("downloads/kohya.zip"); self.download(&m.archives.kohya, &kohya_zip)?;
        let scripts_zip = root.join("downloads/scripts.zip"); self.download(&m.archives.scripts, &scripts_zip)?;
        self.unpack(&kohya_zip, &root.join("kohya"), true)?;
        // GitHub's source archive contains an empty submodule folder.
        let scripts = root.join("kohya/sd-scripts");
        if scripts.is_dir() && fs::read_dir(&scripts).map_err(err)?.next().is_none() { fs::remove_dir(&scripts).map_err(err)?; }
        self.unpack(&scripts_zip, &scripts, true)?;
        self.cancelled()?;
        self.log(&format!("Kohya {} ({}) · sd-scripts {} · uv {}", m.kohya_version, m.kohya_commit, m.scripts_commit, m.uv_version));
        self.stage(3, "Устанавливаем Python 3.11");
        let mut command = self.uv(&uv, &root); command.args(["python", "install", &m.python_version]);
        self.command(command, Duration::from_secs(900))?;
        self.stage(4, "Создаём отдельную среду обучения");
        let python = PathBuf::from(&configured.python);
        if !python.is_file() {
            let mut command = self.uv(&uv, &root);
            command.args(["venv", "--python", &m.python_version]).arg(root.join("kohya/.venv"));
            self.command(command, Duration::from_secs(300))?;
        }
        self.stage(5, "Устанавливаем PyTorch CUDA и зависимости Kohya");
        self.log("Этот этап загружает несколько ГБ. Процент не показывается: ход установки доступен в журнале uv.");
        let mut command = self.uv(&uv, &root);
        command.args(["sync", "--frozen", "--no-default-groups", "--group", "cuda", "--python", &m.python_version, "--link-mode", "copy", "--no-cache"]);
        self.command(command, Duration::from_secs(3600))?;
        self.stage(6, "Проверяем зависимости и скрипты SD 1.5 / SDXL");
        let mut command = quiet_command(&python); command.current_dir(&scripts).env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8")
            .args(["-c", "import torch, accelerate, diffusers, transformers, safetensors, library.train_util, library.sdxl_train_util; print('FLOW_IMPORTS_OK')"]);
        self.command(command, Duration::from_secs(300))?;
        // Exercise the actual entry points, rather than assuming imports alone suffice.
        for script in ["train_network.py", "sdxl_train_network.py"] {
            let mut command = quiet_command(&python); command.current_dir(&scripts).env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8").arg(script).arg("--help");
            self.command(command, Duration::from_secs(300))?;
        }
        self.stage(7, "Проверяем доступность видеокарты");
        let mut command = quiet_command(&python); command.current_dir(&scripts).env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8").args(["-c", HEALTH_CHECK]);
        let output = self.command(command, Duration::from_secs(180))?;
        let health = parse_health(&output)?;
        self.cancelled()?;
        fs::write(receipt, serde_json::to_vec_pretty(&Receipt { id: m.id, health: health.clone() }).map_err(err)?).map_err(err)?;
        self.log(if health.cuda_available { "Среда и CUDA готовы. Пути подключены автоматически." } else { "Среда установлена. Для обучения нужна совместимая NVIDIA и работающий драйвер CUDA." });
        Ok(health)
    }
    fn unpack(&self, archive: &Path, destination: &Path, strip_root: bool) -> Result<(), String> {
        if destination.is_dir() { return Ok(()); }
        self.cancelled()?;
        let parent = destination.parent().ok_or("Некорректная папка установки")?;
        let staging = parent.join(format!(".extract-{}", now_ms()));
        fs::create_dir(&staging).map_err(err)?;
        // A failed extraction never becomes the installed source tree. Its temporary
        // folder is kept for diagnostics, rather than recursively deleting user data.
        extract_zip(archive, &staging, strip_root, || self.cancelled())?;
        self.cancelled()?;
        fs::rename(staging, destination).map_err(err)
    }
}

pub fn paths(base: &Path) -> Snapshot {
    paths_in(base, &base.join("engines"))
}
fn paths_in(base: &Path, directory: &Path) -> Snapshot {
    let root = directory.join(manifest().id);
    Snapshot {
        install_directory: directory.to_string_lossy().into(), default_install_directory: base.join("engines").to_string_lossy().into(),
        root: root.to_string_lossy().into(), python: root.join("kohya/.venv/Scripts/python.exe").to_string_lossy().into(),
        scripts_dir: root.join("kohya/sd-scripts").to_string_lossy().into(), output_dir: base.join("outputs").to_string_lossy().into(),
        ..Snapshot::default()
    }
}
fn checksum(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(err)?; let mut digest = Sha256::new(); let mut buffer = [0_u8; 65536];
    loop { let count = file.read(&mut buffer).map_err(err)?; if count == 0 { break; } digest.update(&buffer[..count]); }
    Ok(format!("{:x}", digest.finalize()))
}
fn entry_path(name: &str, strip_root: bool) -> Result<PathBuf, String> {
    if name.contains('\\') || name.contains(':') || name.starts_with('/') { return Err("Небезопасный путь в ZIP.".into()); }
    let components: Vec<_> = Path::new(name).components().collect();
    if components.iter().any(|component| !matches!(component, Component::Normal(_))) { return Err("Небезопасный путь в ZIP.".into()); }
    Ok(components.into_iter().skip(usize::from(strip_root)).map(|c| c.as_os_str()).collect())
}
fn extract_zip(archive: &Path, target: &Path, strip_root: bool, cancelled: impl Fn() -> Result<(), String>) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(File::open(archive).map_err(err)?).map_err(err)?;
    if zip.len() > 30000 { return Err("В архиве слишком много файлов.".into()); }
    let mut expanded = 0_u64;
    for index in 0..zip.len() {
        cancelled()?; let mut entry = zip.by_index(index).map_err(err)?;
        if entry.unix_mode().is_some_and(|mode| mode & 0o170000 == 0o120000) { return Err("Символические ссылки в архиве не поддерживаются.".into()); }
        let relative = entry_path(entry.name(), strip_root)?; if relative.as_os_str().is_empty() { continue; }
        expanded = expanded.checked_add(entry.size()).ok_or("Архив слишком большой")?;
        if expanded > 512 * 1024 * 1024 || entry.size() > 128 * 1024 * 1024 { return Err("Распакованный архив слишком большой.".into()); }
        let destination = target.join(relative);
        if entry.is_dir() { fs::create_dir_all(destination).map_err(err)?; }
        else {
            fs::create_dir_all(destination.parent().ok_or("Некорректный путь в ZIP")?).map_err(err)?;
            let mut file = File::create(destination).map_err(err)?; std::io::copy(&mut entry, &mut file).map_err(err)?;
        }
    }
    Ok(())
}

const HEALTH_CHECK: &str = r#"import json, torch
r = {'torch': torch.__version__, 'cudaAvailable': False, 'device': None, 'problem': None}
try:
    if torch.cuda.is_available():
        r['device'] = torch.cuda.get_device_name(0)
        if torch.cuda.get_device_capability(0) < (7, 5):
            r['problem'] = 'This CUDA build requires an NVIDIA Turing GPU or newer.'
        else:
            torch.ones(1, device='cuda').add_(1).cpu()
            r['cudaAvailable'] = True
    else:
        r['problem'] = 'CUDA is unavailable. A compatible NVIDIA GPU and current driver are required.'
except Exception as e:
    r['problem'] = str(e)
print('FLOW_HEALTH=' + json.dumps(r))"#;
fn parse_health(output: &str) -> Result<Health, String> {
    output.lines().find_map(|line| line.strip_prefix("FLOW_HEALTH=")).ok_or_else(|| "Среда не вернула результат проверки".to_string())
        .and_then(|json| serde_json::from_str(json).map_err(err))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temporary_base() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("flow-engine-location-{}-{}-{}", std::process::id(), now_ms(), NEXT.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&path).unwrap(); path
    }
    fn installed_stub(snapshot: &Snapshot) {
        let root = Path::new(&snapshot.root); fs::create_dir_all(Path::new(&snapshot.python).parent().unwrap()).unwrap();
        fs::create_dir_all(&snapshot.scripts_dir).unwrap(); fs::write(&snapshot.python, b"test interpreter").unwrap();
        for name in ["train_network.py", "sdxl_train_network.py"] { fs::write(Path::new(&snapshot.scripts_dir).join(name), b"test script").unwrap(); }
        fs::write(root.join("installed.json"), serde_json::to_vec(&Receipt { id: manifest().id, health: Health::default() }).unwrap()).unwrap();
    }
    #[test]
    fn chosen_directory_survives_restart_and_reconnects_existing_install() {
        let temp = temporary_base(); let base = temp.join("app data"); let chosen = temp.join("Моя среда Kohya"); fs::create_dir_all(&chosen).unwrap();
        let installer = Installer::default(); let initial = installer.set_directory(&base, Some(chosen.to_string_lossy().into())).unwrap();
        assert_eq!(PathBuf::from(&initial.root), chosen.join(manifest().id));
        assert_eq!(initial.output_dir, paths(&base).output_dir);
        assert_eq!(Installer::default().restore(&base).unwrap().root, initial.root);
        installed_stub(&initial);
        let restored = Installer::default().restore(&base).unwrap(); assert_eq!(restored.status, "installed");
        assert!(Path::new(&restored.python).starts_with(&chosen));
        let default = installer.set_directory(&base, None).unwrap(); assert_eq!(default.root, paths(&base).root); assert_eq!(default.status, "not_installed");
        assert!(Path::new(&initial.python).is_file());
        assert_eq!(installer.set_directory(&base, Some(chosen.to_string_lossy().into())).unwrap().status, "installed");
    }
    #[test]
    fn directory_change_rejects_active_install_invalid_paths_and_foreign_files() {
        let temp = temporary_base(); let base = temp.join("app"); let chosen = temp.join("selected"); fs::create_dir_all(&chosen).unwrap();
        let installer = Installer::default(); installer.running.store(true, Ordering::SeqCst);
        assert!(installer.set_directory(&base, Some(chosen.to_string_lossy().into())).is_err());
        installer.running.store(false, Ordering::SeqCst);
        let saved = installer.set_directory(&base, Some(chosen.to_string_lossy().into())).unwrap();
        assert!(installer.set_directory(&base, Some("relative-path".into())).is_err());
        let foreign = temp.join("foreign"); let root = foreign.join(manifest().id); fs::create_dir_all(&root).unwrap(); fs::write(root.join("user.txt"), b"keep me").unwrap();
        assert!(installer.set_directory(&base, Some(foreign.to_string_lossy().into())).is_err());
        assert_eq!(fs::read(root.join("user.txt")).unwrap(), b"keep me"); assert_eq!(installer.restore(&base).unwrap().root, saved.root);
    }
    #[test]
    fn legacy_default_install_is_detected_without_location_preferences() {
        let base = temporary_base(); let expected = paths(&base); installed_stub(&expected);
        assert_eq!(Installer::default().restore(&base).unwrap().status, "installed");
        assert!(!base.join("engine-location.json").exists());
    }
    #[test]
    fn archive_entries_cannot_escape_install_directory() {
        for name in ["../escape", "root/../../escape", "/absolute/file", "C:/escape", "root\\..\\escape"] { assert!(entry_path(name, true).is_err(), "{name}"); }
        assert_eq!(entry_path("repo/src/train.py", true).unwrap(), PathBuf::from("src/train.py"));
    }
    #[test]
    fn cuda_missing_is_installed_but_not_ready_for_training() {
        let health = parse_health("warning\nFLOW_HEALTH={\"torch\":\"2.11\",\"cudaAvailable\":false,\"device\":null,\"problem\":\"No GPU\"}\n").unwrap();
        assert!(!health.cuda_available); assert_eq!(health.problem.as_deref(), Some("No GPU"));
        assert!(parse_health("torch loaded").is_err());
    }
    #[test]
    fn incomplete_install_is_not_reported_as_installed() {
        let base = std::env::temp_dir().join(format!("flow-engine-test-{}", now_ms()));
        let installer = Installer::default();
        let snapshot = installer.restore(&base).unwrap();
        assert_eq!(snapshot.status, "not_installed"); assert!(snapshot.health.is_none());
    }
    #[test]
    #[ignore = "Downloads and installs the pinned Kohya environment; run only in CI"]
    fn managed_install_smoke() {
        assert!(cfg!(all(target_os = "windows", target_arch = "x86_64")));
        let base = PathBuf::from(std::env::var_os("RUNNER_TEMP").expect("Only run this test on the CI runner")).join("flow-managed-engine-smoke");
        let installer = Installer::default();
        let custom = PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap()).join("Flow Kohya своя папка");
        fs::create_dir_all(&custom).unwrap();
        installer.set_directory(&base, Some(custom.to_string_lossy().into())).unwrap();
        let result = installer.install(&base);
        if let Err(error) = &result { panic!("{error}\n{}", installer.snapshot().unwrap().logs.join("\n")); }
        let restored = Installer::default().restore(&base).unwrap();
        assert_eq!(restored.status, "installed"); assert!(Path::new(&restored.python).is_file());
        assert!(Path::new(&restored.python).starts_with(&custom));
        assert_eq!(restored.output_dir, paths(&base).output_dir);
        assert!(result.unwrap().torch.contains("cu128"));
        // Retry reuses source/Python and verifies that an existing venv can be synced.
        assert!(installer.install(&base).is_ok());
    }
}
