//! Discord IPC with bounded reads, READY/command acknowledgement and reconnects.
use serde_json::{json, Value};
use tauri::Manager;
use std::sync::atomic::Ordering;
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, time::{timeout, Duration}};
pub const APPLICATION_ID: &str = "1583419666335006762";

#[cfg(windows)]
struct Client { pipe: tokio::net::windows::named_pipe::NamedPipeClient }
#[cfg(windows)]
impl Client {
    async fn connect(path: &str) -> Result<Self, String> {
        let mut client = Self { pipe: tokio::net::windows::named_pipe::ClientOptions::new().open(path).map_err(|_| "Discord не запущен".to_string())? };
        client.send(0, &json!({"v":1,"client_id":APPLICATION_ID})).await?;
        let response = client.receive().await?;
        if response.get("evt").and_then(Value::as_str) != Some("READY") { return Err("Discord отклонил Application ID".into()); }
        Ok(client)
    }
    async fn send(&mut self, opcode: u32, payload: &Value) -> Result<(), String> {
        let bytes = serde_json::to_vec(payload).map_err(crate::err)?;
        let mut frame = Vec::with_capacity(bytes.len() + 8);
        frame.extend(opcode.to_le_bytes()); frame.extend((bytes.len() as u32).to_le_bytes()); frame.extend(bytes);
        timeout(Duration::from_secs(3), self.pipe.write_all(&frame)).await.map_err(|_| "Discord не отвечает".to_string())?.map_err(crate::err)
    }
    async fn receive(&mut self) -> Result<Value, String> {
        // A single deadline also bounds a stream of ping frames.
        timeout(Duration::from_secs(3), async {
            loop {
                let mut header = [0_u8; 8]; self.pipe.read_exact(&mut header).await.map_err(crate::err)?;
                let opcode = u32::from_le_bytes(header[..4].try_into().unwrap());
                let length = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
                if length > 65536 { return Err("Некорректный ответ Discord".into()); }
                let mut payload = vec![0; length]; self.pipe.read_exact(&mut payload).await.map_err(crate::err)?;
                let value: Value = serde_json::from_slice(&payload).map_err(crate::err)?;
                if opcode == 3 { self.send(4, &value).await?; continue; }
                if opcode != 1 { return Err("Соединение с Discord закрыто".into()); }
                return Ok(value);
            }
        }).await.map_err(|_| "Discord не отвечает".to_string())?
    }
    async fn activity(&mut self, activity: Option<Value>) -> Result<(), String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        self.send(1, &json!({"cmd":"SET_ACTIVITY","args":{"pid":std::process::id(),"activity":activity},"nonce":nonce})).await?;
        let response = self.receive().await?;
        if response.get("nonce").and_then(Value::as_str) != Some(nonce.as_str()) || response.get("evt").and_then(Value::as_str) == Some("ERROR") { return Err("Discord отклонил обновление активности".into()); }
        Ok(())
    }
}
pub fn activity_payload(page: &str, architecture: &str, training: bool, step: u64, total: u64, installing: bool, downloading: bool, started: u64) -> Value {
    let details = if training { "Обучает LoRA" } else if installing { "Устанавливает Kohya" } else if downloading { "Загружает базовую модель" } else { match page { "dataset" => "Готовит датасет", "training" => "Настраивает обучение", "settings" => "Настраивает студию", _ => "Создаёт LoRA" } };
    let state = if training { format!("{} · шаг {} / {}", if architecture == "sd15" { "SD 1.5" } else { "SDXL" }, step, total) } else { "Flow creator studio".into() };
    json!({"details": details, "state": state, "timestamps":{"start":started / 1000},"instance":false})
}
pub fn start(app: tauri::AppHandle) {
    #[cfg(windows)]
    tauri::async_runtime::spawn(async move {
        let mut client: Option<Client> = None; let mut last = Value::Null;
        let mut last_attempt = tokio::time::Instant::now() - Duration::from_secs(20);
        let session_started = crate::now_ms();
        loop {
            let settings = app.state::<crate::integrations::Integrations>();
            if settings.stopped.load(Ordering::SeqCst) { break; }
            let enabled = settings.preferences.lock().map(|p| p.discord_enabled).unwrap_or(false);
            if !enabled {
                if let Some(mut connection) = client.take() { let _ = connection.activity(None).await; }
                last = Value::Null;
                if let Ok(mut status) = settings.discord_status.lock() { *status = "Активность выключена".into(); }
            } else {
                if client.is_none() && last_attempt.elapsed() >= Duration::from_secs(15) {
                    last_attempt = tokio::time::Instant::now();
                    for index in 0..10 {
                        if let Ok(connection) = Client::connect(&format!(r"\\?\pipe\discord-ipc-{index}")).await { client = Some(connection); break; }
                    }
                }
                if let Some(connection) = client.as_mut() {
                    let runtime = app.state::<crate::TrainingState>().runtime.lock().ok().map(|r| r.clone());
                    let context = settings.context.lock().ok().map(|c| c.clone());
                    if let (Some(runtime), Some(context)) = (runtime, context) {
                        let payload = activity_payload(&context.page, &context.architecture, runtime.status == "running", runtime.step, runtime.total,
                            app.state::<crate::installer::Installer>().is_running(), app.state::<crate::models::Downloader>().is_running(), runtime.started_at.filter(|_| runtime.status == "running").unwrap_or(session_started));
                        if payload != last || last_attempt.elapsed() >= Duration::from_secs(15) {
                            match connection.activity(Some(payload.clone())).await {
                                Ok(()) => { last = payload; last_attempt = tokio::time::Instant::now(); if let Ok(mut status) = settings.discord_status.lock() { *status = "Активность подключена".into(); } },
                                Err(_) => { client = None; last = Value::Null; },
                            }
                        }
                    }
                } else if let Ok(mut status) = settings.discord_status.lock() { *status = "Ожидаем настольный Discord…".into(); }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        if let Some(mut connection) = client { let _ = connection.activity(None).await; }
    });
    #[cfg(not(windows))]
    { let _ = app; }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presence_contains_only_generic_context_and_progress() {
        let value = activity_payload("training", "sd15", true, 10, 100, false, false, 10000);
        assert_eq!(value["state"], "SD 1.5 · шаг 10 / 100"); assert_eq!(value["timestamps"]["start"], 10);
        assert_eq!(activity_payload("dataset", "sdxl", false, 0, 0, false, false, 0)["details"], "Готовит датасет");
        assert_eq!(activity_payload("settings", "sdxl", false, 0, 0, true, false, 0)["details"], "Устанавливает Kohya");
    }
    #[cfg(windows)]
    #[test]
    fn discord_ipc_handshake_set_and_clear_are_acknowledged() {
        tauri::async_runtime::block_on(async {
            let path = format!(r"\\.\pipe\flow-discord-test-{}", crate::now_ms());
            let server = tokio::net::windows::named_pipe::ServerOptions::new().first_pipe_instance(true).create(&path).unwrap();
            let server_task = tauri::async_runtime::spawn(async move {
                server.connect().await.unwrap(); let mut server = server;
                for stage in 0..3 {
                    let opcode = server.read_u32_le().await.unwrap(); let length = server.read_u32_le().await.unwrap(); let mut bytes = vec![0; length as usize]; server.read_exact(&mut bytes).await.unwrap();
                    let value: Value = serde_json::from_slice(&bytes).unwrap();
                    let response = if stage == 0 { assert_eq!(opcode, 0); assert_eq!(value["client_id"], APPLICATION_ID); json!({"evt":"READY"}) }
                        else { assert_eq!(opcode, 1); assert_eq!(value["cmd"], "SET_ACTIVITY"); if stage == 2 { assert!(value["args"]["activity"].is_null()); } json!({"cmd":"SET_ACTIVITY","nonce":value["nonce"]}) };
                    let data = serde_json::to_vec(&response).unwrap(); server.write_u32_le(1).await.unwrap(); server.write_u32_le(data.len() as u32).await.unwrap(); server.write_all(&data).await.unwrap();
                }
            });
            let mut client = Client::connect(&path).await.unwrap(); client.activity(Some(json!({"details":"Flow creator studio"}))).await.unwrap(); client.activity(None).await.unwrap(); server_task.await.unwrap();
        });
    }
}
