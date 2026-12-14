//! What the interface can ask about the lock on the index: whether it opened, what to do when it didn't, the Windows
//! Hello lock, and the export of what was made by hand.

use super::*;
use effodio_core::vault::{self as core_vault, Lost};
use std::sync::Mutex as StdMutex;
use tauri_plugin_dialog::DialogExt as _;

/// Why the index could not be opened at start, if it could not.
static PROBLEM: StdMutex<Option<(bool, String)>> = StdMutex::new(None);

/// Opens the lock for this run. Called once, before anything reads the index.
pub fn open_at_start() {
    let outcome = core_vault::ensure();
    let mut slot = PROBLEM.lock().unwrap();
    *slot = match outcome {
        Ok(_) => None,
        // A lost key can be started over from; a closed Hello prompt only needs asking again.
        Err(error) => Some((error.downcast_ref::<Lost>().is_some(), format!("{error:#}"))),
    };
    if slot.is_none() {
        effodio_core::lock::sweep_cache(&config::cache_folder(), Duration::from_secs(600));
    }
}

pub fn locked() -> bool {
    PROBLEM.lock().unwrap().is_some()
}

#[derive(Serialize)]
pub struct VaultState {
    /// `open`, `lost` (the key can't be had: starting over is offered) or `retry` (ask again).
    state: &'static str,
    message: String,
    hello_supported: bool,
    hello_on: bool,
    /// Plain copies of the index still waiting in `Backups` to be locked.
    plain_copies: usize,
    /// Another part of Effodio is locking the index right now.
    locking: bool,
}

#[tauri::command(async)]
pub fn vault_state() -> VaultState {
    let (state, message) = match PROBLEM.lock().unwrap().clone() {
        None => ("open", String::new()),
        Some((true, message)) => ("lost", message),
        Some((false, message)) => ("retry", message),
    };
    VaultState {
        state,
        message,
        hello_supported: effodio_core::hello::supported(),
        hello_on: core_vault::hello_on(&core_vault::key_file()),
        plain_copies: effodio_core::lock::plain_copies_left(&effodio_core::config::index_file()),
        locking: effodio_core::lock::being_locked(&effodio_core::config::index_file()),
    }
}

/// Asks for the key again (Windows Hello was closed, say).
#[tauri::command(async)]
pub fn vault_retry() -> VaultState {
    open_at_start();
    vault_state()
}

/// The key is lost and the person chose to read their files again: what was locked is moved aside, whole (into
/// `Locked-<time>` beside it), and the app starts again with a new index.
#[tauri::command(async)]
pub fn vault_start_over(app: AppHandle) -> Result<(), String> {
    if !matches!(PROBLEM.lock().unwrap().as_ref(), Some((true, _))) {
        return Err("The index isn't locked out: there is nothing to start over from.".into());
    }
    core_vault::start_over().map_err(text)?;
    *PROBLEM.lock().unwrap() = None;
    shutdown(&app);
    app.restart()
}

/// Windows Hello on or off for the key. Asks the person to prove themselves.
#[tauri::command(async)]
pub fn hello_set(on: bool) -> Result<(), String> {
    let key = core_vault::current().ok_or("The index is locked out; nothing to protect yet.")?;
    if on && !effodio_core::hello::supported() {
        return Err(
            "Windows Hello isn't set up on this computer. Set up a PIN, face or fingerprint in Windows settings first."
                .into(),
        );
    }
    core_vault::set_hello(&core_vault::key_file(), &key, on).map_err(text)
}

/// What was made by hand, to a file the person chooses, locked by a passphrase. `None` when they closed the dialog.
#[tauri::command(async)]
pub fn keep_export(app: AppHandle, passphrase: String) -> Result<Option<Value>, String> {
    let shared = state(&app);
    shared.pinned.store(true, Ordering::Relaxed);
    let picked = app
        .dialog()
        .file()
        .set_file_name("effodio-my-names-and-settings.effodio")
        .add_filter("Effodio export", &["effodio"])
        .blocking_save_file();
    shared.pinned.store(false, Ordering::Relaxed);
    let Some(file) = picked.and_then(|path| path.into_path().ok()) else { return Ok(None) };
    let request = json!({"op": "keep_export", "file": file, "passphrase": passphrase});
    shared.serve.ask(request, Duration::from_secs(60)).map(Some).map_err(text)
}

/// Puts back an export the person chooses. Returns what was found, including the settings for the page to apply.
#[tauri::command(async)]
pub fn keep_import(app: AppHandle, passphrase: String) -> Result<Option<Value>, String> {
    let shared = state(&app);
    shared.pinned.store(true, Ordering::Relaxed);
    let picked = app.dialog().file().add_filter("Effodio export", &["effodio"]).blocking_pick_file();
    shared.pinned.store(false, Ordering::Relaxed);
    let Some(file) = picked.and_then(|path| path.into_path().ok()) else { return Ok(None) };
    let request = json!({"op": "keep_import", "file": file, "passphrase": passphrase});
    shared.serve.ask(request, Duration::from_secs(60)).map(Some).map_err(text)
}
