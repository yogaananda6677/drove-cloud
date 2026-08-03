use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use rand::RngCore;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, UNIX_EPOCH}};
use tauri::{AppHandle, Emitter, Manager, State};
use tiny_http::{Response, Server};
use tokio::sync::Mutex;
use walkdir::WalkDir;

const DRIVE_SCOPE: &str =
    "https://www.googleapis.com/auth/drive.file \
     https://www.googleapis.com/auth/drive.metadata.readonly \
     https://www.googleapis.com/auth/userinfo.email";

#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error("{0}")] Message(String),
    #[error(transparent)] Io(#[from] std::io::Error),
    #[error(transparent)] Http(#[from] reqwest::Error),
    #[error(transparent)] Json(#[from] serde_json::Error),
}

type Result<T> = std::result::Result<T, AppError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct AppConfig {
    local_folder: Option<String>,
    drive_folder_id: Option<String>,
    drive_folder_name: String,
    google_client_id: String,
    google_client_secret: String,
    auto_sync: bool,
    sync_interval_seconds: u64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            local_folder: None,
            drive_folder_id: None,
            drive_folder_name: "Drove Cloud".into(),
            google_client_id: String::new(),
            google_client_secret: String::new(),
            auto_sync: false,
            sync_interval_seconds: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct TokenData {
    access_token: String,
    refresh_token: Option<String>,
    expires_at: i64,
    email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct FileRecord {
    drive_file_id: String,
    size: u64,
    modified_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SyncIndex {
    files: HashMap<String, FileRecord>,
}

#[derive(Clone)]
struct RuntimeState {
    data_dir: PathBuf,
    worker_running: Arc<AtomicBool>,
    sync_lock: Arc<Mutex<()>>,
}

#[derive(Serialize)]
struct AppStatus {
    connected: bool,
    email: Option<String>,
    config: AppConfig,
    worker_running: bool,
}

#[derive(Serialize, Clone)]
struct SyncEvent {
    kind: String,
    path: Option<String>,
    message: String,
    current: Option<usize>,
    total: Option<usize>,
    percent: Option<u8>,
}

fn config_path(state: &RuntimeState) -> PathBuf { state.data_dir.join("config.json") }
fn token_path(state: &RuntimeState) -> PathBuf { state.data_dir.join("tokens.json") }
fn index_path(state: &RuntimeState) -> PathBuf { state.data_dir.join("sync-index.json") }

fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    fs::read_to_string(path).ok().and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn emit(app: &AppHandle, kind: &str, path: Option<String>, message: impl Into<String>) {
    let _ = app.emit("sync-event", SyncEvent {
        kind: kind.into(), path, message: message.into(), current: None, total: None, percent: None,
    });
}

fn emit_progress(app: &AppHandle, path: Option<String>, current: usize, total: usize, percent: u8, message: impl Into<String>) {
    let _ = app.emit("sync-event", SyncEvent {
        kind: "progress".into(), path, message: message.into(), current: Some(current), total: Some(total), percent: Some(percent.min(100)),
    });
}

#[tauri::command]
fn get_status(state: State<RuntimeState>) -> AppStatus {
    let config: AppConfig = load_json(&config_path(&state));
    let token: TokenData = load_json(&token_path(&state));
    AppStatus {
        connected: !token.refresh_token.as_deref().unwrap_or("").is_empty() || (!token.access_token.is_empty() && token.expires_at > Utc::now().timestamp()),
        email: token.email,
        config,
        worker_running: state.worker_running.load(Ordering::SeqCst),
    }
}

#[tauri::command]
fn save_config(state: State<RuntimeState>, config: AppConfig) -> std::result::Result<(), String> {
    if config.sync_interval_seconds < 10 {
        return Err("Interval minimal adalah 10 detik.".into());
    }
    save_json(&config_path(&state), &config).map_err(|e| e.to_string())
}

#[tauri::command]
fn google_logout(state: State<RuntimeState>) -> std::result::Result<(), String> {
    if token_path(&state).exists() { fs::remove_file(token_path(&state)).map_err(|e| e.to_string())?; }
    Ok(())
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: i64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct UserInfo { email: Option<String> }

fn random_urlsafe(bytes: usize) -> String {
    let mut data = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut data);
    URL_SAFE_NO_PAD.encode(data)
}

#[tauri::command]
async fn google_login(state: State<'_, RuntimeState>) -> std::result::Result<(), String> {
    let config: AppConfig = load_json(&config_path(&state));
    if config.google_client_id.trim().is_empty() {
        return Err("Google OAuth Client ID belum diisi.".into());
    }

    let verifier = random_urlsafe(48);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let oauth_state = random_urlsafe(24);
    let server = Server::http("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = server.server_addr().to_ip().ok_or("Gagal membuat callback localhost")?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/");
    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&code_challenge={}&code_challenge_method=S256&state={}",
        urlencoding::encode(config.google_client_id.trim()),
        urlencoding::encode(&redirect_uri),
        urlencoding::encode(DRIVE_SCOPE),
        urlencoding::encode(&challenge),
        urlencoding::encode(&oauth_state),
    );
    open::that(auth_url).map_err(|e| format!("Gagal membuka browser: {e}"))?;

    let callback = tokio::task::spawn_blocking(move || -> std::result::Result<(String, String), String> {
        let request = server.recv_timeout(Duration::from_secs(180)).map_err(|e| e.to_string())?.ok_or("Login dibatalkan atau waktu habis")?;
        let url = url::Url::parse(&format!("http://localhost{}", request.url())).map_err(|e| e.to_string())?;
        let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
        let response_html = if params.contains_key("code") {
            "<!doctype html><html><head><meta charset='utf-8'><title>Drove Cloud</title></head><body style='font-family:sans-serif;background:#08101c;color:#fff;padding:40px'><h2>Callback Google diterima</h2><p>Kembali ke Drove Cloud untuk menyelesaikan proses login. Tab ini boleh ditutup.</p></body></html>"
        } else {
            "<!doctype html><html><head><meta charset='utf-8'><title>Drove Cloud</title></head><body><h2>Login gagal</h2><p>Kembali ke Drove Cloud untuk melihat detail.</p></body></html>"
        };
        let content_type = "Content-Type: text/html; charset=utf-8"
            .parse::<tiny_http::Header>()
            .map_err(|_| "Gagal membuat header respons callback".to_string())?;
        let _ = request.respond(Response::from_string(response_html).with_header(content_type));
        Ok((params.get("code").cloned().ok_or_else(|| params.get("error").cloned().unwrap_or("Kode OAuth tidak diterima".into()))?, params.get("state").cloned().unwrap_or_default()))
    }).await.map_err(|e| e.to_string())??;

    if callback.1 != oauth_state { return Err("OAuth state tidak cocok. Login ditolak untuk keamanan.".into()); }

    let client = Client::new();

    let mut token_params = vec![
        ("client_id", config.google_client_id.trim()),
        ("code", callback.0.as_str()),
        ("code_verifier", verifier.as_str()),
        ("grant_type", "authorization_code"),
        ("redirect_uri", redirect_uri.as_str()),
    ];
    if !config.google_client_secret.trim().is_empty() {
        token_params.push(("client_secret", config.google_client_secret.trim()));
    }

    let token_response = client
        .post("https://oauth2.googleapis.com/token")
        .form(&token_params)
        .send()
        .await
        .map_err(|e| format!("Gagal menghubungi Google OAuth: {e}"))?;

    let status = token_response.status();

    let response_body = token_response
        .text()
        .await
        .map_err(|e| format!("Gagal membaca respons token Google: {e}"))?;

    if !status.is_success() {
        if response_body.contains("client_secret is missing") {
            return Err(
                "Google meminta Client Secret untuk OAuth client ini. Isi Client Secret dari file JSON credential Desktop app di pengaturan Drove Cloud."
                    .into(),
            );
        }
        return Err(format!(
            "Pertukaran token gagal ({status}): {response_body}"
        ));
    }

    let token: TokenResponse = serde_json::from_str(&response_body)
        .map_err(|e| format!("Respons token Google tidak valid: {e}"))?;

    if token.scope.as_deref().is_some_and(|scope| {
        !scope.split_whitespace().any(|item| item == "https://www.googleapis.com/auth/drive.file")
    }) {
        return Err("Google tidak memberikan izin Drive yang diminta. Putuskan akun, pastikan scope Google Drive diizinkan pada OAuth consent screen, lalu hubungkan ulang akun.".into());
    }

    let user: UserInfo = client
        .get("https://www.googleapis.com/oauth2/v2/userinfo")
        .bearer_auth(&token.access_token)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    save_json(&token_path(&state), &TokenData {
        access_token: token.access_token,
        refresh_token: token.refresh_token,
        expires_at: Utc::now().timestamp() + token.expires_in - 60,
        email: user.email,
    }).map_err(|e| e.to_string())
}

async fn valid_access_token(state: &RuntimeState, client: &Client) -> Result<String> {
    let mut token: TokenData = load_json(&token_path(state));
    if !token.access_token.is_empty() && token.expires_at > Utc::now().timestamp() { return Ok(token.access_token); }
    let refresh = token.refresh_token.clone().ok_or_else(|| AppError::Message("Akun Google belum terhubung atau refresh token tidak tersedia.".into()))?;
    let config: AppConfig = load_json(&config_path(state));
    let mut refresh_params = vec![
        ("client_id", config.google_client_id.as_str()),
        ("refresh_token", refresh.as_str()),
        ("grant_type", "refresh_token"),
    ];
    if !config.google_client_secret.trim().is_empty() {
        refresh_params.push(("client_secret", config.google_client_secret.trim()));
    }
    let refreshed: TokenResponse = client.post("https://oauth2.googleapis.com/token")
        .form(&refresh_params)
        .send().await?.error_for_status()?.json().await?;
    token.access_token = refreshed.access_token;
    token.expires_at = Utc::now().timestamp() + refreshed.expires_in - 60;
    if refreshed.refresh_token.is_some() { token.refresh_token = refreshed.refresh_token; }
    save_json(&token_path(state), &token)?;
    Ok(token.access_token)
}

#[derive(Deserialize)]
struct DriveFile { id: String }

#[derive(Deserialize)]
struct DriveIdList { files: Vec<DriveFile> }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveQuota {
    limit: Option<String>,
    usage: String,
    usage_in_drive: String,
    usage_in_drive_trash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveAbout {
    storage_quota: DriveQuota,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct DriveItem {
    id: String,
    name: String,
    mime_type: String,
    size: Option<String>,
    modified_time: Option<String>,
    web_view_link: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveFileList {
    files: Vec<DriveItem>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DriveOverview {
    storage_limit: Option<String>,
    storage_usage: String,
    drive_usage: String,
    trash_usage: String,
    files: Vec<DriveItem>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupReport {
    removed_files: usize,
    skipped_files: usize,
    freed_bytes: u64,
}

#[derive(Deserialize)]
struct RemoteFileState {
    size: Option<String>,
    trashed: Option<bool>,
}

async fn google_error(response: reqwest::Response, context: &str) -> AppError {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let hint = if body.contains("ACCESS_TOKEN_SCOPE_INSUFFICIENT") || body.contains("insufficient authentication scopes") {
        " Token yang tersimpan tidak memiliki izin Google Drive. Putuskan akun di Drove Cloud, lalu hubungkan ulang dan setujui akses Google Drive."
    } else if status == reqwest::StatusCode::FORBIDDEN {
        " Pastikan Google Drive API sudah diaktifkan pada project Google Cloud yang sama dengan OAuth Client."
    } else {
        ""
    };
    AppError::Message(format!("{context} ({status}): {body}{hint}"))
}

#[tauri::command]
async fn get_drive_overview(state: State<'_, RuntimeState>, folder_id: Option<String>) -> std::result::Result<DriveOverview, String> {
    let client = Client::new();
    let token = valid_access_token(&state, &client).await.map_err(|e| e.to_string())?;
    let config: AppConfig = load_json(&config_path(&state));

    let about_response = client
        .get("https://www.googleapis.com/drive/v3/about")
        .bearer_auth(&token)
        .query(&[("fields", "storageQuota")])
        .send()
        .await
        .map_err(|e| format!("Gagal mengambil informasi storage: {e}"))?;
    if !about_response.status().is_success() {
        return Err(google_error(about_response, "Gagal mengambil informasi storage").await.to_string());
    }
    let about: DriveAbout = about_response.json().await.map_err(|e| e.to_string())?;

    let query = folder_id
        .as_ref()
        .or(config.drive_folder_id.as_ref())
        .map(|id| format!("'{id}' in parents and trashed = false"))
        .unwrap_or_else(|| "trashed = false".into());
    let files_response = client
        .get("https://www.googleapis.com/drive/v3/files")
        .bearer_auth(&token)
        .query(&[
            ("q", query.as_str()),
            ("pageSize", "100"),
            ("orderBy", "modifiedTime desc"),
            ("fields", "files(id,name,mimeType,size,modifiedTime,webViewLink)"),
        ])
        .send()
        .await
        .map_err(|e| format!("Gagal mengambil daftar file: {e}"))?;
    if !files_response.status().is_success() {
        return Err(google_error(files_response, "Gagal mengambil daftar file").await.to_string());
    }
    let list: DriveFileList = files_response.json().await.map_err(|e| e.to_string())?;

    Ok(DriveOverview {
        storage_limit: about.storage_quota.limit,
        storage_usage: about.storage_quota.usage,
        drive_usage: about.storage_quota.usage_in_drive,
        trash_usage: about.storage_quota.usage_in_drive_trash,
        files: list.files,
    })
}

#[tauri::command]
async fn restore_drive_file(
    state: State<'_, RuntimeState>,
    file_id: String,
    mime_type: String,
    destination_path: String,
) -> std::result::Result<(), String> {
    let client = Client::new();
    let token = valid_access_token(&state, &client).await.map_err(|e| e.to_string())?;
    let google_export = match mime_type.as_str() {
        "application/vnd.google-apps.document" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
        "application/vnd.google-apps.spreadsheet" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        "application/vnd.google-apps.presentation" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
        "application/vnd.google-apps.drawing" => Some("image/png"),
        _ => None,
    };
    let mut request = if let Some(export_mime) = google_export {
        client
            .get(format!("https://www.googleapis.com/drive/v3/files/{file_id}/export"))
            .query(&[("mimeType", export_mime)])
    } else {
        client
            .get(format!("https://www.googleapis.com/drive/v3/files/{file_id}"))
            .query(&[("alt", "media")])
    };
    request = request.bearer_auth(&token);
    let response = request.send().await.map_err(|e| format!("Gagal mengunduh file: {e}"))?;
    if !response.status().is_success() {
        return Err(google_error(response, "Restore file gagal").await.to_string());
    }
    let bytes = response.bytes().await.map_err(|e| format!("Gagal membaca file dari Drive: {e}"))?;
    let destination = PathBuf::from(destination_path);
    if let Some(parent) = destination.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|e| format!("Gagal membuat folder tujuan: {e}"))?;
    }
    tokio::fs::write(&destination, bytes).await.map_err(|e| format!("Gagal menyimpan file restore: {e}"))
}

#[tauri::command]
async fn rename_drive_item(
    state: State<'_, RuntimeState>,
    file_id: String,
    new_name: String,
) -> std::result::Result<(), String> {
    let name = new_name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Err("Nama file atau folder tidak valid.".into());
    }
    let client = Client::new();
    let token = valid_access_token(&state, &client).await.map_err(|e| e.to_string())?;
    let response = client
        .patch(format!("https://www.googleapis.com/drive/v3/files/{file_id}?fields=id"))
        .bearer_auth(&token)
        .json(&serde_json::json!({ "name": name }))
        .send()
        .await
        .map_err(|e| format!("Gagal mengganti nama: {e}"))?;
    if !response.status().is_success() {
        return Err(google_error(response, "Gagal mengganti nama file atau folder").await.to_string());
    }
    Ok(())
}

#[tauri::command]
async fn clean_local_files(state: State<'_, RuntimeState>) -> std::result::Result<CleanupReport, String> {
    let _guard = state.sync_lock.lock().await;
    let config: AppConfig = load_json(&config_path(&state));
    let root = PathBuf::from(config.local_folder.ok_or("Folder lokal belum dipilih.")?);
    let canonical_root = root.canonicalize().map_err(|e| format!("Folder lokal tidak dapat dibuka: {e}"))?;
    let index: SyncIndex = load_json(&index_path(&state));
    let client = Client::new();
    let token = valid_access_token(&state, &client).await.map_err(|e| e.to_string())?;
    let mut report = CleanupReport { removed_files: 0, skipped_files: 0, freed_bytes: 0 };

    for (relative, record) in index.files {
        let relative_path = Path::new(&relative);
        if relative_path.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
            report.skipped_files += 1;
            continue;
        }
        let local_path = canonical_root.join(relative_path);
        if !local_path.exists() { continue; }
        let canonical_file = match local_path.canonicalize() {
            Ok(path) if path.starts_with(&canonical_root) => path,
            _ => { report.skipped_files += 1; continue; }
        };
        let (size, modified_unix) = match file_metadata(&canonical_file) {
            Ok(metadata) => metadata,
            Err(_) => { report.skipped_files += 1; continue; }
        };
        if size != record.size || modified_unix != record.modified_unix {
            report.skipped_files += 1;
            continue;
        }
        let response = match client
            .get(format!("https://www.googleapis.com/drive/v3/files/{}", record.drive_file_id))
            .bearer_auth(&token)
            .query(&[("fields", "size,trashed")])
            .send()
            .await
        {
            Ok(response) => response,
            Err(_) => { report.skipped_files += 1; continue; }
        };
        if !response.status().is_success() {
            report.skipped_files += 1;
            continue;
        }
        let remote: RemoteFileState = match response.json().await {
            Ok(remote) => remote,
            Err(_) => { report.skipped_files += 1; continue; }
        };
        let remote_size = remote.size.as_deref().and_then(|value| value.parse::<u64>().ok());
        if remote.trashed.unwrap_or(false) || remote_size != Some(size) {
            report.skipped_files += 1;
            continue;
        }
        match tokio::fs::remove_file(&canonical_file).await {
            Ok(()) => { report.removed_files += 1; report.freed_bytes += size; }
            Err(_) => report.skipped_files += 1,
        }
    }
    Ok(report)
}

async fn ensure_drive_folder(state: &RuntimeState, client: &Client, token: &str) -> Result<String> {
    let mut config: AppConfig = load_json(&config_path(state));
    if let Some(id) = &config.drive_folder_id { return Ok(id.clone()); }
    let metadata = serde_json::json!({ "name": config.drive_folder_name, "mimeType": "application/vnd.google-apps.folder" });
    let response = client.post("https://www.googleapis.com/drive/v3/files?fields=id")
        .bearer_auth(token).json(&metadata).send().await?;
    if !response.status().is_success() {
        return Err(google_error(response, "Gagal membuat folder Drove Cloud").await);
    }
    let folder: DriveFile = response.json().await?;
    config.drive_folder_id = Some(folder.id.clone());
    save_json(&config_path(state), &config)?;
    Ok(folder.id)
}

async fn ensure_child_folder(client: &Client, token: &str, parent_id: &str, name: &str) -> Result<String> {
    let escaped_name = name.replace('\\', "\\\\").replace('\'', "\\'");
    let query = format!(
        "'{parent_id}' in parents and name = '{escaped_name}' and mimeType = 'application/vnd.google-apps.folder' and trashed = false"
    );
    let response = client
        .get("https://www.googleapis.com/drive/v3/files")
        .bearer_auth(token)
        .query(&[("q", query.as_str()), ("pageSize", "1"), ("fields", "files(id)")])
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(google_error(response, "Gagal mencari folder Drive").await);
    }
    let existing: DriveIdList = response.json().await?;
    if let Some(folder) = existing.files.into_iter().next() {
        return Ok(folder.id);
    }

    let metadata = serde_json::json!({
        "name": name,
        "mimeType": "application/vnd.google-apps.folder",
        "parents": [parent_id],
    });
    let response = client
        .post("https://www.googleapis.com/drive/v3/files?fields=id")
        .bearer_auth(token)
        .json(&metadata)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(google_error(response, "Gagal membuat subfolder Drive").await);
    }
    Ok(response.json::<DriveFile>().await?.id)
}

async fn ensure_folder_path(
    client: &Client,
    token: &str,
    root_id: &str,
    relative_parent: Option<&Path>,
    cache: &mut HashMap<String, String>,
) -> Result<String> {
    let mut parent_id = root_id.to_string();
    let mut path_key = String::new();
    let Some(parent_path) = relative_parent else { return Ok(parent_id); };

    for component in parent_path.components() {
        let std::path::Component::Normal(name) = component else { continue; };
        let name = name.to_string_lossy();
        if !path_key.is_empty() { path_key.push('/'); }
        path_key.push_str(&name);
        if let Some(cached) = cache.get(&path_key) {
            parent_id = cached.clone();
            continue;
        }
        parent_id = ensure_child_folder(client, token, &parent_id, &name).await?;
        cache.insert(path_key.clone(), parent_id.clone());
    }
    Ok(parent_id)
}

fn file_metadata(path: &Path) -> Result<(u64, u64)> {
    let m = fs::metadata(path)?;
    let modified = m.modified()?.duration_since(UNIX_EPOCH).map_err(|_| AppError::Message("Waktu modifikasi file tidak valid".into()))?.as_secs();
    Ok((m.len(), modified))
}

async fn upload_file(client: &Client, token: &str, path: &Path, file_name: &str, parent_id: &str, existing_id: Option<&str>) -> Result<String> {
    let bytes = tokio::fs::read(path).await?;
    let mime = mime_guess::from_path(path).first_or_octet_stream().to_string();
    let (method, url, metadata) = if let Some(id) = existing_id {
        (reqwest::Method::PATCH, format!("https://www.googleapis.com/upload/drive/v3/files/{id}?uploadType=resumable&fields=id"), serde_json::json!({"name": file_name}))
    } else {
        (reqwest::Method::POST, "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&fields=id".into(), serde_json::json!({"name": file_name, "parents": [parent_id]}))
    };
    let init = client.request(method, &url).bearer_auth(token)
        .header("X-Upload-Content-Type", &mime)
        .header("X-Upload-Content-Length", bytes.len())
        .json(&metadata).send().await?.error_for_status()?;
    let location = init.headers().get("Location").and_then(|v| v.to_str().ok()).ok_or_else(|| AppError::Message("Google tidak mengembalikan URL sesi upload.".into()))?.to_string();
    let uploaded: DriveFile = client.put(location).bearer_auth(token).header("Content-Type", mime).body(bytes).send().await?.error_for_status()?.json().await?;
    Ok(uploaded.id)
}

async fn run_sync(app: &AppHandle, state: &RuntimeState) -> Result<()> {
    let _guard = state.sync_lock.lock().await;
    let config: AppConfig = load_json(&config_path(state));
    let root_str = config.local_folder.ok_or_else(|| AppError::Message("Folder lokal belum dipilih.".into()))?;
    let root = PathBuf::from(&root_str);
    if !root.is_dir() { return Err(AppError::Message("Folder lokal tidak ditemukan.".into())); }
    emit(app, "scan_started", None, "Memindai perubahan file…");
    let client = Client::new();
    let token = valid_access_token(state, &client).await?;
    let drive_folder = ensure_drive_folder(state, &client, &token).await?;
    let mut folder_cache = HashMap::new();
    let mut index: SyncIndex = load_json(&index_path(state));
    let mut pending = Vec::new();
    for entry in WalkDir::new(&root).follow_links(false).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()) {
        let path = entry.path();
        let relative = path.strip_prefix(&root).map_err(|e| AppError::Message(e.to_string()))?.to_string_lossy().replace('\\', "/");
        if relative.starts_with(".git/") || relative.contains("/.git/") || relative.ends_with(".tmp") { continue; }
        let (size, modified_unix) = file_metadata(path)?;
        let old = index.files.get(&relative).cloned();
        if old.as_ref().is_some_and(|r| r.size == size && r.modified_unix == modified_unix) { continue; }
        pending.push((path.to_path_buf(), relative, size, modified_unix, old));
    }

    let total = pending.len();
    if total == 0 {
        emit_progress(app, None, 0, 0, 100, "Semua file sudah terbaru");
        emit(app, "finished", None, "Semua file sudah terbaru");
        return Ok(());
    }

    let mut uploaded_count = 0usize;
    for (position, (path, relative, size, modified_unix, old)) in pending.into_iter().enumerate() {
        let file_number = position + 1;
        let percent_before = ((position * 100) / total) as u8;
        let display_name = path.file_name().and_then(|name| name.to_str()).unwrap_or(&relative);
        emit_progress(app, Some(relative.clone()), file_number, total, percent_before, format!("Mengunggah {display_name}"));
        emit(app, "uploading", Some(relative.clone()), format!("File {file_number} dari {total}: {display_name}"));
        let relative_path = Path::new(&relative);
        let parent_id = ensure_folder_path(&client, &token, &drive_folder, relative_path.parent(), &mut folder_cache).await?;
        let file_name = path.file_name().map(|name| name.to_string_lossy()).unwrap_or_else(|| relative.as_str().into());
        match upload_file(&client, &token, &path, &file_name, &parent_id, old.as_ref().map(|r| r.drive_file_id.as_str())).await {
            Ok(id) => {
                index.files.insert(relative.clone(), FileRecord { drive_file_id: id, size, modified_unix });
                save_json(&index_path(state), &index)?;
                uploaded_count += 1;
                emit(app, "uploaded", Some(relative.clone()), "Upload berhasil");
            }
            Err(e) => emit(app, "failed", Some(relative.clone()), format!("Upload gagal: {e}")),
        }
        let percent_after = ((file_number * 100) / total) as u8;
        emit_progress(app, Some(relative), file_number, total, percent_after, format!("{file_number} dari {total} file diproses"));
    }
    emit(app, "finished", None, if uploaded_count == 0 { "Semua file sudah terbaru".into() } else { format!("Sinkronisasi selesai: {uploaded_count} file diunggah") });
    Ok(())
}

