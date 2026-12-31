use kantair_core::CoreInfo;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MicInfo {
    version: String,
    sample_rate_hz: u32,
    frame_samples_5ms: usize,
    default_audio_port: u16,
    mdns_service_type: String,
}

#[tauri::command]
fn get_mic_info() -> MicInfo {
    let core = CoreInfo::current();
    MicInfo {
        version: core.version,
        sample_rate_hz: core.sample_rate_hz,
        frame_samples_5ms: core.frame_samples_5ms,
        default_audio_port: core.default_audio_port,
        mdns_service_type: core.mdns_service_type,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![get_mic_info])
        .run(tauri::generate_context!())
        .expect("error while running Kantair Mic");
}
