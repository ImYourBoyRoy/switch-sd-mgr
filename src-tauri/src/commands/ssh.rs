// ./src-tauri/src/commands/ssh.rs
//! Domain-specific controller for Switch environment manager commands related to ssh.
//! Operational Notes: Included as a sub-module of the tauri command router.
use crate::core::ssh::SshManager;
use crate::*;

#[tauri::command]
pub async fn ssh_connect(
    state: tauri::State<'_, AppState>,
    host: String,
    user: String,
    password: Option<String>,
    remote_root: String,
    trust_new_host: bool,
    allow_unrestricted_remote_paths: bool,
) -> Result<(), String> {
    let known_hosts_path = state
        .config_mgr
        .lock()
        .unwrap()
        .data_root
        .join("ssh")
        .join("known_hosts");
    let mgr = SshManager::connect(
        &host,
        &user,
        password.as_deref().filter(|value| !value.is_empty()),
        &known_hosts_path,
        trust_new_host,
        &remote_root,
        allow_unrestricted_remote_paths,
    )
    .map_err(|e: anyhow::Error| e.to_string())?;
    let mut session = state.ssh_session.lock().unwrap();
    *session = Some(mgr);
    Ok(())
}

#[tauri::command]
pub async fn ssh_read_config(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    let session = state.ssh_session.lock().unwrap();
    let mgr = session.as_ref().ok_or("Not connected")?;
    mgr.read_file(&path)
        .map_err(|e: anyhow::Error| e.to_string())
}

#[tauri::command]
pub async fn ssh_write_config(
    state: tauri::State<'_, AppState>,
    path: String,
    content: String,
) -> Result<(), String> {
    let session = state.ssh_session.lock().unwrap();
    let mgr = session.as_ref().ok_or("Not connected")?;
    mgr.write_file(&path, &content)
        .map_err(|e: anyhow::Error| e.to_string())
}

#[tauri::command]
pub async fn ssh_list_dir(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Vec<crate::core::ssh::RemoteDirEntry>, String> {
    let session = state.ssh_session.lock().unwrap();
    let mgr = session.as_ref().ok_or("Not connected")?;
    mgr.list_dir(&path)
        .map_err(|e: anyhow::Error| e.to_string())
}

#[tauri::command]
pub async fn ssh_delete_item(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<(), String> {
    let session = state.ssh_session.lock().unwrap();
    let mgr = session.as_ref().ok_or("Not connected")?;
    mgr.delete_item(&path)
        .map_err(|e: anyhow::Error| e.to_string())
}

#[tauri::command]
pub async fn ssh_create_directory(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<(), String> {
    let session = state.ssh_session.lock().unwrap();
    let mgr = session.as_ref().ok_or("Not connected")?;
    mgr.create_directory(&path)
        .map_err(|e: anyhow::Error| e.to_string())
}

#[tauri::command]
pub async fn ssh_upload_file(
    state: tauri::State<'_, AppState>,
    local_path: String,
    remote_path: String,
) -> Result<(), String> {
    let session = state.ssh_session.lock().unwrap();
    let mgr = session.as_ref().ok_or("Not connected")?;
    state
        .config_mgr
        .lock()
        .unwrap()
        .validate_local_path(std::path::Path::new(&local_path))
        .map_err(|e| e.to_string())?;
    mgr.upload_file(std::path::Path::new(&local_path), &remote_path)
        .map_err(|e: anyhow::Error| e.to_string())
}

#[tauri::command]
pub async fn ssh_download_file(
    state: tauri::State<'_, AppState>,
    remote_path: String,
    local_path: String,
) -> Result<(), String> {
    let session = state.ssh_session.lock().unwrap();
    let mgr = session.as_ref().ok_or("Not connected")?;
    let (local_path, approved_root) = {
        let config = state.config_mgr.lock().unwrap();
        let local_path = config
            .validate_local_path(std::path::Path::new(&local_path))
            .map_err(|e| e.to_string())?;
        let approved_root = config
            .approved_root_for(&local_path)
            .map_err(|e| e.to_string())?;
        (local_path, approved_root)
    };
    mgr.download_file(&remote_path, &local_path, &approved_root)
        .map_err(|e: anyhow::Error| e.to_string())
}