#[tauri::command]
async fn sync_now(app: AppHandle, state: State<'_, RuntimeState>) -> std::result::Result<(), String> {
    run_sync(&app, &state).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn stop_sync_worker(state: State<RuntimeState>) {
    state.worker_running.store(false, Ordering::SeqCst);
}

#[tauri::command]
fn start_sync_worker(app: AppHandle, state: State<RuntimeState>) {
    if state.worker_running.swap(true, Ordering::SeqCst) { return; }
    let runtime = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        while runtime.worker_running.load(Ordering::SeqCst) {
            if let Err(e) = run_sync(&app, &runtime).await { emit(&app, "failed", None, format!("Sinkronisasi otomatis gagal: {e}")); }
            let config: AppConfig = load_json(&config_path(&runtime));
            let seconds = config.sync_interval_seconds.max(10);
            for _ in 0..seconds {
                if !runtime.worker_running.load(Ordering::SeqCst) { break; }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    });
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            fs::create_dir_all(&data_dir)?;
            let config: AppConfig = load_json(&data_dir.join("config.json"));
            let runtime = RuntimeState { data_dir, worker_running: Arc::new(AtomicBool::new(false)), sync_lock: Arc::new(Mutex::new(())) };
            app.manage(runtime.clone());
            if config.auto_sync {
                runtime.worker_running.store(true, Ordering::SeqCst);
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    while runtime.worker_running.load(Ordering::SeqCst) {
                        if let Err(e) = run_sync(&handle, &runtime).await { emit(&handle, "failed", None, format!("Sinkronisasi otomatis gagal: {e}")); }
                        let cfg: AppConfig = load_json(&config_path(&runtime));
                        tokio::time::sleep(Duration::from_secs(cfg.sync_interval_seconds.max(10))).await;
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_status, get_drive_overview, restore_drive_file, rename_drive_item, clean_local_files, save_config, google_login, google_logout, sync_now, start_sync_worker, stop_sync_worker])
        .run(tauri::generate_context!())
        .expect("error while running Drove Cloud");
}
