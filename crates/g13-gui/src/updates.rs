use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, async_runtime::Mutex};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_updater::{Update, UpdaterExt};

#[cfg(test)]
mod release_test;

static INSTALL: Mutex<()> = Mutex::const_new(());

/// Keep release selection and download URLs in Rust. Only a displayed version
/// crosses the webview boundary when the user chooses to install.
async fn latest(app: &AppHandle, stopped: Arc<AtomicBool>) -> Result<Option<Update>, String> {
    let handle = app.clone();
    let updater = app
        .updater_builder()
        .timeout(Duration::from_secs(15))
        .on_before_exit(move || {
            super::stop_runtime(&handle);
            stopped.store(true, Ordering::Release);
        })
        .build()
        .map_err(|error| error.to_string())?;
    let update = updater.check().await.map_err(|error| error.to_string())?;
    if let Some(ref release) = update {
        let expected = format!(
            "https://github.com/mproth858/gnexus/releases/download/v{0}/G-Nexus-{0}-windows-x64-setup.exe",
            release.version
        );
        if release.download_url.as_str() != expected {
            return Err("The update feed points to an unexpected Windows installer.".into());
        }
    }
    Ok(update)
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<String>, String> {
    Ok(latest(&app, Arc::default())
        .await?
        .map(|release| release.version))
}

#[tauri::command]
pub async fn install_update(app: AppHandle, version: String) -> Result<(), String> {
    let _install = INSTALL
        .try_lock()
        .map_err(|_| "An update is already being installed.")?;
    let stopped = Arc::new(AtomicBool::new(false));
    let mut update = latest(&app, stopped.clone())
        .await?
        .filter(|release| release.version == version)
        .ok_or("The available release changed. Check for updates again.")?;
    update.timeout = Some(Duration::from_secs(300));
    // Tauri verifies the installer signature and signed version before handing
    // off to NSIS. Device workers continue running throughout the download.
    let result = update.download_and_install(|_, _| {}, || {}).await;
    if let Err(error) = result {
        if stopped.load(Ordering::Acquire) {
            app.dialog().message(format!("Windows could not start the installer. G Nexus will reopen to reconnect your devices.\n\n{error}"))
                .title("G Nexus update").blocking_show();
            app.request_restart();
        }
        return Err(error.to_string());
    }
    Ok(())
}
