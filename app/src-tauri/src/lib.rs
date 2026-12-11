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
    pub struct Files(pub tauri::plugin::PluginHandle<tauri::Wry>);
    pub struct Reminders(pub tauri::plugin::PluginHandle<tauri::Wry>);
    pub struct Look(pub tauri::plugin::PluginHandle<tauri::Wry>);

    /// Whether the phone will show reminders (`ask` false), or ask the
    /// person to let it (`ask` true).
    #[tauri::command(async)]
    pub fn reminders_allowed(reminders: tauri::State<'_, Reminders>, ask: bool) -> Res {
        reminders.0.run_mobile_plugin::<Json>(if ask { "ask" } else { "allowed" }, json!({})).map_err(|e| e.to_string())
    }

    /// The colours behind the status bar and the navigation bar.
    #[tauri::command(async)]
    pub fn set_bars(look: tauri::State<'_, Look>, top: String, bottom: String, top_light: bool, bottom_light: bool) -> Res {
        look.0
            .run_mobile_plugin::<Json>("bars", json!({ "top": top, "bottom": bottom, "topLight": top_light, "bottomLight": bottom_light }))
            .map_err(|e| e.to_string())
    }

    /// Tell the phone what to say and when, with the app shut. `items` is a
    /// JSON list of titles and times, never an item's details.
    #[tauri::command(async)]
    pub fn set_reminders(reminders: tauri::State<'_, Reminders>, items: String) -> Res {
        reminders.0.run_mobile_plugin::<Json>("set", json!({ "items": items })).map_err(|e| match e {
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) => r.message.unwrap_or_else(|| "The reminders could not be set.".into()),
            other => other.to_string(),
        })?;
        Ok(json!({}))
    }

    /// Hand a sealed file to the share sheet.
    #[tauri::command(async)]
    pub fn save_file(files: tauri::State<'_, Files>, name: String, data: String, plain: Option<bool>) -> Res {
        let args = json!({ "name": name, "data": data, "plain": plain.unwrap_or(false) });
        files.0.run_mobile_plugin::<Json>("share", args).map_err(|e| match e {
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) => r.message.unwrap_or_else(|| "The file could not be shared.".into()),
            other => other.to_string(),
        })?;
        Ok(json!({}))
    }

    /// A file the app was opened with, from a message or a file manager:
    /// given once, then forgotten.
    #[tauri::command(async)]
    pub fn take_file(files: tauri::State<'_, Files>) -> Res {
        files.0.run_mobile_plugin::<Json>("take", json!({})).map_err(|e| e.to_string())
    }

    /// The share sheet is where a phone asks where a file should go.
    #[tauri::command]
    pub fn choose_place(_name: String) -> Res {
        Ok(json!({ "chosen": true }))
    }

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
        Ok(json!({ "device_lock": available, "share": true, "reminders": true, "notify": false, "bars": true }))
    }

    /// The phone's reminders are alarms it keeps itself; nothing to do here.
    #[tauri::command]
    pub fn notify(_title: String, _body: String) -> Res {
        Ok(json!({}))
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
        Ok(json!({ "device_lock": false, "share": false, "reminders": false, "notify": true }))
    }

    /// Say something through the desktop's notifications. A title and a
    /// date, never an item's details.
    #[tauri::command(async)]
    pub fn notify(app: tauri::AppHandle, title: String, body: String) -> Res {
        use tauri_plugin_notification::NotificationExt;
        app.notification().builder().title(title).body(body).show().map_err(|e| e.to_string())?;
        Ok(json!({}))
    }

    /// A computer asks nothing before showing a notification.
    #[tauri::command]
    pub fn reminders_allowed(_ask: bool) -> Res {
        Ok(json!({ "allowed": true }))
    }

    /// A computer's window has no bars of ours to colour.
    #[tauri::command]
    pub fn set_bars(_top: String, _bottom: String, _top_light: bool, _bottom_light: bool) -> Res {
        Ok(json!({}))
    }

    /// A file the app was started with, by opening it from a file manager.
    pub struct Launched(pub Mutex<Option<Vec<u8>>>);

    fn read_small(path: std::path::PathBuf) -> Option<Vec<u8>> {
        const LARGEST: u64 = 64 * 1024 * 1024;
        Some(path)
            .filter(|path| std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= LARGEST))
            .and_then(|path| std::fs::read(path).ok())
    }

    pub fn launched() -> Launched {
        Launched(Mutex::new(std::env::args_os().nth(1).map(Into::into).and_then(read_small)))
    }

    /// Top Drawer was started again while it was already running, perhaps
    /// by opening a file. There is only ever one copy running, so that two
    /// never write to the same store: this one comes to the front and takes
    /// the file.
    pub fn started_again(app: &tauri::AppHandle, args: Vec<String>, from: String) {
        use tauri::Emitter;
        let file = args.get(1).map(|name| std::path::Path::new(&from).join(name)).and_then(read_small);
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
        if file.is_some() {
            if let Ok(mut waiting) = app.state::<Launched>().0.lock() {
                *waiting = file;
            }
            let _ = app.emit("inbox", ());
        }
    }

    /// Given once, then forgotten.
    #[tauri::command]
    pub fn take_file(launched: tauri::State<'_, Launched>) -> Res {
        let file = launched.0.lock().ok().and_then(|mut f| f.take());
        Ok(match file {
            Some(bytes) => json!({ "data": topdrawer_core::crypto::b64_encode(&bytes) }),
            None => json!({}),
        })
    }

    /// A computer reminds only while the app is open.
    #[tauri::command]
    pub fn set_reminders(_items: String) -> Res {
        Ok(json!({}))
    }

    /// Where the person said the next file should go.
    pub struct Chosen(pub Mutex<Option<std::path::PathBuf>>);

    /// Ask where to save a file that is meant to be kept, such as a backup,
    /// so it can go straight to a memory stick or a synced folder. Asked
    /// before the file is made: saying no makes nothing. The place stays on
    /// this side; the interface is told only whether one was chosen.
    #[tauri::command(async)]
    pub fn choose_place(app: tauri::AppHandle, chosen: tauri::State<'_, Chosen>, name: String) -> Res {
        use tauri_plugin_dialog::DialogExt;
        let mut place = chosen.0.lock().map_err(|_| "The file could not be saved.")?;
        *place = None;
        // Development builds pointed at a scratch folder save there unasked.
        #[cfg(debug_assertions)]
        if std::env::var_os("TOPDRAWER_OUT").is_some() {
            return Ok(json!({ "chosen": true }));
        }
        let name: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
        let mut dialog = app.dialog().file().set_file_name(&name);
        if let Ok(downloads) = app.path().download_dir() {
            dialog = dialog.set_directory(downloads);
        }
        let picked = dialog.blocking_save_file().and_then(|p| p.into_path().ok());
        *place = picked;
        Ok(json!({ "chosen": place.is_some() }))
    }

    /// Put a file where the person chose, or else in the Downloads folder
    /// for them to send on.
    #[tauri::command(async)]
    pub fn save_file(app: tauri::AppHandle, chosen: tauri::State<'_, Chosen>, name: String, data: String, plain: Option<bool>) -> Res {
        let _ = plain; // On a computer the file is the person's to look after.
        let bytes = topdrawer_core::crypto::b64_decode(&data).ok_or("The file could not be made.")?;
        if let Some(path) = chosen.0.lock().ok().and_then(|mut c| c.take()) {
            // The save window has already asked about replacing a file.
            std::fs::write(&path, &bytes).map_err(|e| format!("The file could not be saved there: {e}."))?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let place = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
            return Ok(json!({ "name": name, "place": place }));
        }
        let downloads = app.path().download_dir().map_err(|e| e.to_string())?;
        let dir = downloads.clone();
        #[cfg(debug_assertions)]
        let dir = std::env::var_os("TOPDRAWER_OUT").map_or(dir, Into::into);
        let place = if dir == downloads { "your Downloads folder".to_string() } else { dir.display().to_string() };
        // Only a plain file name, whatever was asked for.
        let name: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
        let (stem, extension) = name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).ok_or("The file could not be made.")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for n in 1..1000 {
            let path = dir.join(if n == 1 { name.clone() } else { format!("{stem}-{n}.{extension}") });
            // Never over an existing file.
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    use std::io::Write;
                    file.write_all(&bytes).map_err(|e| e.to_string())?;
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    return Ok(json!({ "name": name, "place": place }));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("The file could not be saved in {}: {e}.", dir.display())),
            }
        }
        Err("The file could not be saved.".into())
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
    let builder = tauri::Builder::default();
    #[cfg(not(target_os = "android"))]
    let builder = {
        // Development builds pointed at scratch directories may run side by
        // side, as two devices on one computer.
        let alone = !cfg!(debug_assertions) || std::env::var_os("TOPDRAWER_DIR").is_none();
        let builder = if alone {
            builder.plugin(tauri_plugin_single_instance::init(|app, args, from| device::started_again(app, args, from)))
        } else {
            builder
        };
        builder.plugin(tauri_plugin_notification::init()).plugin(tauri_plugin_dialog::init())
    };
    builder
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
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("files")
                .setup(|_app, _api| {
                    #[cfg(target_os = "android")]
                    {
                        let handle = _api.register_android_plugin("dev.topdrawer.app", "FilesPlugin")?;
                        _app.manage(device::Files(handle));
                    }
                    Ok(())
                })
                .build(),
        )
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("reminders")
                .setup(|_app, _api| {
                    #[cfg(target_os = "android")]
                    {
                        let handle = _api.register_android_plugin("dev.topdrawer.app", "RemindersPlugin")?;
                        _app.manage(device::Reminders(handle));
                    }
                    Ok(())
                })
                .build(),
        )
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("look")
                .setup(|_app, _api| {
                    #[cfg(target_os = "android")]
                    {
                        let handle = _api.register_android_plugin("dev.topdrawer.app", "LookPlugin")?;
                        _app.manage(device::Look(handle));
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
            #[cfg(not(target_os = "android"))]
            app.manage(device::launched());
            #[cfg(not(target_os = "android"))]
            app.manage(device::Chosen(Mutex::new(None)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            call,
            device::platform,
            device::device_setup,
            device::device_unlock,
            device::save_file,
            device::choose_place,
            device::take_file,
            device::set_reminders,
            device::reminders_allowed,
            device::set_bars,
            device::notify
        ])
        .run(tauri::generate_context!())
        .expect("error while running Top Drawer");
}
