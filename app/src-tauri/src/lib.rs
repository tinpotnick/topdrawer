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

    /// Put the app away, as the back button does from the first screen.
    /// It is not closed: it is there again when it is next opened.
    #[tauri::command(async)]
    pub fn leave(look: tauri::State<'_, Look>) -> Res {
        look.0.run_mobile_plugin::<Json>("leave", json!({})).map_err(|e| e.to_string())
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

    /// Hand one of the app's few known addresses to the phone's browser.
    #[tauri::command(async)]
    pub fn open_link(files: tauri::State<'_, Files>, which: String) -> Res {
        let url = super::link(&which)?;
        files.0.run_mobile_plugin::<Json>("view", json!({ "url": url })).map_err(|e| match e {
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) => r.message.unwrap_or_else(|| "The link could not be opened.".into()),
            other => other.to_string(),
        })?;
        Ok(json!({}))
    }

    /// Ask the phone's browser to open the web address kept in an item.
    /// The window names the item and field; the address comes from the
    /// store, which gives it only if it is plainly a web address.
    #[tauri::command(async)]
    pub fn open_site(app: tauri::State<'_, App>, files: tauri::State<'_, Files>, space: String, item: String, field: String) -> Res {
        let url = super::site(&app, &space, &item, &field)?;
        files.0.run_mobile_plugin::<Json>("view", json!({ "url": url })).map_err(|e| match e {
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) => r.message.unwrap_or_else(|| "The web address could not be opened.".into()),
            other => other.to_string(),
        })?;
        Ok(json!({}))
    }

    /// Hand an attached file to whatever app on the phone shows that kind
    /// of file. The window names the file; its bytes come from the store.
    #[tauri::command(async)]
    pub fn open_attached(app: tauri::State<'_, App>, files: tauri::State<'_, Files>, space: String, item: String, file: String) -> Res {
        let got = super::attached(&app, &space, &item, &file)?;
        let args = json!({ "name": super::plain_name(&got), "mime": got["mime"], "data": got["data"] });
        files.0.run_mobile_plugin::<Json>("open", args).map_err(|e| match e {
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) => r.message.unwrap_or_else(|| "The file could not be opened.".into()),
            other => other.to_string(),
        })?;
        Ok(json!({}))
    }

    /// Nothing to clear on a phone: its plugin removes its own copies.
    pub fn clear_opened(_app: &tauri::AppHandle) {}

    /// The share sheet is where a phone asks where a file should go.
    #[tauri::command]
    pub fn choose_place(_name: String) -> Res {
        Ok(json!({ "chosen": true }))
    }

    // A phone sends and receives files through other apps, not a folder.
    #[tauri::command]
    pub fn arrived() -> Res {
        Ok(json!({ "files": [] }))
    }

    #[tauri::command]
    pub fn take_arrived(_name: String) -> Res {
        Err("Not on a phone.".into())
    }

    #[tauri::command]
    pub fn bin_arrived(_name: String) -> Res {
        Err("Not on a phone.".into())
    }

    #[tauri::command]
    pub fn copy_saved() -> Res {
        Err("Not on a phone.".into())
    }

    #[tauri::command]
    pub fn show_saved() -> Res {
        Err("Not on a phone.".into())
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
        Ok(json!({ "device_lock": false, "share": false, "reminders": false, "notify": true, "files": true, "copy_file": cfg!(target_os = "linux") }))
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

    /// A computer has no back button to put the window away with.
    #[tauri::command]
    pub fn leave() -> Res {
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

    /// The file last saved, so that it can be copied or shown in its folder
    /// without the interface ever being told where it is.
    pub struct Saved(pub Mutex<Option<std::path::PathBuf>>);

    fn remember(app: &tauri::AppHandle, path: &std::path::Path) {
        if let Ok(mut saved) = app.state::<Saved>().0.lock() {
            *saved = Some(path.to_path_buf());
        }
    }

    fn last_saved(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
        let path = app.state::<Saved>().0.lock().ok().and_then(|s| s.clone());
        path.filter(|p| p.is_file()).ok_or_else(|| "That file is no longer where it was saved.".to_string())
    }

    /// Open the file manager with the saved file picked out.
    #[tauri::command(async)]
    pub fn show_saved(app: tauri::AppHandle) -> Res {
        tauri_plugin_opener::reveal_item_in_dir(last_saved(&app)?).map_err(|e| format!("The folder could not be opened: {e}."))?;
        Ok(json!({}))
    }

    /// Hand one of the app's few known addresses to the browser.
    #[tauri::command(async)]
    pub fn open_link(which: String) -> Res {
        tauri_plugin_opener::open_url(super::link(&which)?, None::<&str>).map_err(|e| format!("The link could not be opened: {e}."))?;
        Ok(json!({}))
    }

    /// Ask the browser to open the web address kept in an item. The window
    /// names the item and field; the address comes from the store, which
    /// gives it only if it is plainly a web address.
    #[tauri::command(async)]
    pub fn open_site(app: tauri::State<'_, App>, space: String, item: String, field: String) -> Res {
        let url = super::site(&app, &space, &item, &field)?;
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| format!("The web address could not be opened: {e}."))?;
        Ok(json!({}))
    }

    /// How long an attached file handed to another program is left for it
    /// to read.
    const KEEP_OPENED: std::time::Duration = std::time::Duration::from_secs(10 * 60);

    fn opened_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
        Ok(app.path().app_cache_dir().map_err(|e| e.to_string())?.join("opened"))
    }

    /// Remove the copies of attached files made for other programs.
    pub fn clear_opened(app: &tauri::AppHandle) {
        if let Ok(dir) = opened_dir(app) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Hand an attached file to whatever program shows that kind of file.
    /// The window names the file; its bytes come from the store. The copy
    /// is not locked: it is in a folder only this person can read, and is
    /// removed after ten minutes, when the next one is opened, and when
    /// the app starts.
    #[tauri::command(async)]
    pub fn open_attached(handle: tauri::AppHandle, app: tauri::State<'_, App>, space: String, item: String, file: String) -> Res {
        let got = super::attached(&app, &space, &item, &file)?;
        let bytes = got["data"].as_str().and_then(topdrawer_core::crypto::b64_decode).ok_or("The file could not be opened.")?;
        let fail = |e: std::io::Error| format!("The file could not be opened: {e}.");
        clear_opened(&handle);
        let dir = opened_dir(&handle)?;
        std::fs::create_dir_all(&dir).map_err(fail)?;
        let path = dir.join(super::plain_name(&got));
        {
            use std::io::Write;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
                let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                options.mode(0o600);
            }
            options.open(&path).map_err(fail)?.write_all(&bytes).map_err(fail)?;
        }
        tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| format!("The file could not be opened: {e}."))?;
        std::thread::spawn(move || {
            std::thread::sleep(KEEP_OPENED);
            let _ = std::fs::remove_file(path);
        });
        Ok(json!({}))
    }

    /// Put the saved file on the clipboard, as a file manager does when a
    /// file is copied, so it can be pasted into a message or a folder.
    #[tauri::command(async)]
    pub fn copy_saved(app: tauri::AppHandle) -> Res {
        let path = last_saved(&app)?;
        #[cfg(target_os = "linux")]
        {
            let path = reachable(&app, path);
            let uri = gtk::glib::filename_to_uri(&path, None).map_err(|e| e.to_string())?.to_string();
            app.run_on_main_thread(move || {
                let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
                let targets = [
                    gtk::TargetEntry::new("x-special/gnome-copied-files", gtk::TargetFlags::empty(), 0),
                    gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::empty(), 1),
                ];
                clipboard.set_with_data(&targets, move |_, data, which| {
                    let text = if which == 0 { format!("copy\n{uri}") } else { format!("{uri}\r\n") };
                    data.set(&data.target(), 8, text.as_bytes());
                });
            })
            .map_err(|e| e.to_string())?;
            Ok(json!({}))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = path;
            Err("Copying a file is not built for this kind of computer yet.".into())
        }
    }

    /// A copy of the file where other apps can read it. Many apps on
    /// Linux are sealed off from most folders (Flatpak, Snap) and are given
    /// a file's location, not its contents, when it is pasted; Downloads is
    /// the one folder nearly all of them may read. So an encrypted file
    /// saved anywhere else is copied there first. A file that is not
    /// encrypted (an export) is never copied about: it is handed over from
    /// where the person put it.
    #[cfg(target_os = "linux")]
    fn reachable(app: &tauri::AppHandle, path: std::path::PathBuf) -> std::path::PathBuf {
        let encrypted = path.extension().is_some_and(|e| e == "topdrawer");
        let (Ok(downloads), Some(name)) = (app.path().download_dir(), path.file_name()) else { return path };
        if !encrypted || path.starts_with(&downloads) {
            return path;
        }
        let copy = downloads.join(name);
        match std::fs::copy(&path, &copy) {
            Ok(_) => copy,
            Err(_) => path,
        }
    }

    /// Where files are saved unasked, and where a browser puts what it
    /// downloads.
    fn files_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
        let dir = app.path().download_dir().map_err(|e| e.to_string())?;
        #[cfg(debug_assertions)]
        let dir = std::env::var_os("TOPDRAWER_OUT").map_or(dir, Into::into);
        Ok(dir)
    }

    /// One of our files in that folder, by its plain name.
    fn arrived_path(app: &tauri::AppHandle, name: &str) -> Result<std::path::PathBuf, String> {
        if name.contains(['/', '\\']) || name.starts_with('.') || !name.ends_with(".topdrawer") {
            return Err("That is not a Top Drawer file.".into());
        }
        Ok(files_dir(app)?.join(name))
    }

    /// Top Drawer files in the Downloads folder, newest first: names and
    /// times only. A file downloaded from a message lands there, so the
    /// app can offer to open it without the person hunting for it.
    #[tauri::command(async)]
    pub fn arrived(app: tauri::AppHandle) -> Res {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(files_dir(&app)?).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = entry.metadata() else { continue };
            if !name.ends_with(".topdrawer") || name.starts_with('.') || !meta.is_file() {
                continue;
            }
            let at = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
            files.push((at, name));
        }
        files.sort_by(|a, b| b.cmp(a));
        files.truncate(50);
        Ok(json!({ "files": files.into_iter().map(|(at, name)| json!({ "name": name, "at": at })).collect::<Vec<_>>() }))
    }

    #[tauri::command(async)]
    pub fn take_arrived(app: tauri::AppHandle, name: String) -> Res {
        let bytes = read_small(arrived_path(&app, &name)?).ok_or("That file could not be read.")?;
        Ok(json!({ "data": topdrawer_core::crypto::b64_encode(&bytes) }))
    }

    /// Put a file that has been taken in into the bin.
    #[tauri::command(async)]
    pub fn bin_arrived(app: tauri::AppHandle, name: String) -> Res {
        let path = arrived_path(&app, &name)?;
        #[cfg(target_os = "linux")]
        {
            use gtk::gio::prelude::FileExt;
            gtk::gio::File::for_path(&path).trash(gtk::gio::Cancellable::NONE).map_err(|e| format!("It could not be moved to the bin: {e}."))?;
        }
        #[cfg(not(target_os = "linux"))]
        std::fs::remove_file(&path).map_err(|e| format!("It could not be deleted: {e}."))?;
        Ok(json!({}))
    }

    /// A file dragged onto the window is taken in like one it was opened
    /// with.
    pub fn dropped(app: &tauri::AppHandle, paths: &[std::path::PathBuf]) {
        use tauri::Emitter;
        let Some(file) = paths.first().cloned().and_then(read_small) else { return };
        if let Ok(mut waiting) = app.state::<Launched>().0.lock() {
            *waiting = Some(file);
        }
        let _ = app.emit("inbox", ());
    }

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
            remember(&app, &path);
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
                    remember(&app, &path);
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

