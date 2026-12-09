// Transport spike: the Rust side only forwards two calls to the Kotlin plugin
// (gen/android/app/src/main/java/dev/topdrawer/spike/SpikePlugin.kt).

#[cfg(target_os = "android")]
struct Spike(tauri::plugin::PluginHandle<tauri::Wry>);

#[cfg(target_os = "android")]
async fn call(
    spike: tauri::State<'_, Spike>,
    command: &str,
) -> Result<serde_json::Value, String> {
    spike
        .0
        .run_mobile_plugin_async::<serde_json::Value>(command, serde_json::json!({}))
        .await
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn received(spike: tauri::State<'_, Spike>) -> Result<serde_json::Value, String> {
    call(spike, "received").await
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn share_test_file(spike: tauri::State<'_, Spike>) -> Result<serde_json::Value, String> {
    call(spike, "shareTestFile").await
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn received() -> Result<serde_json::Value, String> {
    Ok(serde_json::json!({ "items": [] }))
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn share_test_file() -> Result<serde_json::Value, String> {
    Err("sharing is only implemented on Android".into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("spike")
                .setup(|_app, _api| {
                    #[cfg(target_os = "android")]
                    {
                        use tauri::Manager;
                        let handle =
                            _api.register_android_plugin("dev.topdrawer.spike", "SpikePlugin")?;
                        _app.manage(Spike(handle));
                    }
                    Ok(())
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![received, share_test_file])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
