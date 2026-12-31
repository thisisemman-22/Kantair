use std::sync::Arc;

use kantair_core::engine::{ConnectRequest, MicEngine, MicSnapshot};
use kantair_core::net::{DiscoveredHost, MdnsBrowser};
use kantair_protocol::{CodecKind, PairingUri};
use tauri::State;

struct MicState {
    engine: Arc<MicEngine>,
    browser: Option<Arc<MdnsBrowser>>,
    mdns_warning: Option<String>,
}

fn parse_codec(codec: &str) -> Result<CodecKind, String> {
    match codec.trim().to_ascii_lowercase().as_str() {
        "pcm" | "pcm16" => Ok(CodecKind::Pcm16),
        "opus" => Ok(CodecKind::Opus),
        other => Err(format!("unsupported codec: {other}")),
    }
}

#[tauri::command]
fn get_mic_snapshot(state: State<'_, MicState>) -> MicSnapshot {
    state.engine.snapshot()
}

#[tauri::command]
fn list_discovered_hosts(state: State<'_, MicState>) -> Vec<DiscoveredHost> {
    state
        .browser
        .as_ref()
        .map(|b| b.list())
        .unwrap_or_default()
}

#[tauri::command]
fn get_mdns_warning(state: State<'_, MicState>) -> Option<String> {
    state.mdns_warning.clone()
}

#[tauri::command]
fn connect_host(
    state: State<'_, MicState>,
    host_ip: String,
    control_port: u16,
    client_name: String,
    pin: Option<String>,
    codec: String,
    test_tone: bool,
    auto_reconnect: Option<bool>,
) -> Result<(), String> {
    let codec_kind = parse_codec(&codec)?;
    state.engine.connect(ConnectRequest {
        host_ip,
        control_port,
        client_name,
        pin,
        codec: codec_kind,
        test_tone,
        auto_reconnect: auto_reconnect.unwrap_or(true),
    })
}

#[tauri::command]
fn connect_pairing_uri(
    state: State<'_, MicState>,
    uri: String,
    client_name: String,
    codec: String,
    auto_reconnect: Option<bool>,
) -> Result<(), String> {
    let parsed = PairingUri::parse_uri(&uri).map_err(|e| e.to_string())?;
    let codec_kind = parse_codec(&codec)?;
    state.engine.connect(ConnectRequest {
        host_ip: parsed.host_ip.to_string(),
        control_port: parsed.port,
        client_name,
        pin: parsed.pin,
        codec: codec_kind,
        test_tone: false,
        auto_reconnect: auto_reconnect.unwrap_or(true),
    })
}

#[tauri::command]
fn disconnect_host(state: State<'_, MicState>) -> Result<(), String> {
    state.engine.disconnect();
    Ok(())
}

#[tauri::command]
fn set_mic_muted(state: State<'_, MicState>, muted: bool) {
    state.engine.set_muted(muted);
}

#[tauri::command]
fn set_mic_ptt_mode(state: State<'_, MicState>, ptt_mode: bool) {
    state.engine.set_ptt_mode(ptt_mode);
}

#[tauri::command]
fn set_mic_gain_trim(state: State<'_, MicState>, gain_db: f32) {
    state.engine.set_gain_trim_db(gain_db);
}

#[tauri::command]
fn clear_mic_notice(state: State<'_, MicState>) {
    state.engine.clear_notice();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let engine = Arc::new(MicEngine::new());
    let (browser, mdns_warning) = match MdnsBrowser::start() {
        Ok(b) => (Some(Arc::new(b)), None),
        Err(err) => (
            None,
            Some(format!(
                "Auto-discovery (mDNS) unavailable ({err}). Use Scan QR or manual Host IP."
            )),
        ),
    };

    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());

    builder
        .manage(MicState {
            engine,
            browser,
            mdns_warning,
        })
        .invoke_handler(tauri::generate_handler![
            get_mic_snapshot,
            list_discovered_hosts,
            get_mdns_warning,
            connect_host,
            connect_pairing_uri,
            disconnect_host,
            set_mic_muted,
            set_mic_ptt_mode,
            set_mic_gain_trim,
            clear_mic_notice
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kantair Mic");
}