/// The only addresses the app will hand to a browser, by name: the window
/// cannot ask for any other. The app itself connects to nothing.
fn link(which: &str) -> Result<&'static str, String> {
    match which {
        "coffee" => Ok("https://buymeacoffee.com/tinpotnick"),
        "project" => Ok("https://github.com/tinpotnick/topdrawer"),
        "guide" => Ok("https://github.com/tinpotnick/topdrawer/blob/main/GUIDE.md"),
        _ => Err("There is no such link.".into()),
    }
}

/// The web address kept in one field of an item, as the store gives it.
fn site(app: &tauri::State<'_, App>, space: &str, item: &str, field: &str) -> Result<String, String> {
    let args = json!({ "space": space, "item": item, "field": field });
    let found = with(app, |shell| shell.call("site", &args, now()))?;
    found["url"].as_str().map(str::to_string).ok_or_else(|| "That is not a web address.".into())
}

/// An attached file, as the store gives it: name, kind and bytes.
fn attached(app: &tauri::State<'_, App>, space: &str, item: &str, file: &str) -> Result<Json, String> {
    let args = json!({ "space": space, "item": item, "file": file });
    with(app, |shell| shell.call("attached", &args, now()))
}

/// The file's name with only plain characters, for a folder on the device.
fn plain_name(got: &Json) -> String {
    let name: String = got["name"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_alphanumeric() || "-_. ()".contains(c) { c } else { '_' })
        .collect();
    let name = name.trim().trim_start_matches('.').to_string();
    if name.is_empty() { "file".to_string() } else { name }
}

