use std::sync::Arc;

use kantair_core::audio::{list_output_devices as core_list_output_devices, AudioDeviceInfo};
use kantair_core::engine::{HostEngine, HostSnapshot, HostStartConfig};
use kantair_core::net::detect_lan_ipv4;
use kantair_protocol::{CodecKind, JitterPreset, DEFAULT_AUDIO_PORT, DEFAULT_CONTROL_PORT};
use tauri::{AppHandle, Manager, State};

struct HostState {
    engine: Arc<HostEngine>,
}

fn parse_codec(codec: &str) -> Result<CodecKind, String> {
    match codec.trim().to_ascii_lowercase().as_str() {
        "pcm" | "pcm16" => Ok(CodecKind::Pcm16),
        "opus" => Ok(CodecKind::Opus),
        other => Err(format!("unsupported codec: {other}")),
    }
}

#[tauri::command]
fn get_host_snapshot(state: State<'_, HostState>) -> HostSnapshot {
    state.engine.snapshot()
}

#[tauri::command]
fn retry_host_start(state: State<'_, HostState>) -> Result<(), String> {
    state.engine.stop();
    state.engine.start(HostStartConfig::default())
}

#[tauri::command]
fn list_output_devices() -> Vec<AudioDeviceInfo> {
    core_list_output_devices()
}

#[tauri::command]
fn set_output_device(state: State<'_, HostState>, device_id: Option<String>) -> Result<(), String> {
    let target = device_id.filter(|id| !id.trim().is_empty());
    state.engine.set_output_device(target)
}

#[tauri::command]
fn set_codec(state: State<'_, HostState>, codec: String) -> Result<(), String> {
    state.engine.set_codec(parse_codec(&codec)?);
    Ok(())
}

#[tauri::command]
fn set_jitter_preset(state: State<'_, HostState>, preset: String) -> Result<(), String> {
    let parsed = match preset.trim().to_ascii_lowercase().as_str() {
        "ultralow" | "ultra-low" | "ultra_low" => JitterPreset::UltraLow,
        "balanced" => JitterPreset::Balanced,
        "partywifi" | "party-wifi" | "party_wifi" => JitterPreset::PartyWifi,
        other => return Err(format!("unsupported jitter preset: {other}")),
    };
    state.engine.set_jitter_preset(parsed);
    Ok(())
}

#[tauri::command]
fn set_room_pin(
    state: State<'_, HostState>,
    enabled: bool,
    pin: Option<String>,
) -> Result<Option<String>, String> {
    if !enabled {
        return state.engine.set_room_pin(None);
    }
    let chosen = match pin.filter(|p| !p.trim().is_empty()) {
        Some(p) => p,
        None => {
            // Generate a simple pseudo-random 4-digit PIN from system clock nanos.
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(4829);
            format!("{:04}", (nanos % 9000) + 1000)
        }
    };
    state.engine.set_room_pin(Some(chosen))
}

#[tauri::command]
fn set_channel_params(
    state: State<'_, HostState>,
    client_id: u8,
    volume: f32,
    muted: bool,
    gate_threshold_db: f32,
) -> Result<(), String> {
    state
        .engine
        .set_channel_params(client_id, volume, muted, gate_threshold_db)
}

#[tauri::command]
fn kick_client(state: State<'_, HostState>, client_id: u8) -> Result<(), String> {
    state.engine.kick_client(client_id);
    Ok(())
}

#[tauri::command]
fn set_master_params(
    state: State<'_, HostState>,
    master_gain: f32,
    reverb_wet: f32,
    muted: bool,
) -> Result<(), String> {
    state.engine.set_master_params(master_gain, reverb_wet, muted);
    Ok(())
}

#[tauri::command]
fn set_echo_cancel(state: State<'_, HostState>, enabled: bool) -> Result<(), String> {
    state.engine.set_echo_cancel(enabled);
    Ok(())
}

fn shutdown_host(app: &AppHandle) {
    if let Some(state) = app.try_state::<HostState>() {
        state.engine.stop();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let lan_ip = detect_lan_ipv4();
    let engine = Arc::new(HostEngine::new(lan_ip, DEFAULT_CONTROL_PORT, DEFAULT_AUDIO_PORT));
    let _ = engine.start(HostStartConfig::default());

    tauri::Builder::default()
        .manage(HostState { engine })
        .invoke_handler(tauri::generate_handler![
            get_host_snapshot,
            retry_host_start,
            list_output_devices,
            set_output_device,
            set_codec,
            set_jitter_preset,
            set_room_pin,
            set_channel_params,
            kick_client,
            set_master_params,
            set_echo_cancel
        ])
        .build(tauri::generate_context!())
        .expect("error while building Kantair Host")
        .run(|app_handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                shutdown_host(app_handle);
            }
        });
}
