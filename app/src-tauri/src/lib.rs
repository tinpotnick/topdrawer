//! The Tauri wrapper: a window on the interface in `../ui`, and a thin pass
//! from it to the shell. On Android the store key is held by the platform
//! keystore (gen/android/.../KeystorePlugin.kt); it goes from the keystore
//! to the shell without passing through the webview.

use serde_json::{json, Value as Json};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;
use topdrawer_shell::{OsEntropy, Shell};

struct App(Mutex<Shell<OsEntropy>>);

type Res = Result<Json, String>;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn with<T>(app: &tauri::State<'_, App>, f: impl FnOnce(&mut Shell<OsEntropy>) -> T) -> T {
    // A panic elsewhere must not lock the user out for the rest of the run.
    let mut shell = app.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut shell)
}

/// Every command of the interface. Runs off the main thread: unlocking
/// with a passphrase is deliberately slow.
#[tauri::command(async)]
fn call(app: tauri::State<'_, App>, command: String, args: Json) -> Res {
    with(&app, |shell| shell.call(&command, &args, now()))
}

#[cfg(target_os = "android")]
mod device {
    use super::*;
    use topdrawer_core::crypto::{b64_decode, b64_encode};

    pub struct Keystore(pub tauri::plugin::PluginHandle<tauri::Wry>);

    fn plugin(keystore: &Keystore, command: &str, args: Json) -> Res {
        keystore.0.run_mobile_plugin::<Json>(command, args).map_err(|e| match e {
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) => r.message.unwrap_or_else(|| "The device keystore refused.".into()),
            other => other.to_string(),
        })
    }

    fn bytes(reply: &Json, name: &str) -> Result<Vec<u8>, String> {
        reply[name].as_str().and_then(b64_decode).ok_or_else(|| "The device keystore gave no answer.".to_string())
    }

    #[tauri::command(async)]
    pub fn platform(keystore: tauri::State<'_, Keystore>) -> Res {
        let available = plugin(&keystore, "available", json!({})).is_ok_and(|r| r["available"] == true);
        Ok(json!({ "device_lock": available }))
    }

    #[tauri::command(async)]
    pub fn device_setup(app: tauri::State<'_, App>, keystore: tauri::State<'_, Keystore>, args: Json) -> Res {
        // The shell is not held while the device asks who is there.
        let raw = with(&app, |shell| shell.new_device_key());
        let reply = plugin(&keystore, "wrap", json!({ "key": b64_encode(&raw) }))?;
        let wrapped = bytes(&reply, "wrapped")?;
        with(&app, |shell| shell.setup_with_device(&args, &raw, &wrapped, now()))
    }

    #[tauri::command(async)]
    pub fn device_unlock(app: tauri::State<'_, App>, keystore: tauri::State<'_, Keystore>) -> Res {
        let wrapped = with(&app, |shell| shell.wrapped_key())?;
        let reply = plugin(&keystore, "unwrap", json!({ "wrapped": b64_encode(&wrapped) }))?;
        let raw = bytes(&reply, "key")?;
        with(&app, |shell| shell.unlock_with_device(&raw, now()))
    }
}

#[cfg(not(target_os = "android"))]
mod device {
    use super::*;

    /// No keystore here yet: the store is unlocked with a passphrase.
    #[tauri::command]
    pub fn platform() -> Res {
        Ok(json!({ "device_lock": false }))
    }

    #[tauri::command]
    pub fn device_setup(_args: Json) -> Res {
        Err("This device has no keystore to use.".into())
    }

    #[tauri::command]
    pub fn device_unlock() -> Res {
        Err("This device has no keystore to use.".into())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("keystore")
                .setup(|_app, _api| {
                    #[cfg(target_os = "android")]
                    {
                        let handle = _api.register_android_plugin("dev.topdrawer.app", "KeystorePlugin")?;
                        _app.manage(device::Keystore(handle));
                    }
                    Ok(())
                })
                .build(),
        )
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            // Development builds can be pointed at a scratch directory.
            #[cfg(debug_assertions)]
            let dir = std::env::var_os("TOPDRAWER_DIR").map_or(dir, Into::into);
            app.manage(App(Mutex::new(Shell::new(&dir, OsEntropy))));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            call,
            device::platform,
            device::device_setup,
            device::device_unlock
        ])
        .run(tauri::generate_context!())
        .expect("error while running Top Drawer");
}