/// What the About page says about this copy of the app.
#[tauri::command]
fn about() -> Res {
    Ok(json!({ "version": env!("CARGO_PKG_VERSION") }))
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
                        let handle = _api.register_android_plugin("uk.co.tinpot.topdrawer", "KeystorePlugin")?;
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
                        let handle = _api.register_android_plugin("uk.co.tinpot.topdrawer", "FilesPlugin")?;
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
                        let handle = _api.register_android_plugin("uk.co.tinpot.topdrawer", "RemindersPlugin")?;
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
                        let handle = _api.register_android_plugin("uk.co.tinpot.topdrawer", "LookPlugin")?;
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
            // Copies of attached files made for other programs do not outlive a run.
            device::clear_opened(app.handle());
            #[cfg(not(target_os = "android"))]
            app.manage(device::launched());
            #[cfg(not(target_os = "android"))]
            {
                app.manage(device::Chosen(Mutex::new(None)));
                app.manage(device::Saved(Mutex::new(None)));
                if let Some(window) = app.get_webview_window("main") {
                    let handle = app.handle().clone();
                    window.on_window_event(move |event| {
                        if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                            device::dropped(&handle, paths);
                        }
                    });
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            call,
            device::platform,
            device::device_setup,
            device::device_unlock,
            device::save_file,
            device::choose_place,
            device::arrived,
            device::take_arrived,
            device::bin_arrived,
            device::copy_saved,
            device::show_saved,
            device::open_link,
            device::open_site,
            device::open_attached,
            about,
            device::take_file,
            device::set_reminders,
            device::reminders_allowed,
            device::set_bars,
            device::leave,
            device::notify
        ])
        .run(tauri::generate_context!())
        .expect("error while running Top Drawer");
}
