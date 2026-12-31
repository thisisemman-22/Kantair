//! LAN IP detection, QR code SVG generation, and mDNS service discovery.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use kantair_protocol::{PairingUri, MDNS_SERVICE_TYPE};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use qrcode::render::svg;
use qrcode::QrCode;
use serde::{Deserialize, Serialize};

/// Best-effort detection of the active LAN IPv4 address.
pub fn detect_lan_ipv4() -> IpAddr {
    if let Ok(ip) = local_ip_address::local_ip() {
        if ip.is_ipv4() && !ip.is_loopback() {
            return ip;
        }
    }
    // UDP connect does not transmit packets; it asks the OS routing table for the outbound interface.
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                if !addr.ip().is_loopback() {
                    return addr.ip();
                }
            }
        }
    }
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

/// Render a high-contrast SVG QR code for a `PairingUri` (`#0B0D14` on `#FFFFFF`).
pub fn render_pairing_qr_svg(uri: &PairingUri) -> Result<String, String> {
    let encoded = uri.to_uri();
    let code = QrCode::new(encoded.as_bytes()).map_err(|e| format!("qr encode failed: {e}"))?;
    let svg_xml = code
        .render::<svg::Color<'_>>()
        .min_dimensions(220, 220)
        .dark_color(svg::Color("#0b0d14"))
        .light_color(svg::Color("#ffffff"))
        .quiet_zone(true)
        .build();
    Ok(svg_xml)
}

/// Summary of a Kantair Host discovered on the local network via mDNS.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredHost {
    pub fullname: String,
    pub name: String,
    pub ip: String,
    pub control_port: u16,
    pub audio_port: u16,
    pub pin_required: bool,
}

/// Advertises a Kantair Host over mDNS (`_kantair._udp.local.`).
pub struct MdnsAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsAdvertiser {
    pub fn start(
        display_name: &str,
        ip: IpAddr,
        control_port: u16,
        audio_port: u16,
        pin_required: bool,
    ) -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| format!("mdns daemon failed: {e}"))?;
        let host_label = display_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect::<String>();
        let host_label = if host_label.is_empty() {
            "kantair-host".to_string()
        } else {
            host_label
        };
        let host_name = format!("{host_label}.local.");

        let mut props = HashMap::new();
        props.insert("ver".to_string(), env!("CARGO_PKG_VERSION").to_string());
        props.insert(
            "pin".to_string(),
            if pin_required { "1" } else { "0" }.to_string(),
        );
        props.insert("audio_port".to_string(), audio_port.to_string());
        props.insert("ctrl_port".to_string(), control_port.to_string());

        let service_info = ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            display_name,
            &host_name,
            ip,
            control_port,
            props,
        )
        .map_err(|e| format!("mdns service info failed: {e}"))?;

        let fullname = service_info.get_fullname().to_string();
        daemon
            .register(service_info)
            .map_err(|e| format!("mdns register failed: {e}"))?;

        Ok(Self { daemon, fullname })
    }
}

impl Drop for MdnsAdvertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

/// Background mDNS browser tracking live Kantair Hosts on the LAN.
pub struct MdnsBrowser {
    hosts: Arc<Mutex<Vec<DiscoveredHost>>>,
    running: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MdnsBrowser {
    pub fn start() -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| format!("mdns browser daemon failed: {e}"))?;
        let receiver = daemon
            .browse(MDNS_SERVICE_TYPE)
            .map_err(|e| format!("mdns browse failed: {e}"))?;

        let hosts: Arc<Mutex<Vec<DiscoveredHost>>> = Arc::new(Mutex::new(Vec::new()));
        let hosts_ref = Arc::clone(&hosts);
        let running = Arc::new(AtomicBool::new(true));
        let running_ref = Arc::clone(&running);

        let handle = thread::Builder::new()
            .name("kantair-mdns-browser".to_string())
            .spawn(move || {
                while running_ref.load(Ordering::Relaxed) {
                    match receiver.recv_timeout(std::time::Duration::from_millis(250)) {
                        Ok(ServiceEvent::ServiceResolved(info)) => {
                            let ip = info
                                .get_addresses_v4()
                                .into_iter()
                                .next()
                                .map(|a| a.to_string())
                                .unwrap_or_default();
                            if ip.is_empty() {
                                continue;
                            }
                            let control_port = info
                                .get_property_val_str("ctrl_port")
                                .and_then(|v| v.parse::<u16>().ok())
                                .unwrap_or(info.get_port());
                            let audio_port = info
                                .get_property_val_str("audio_port")
                                .and_then(|v| v.parse::<u16>().ok())
                                .unwrap_or(kantair_protocol::DEFAULT_AUDIO_PORT);
                            let pin_required = info
                                .get_property_val_str("pin")
                                .map(|v| v == "1")
                                .unwrap_or(false);
                            let fullname = info.get_fullname().to_string();
                            let name = fullname
                                .strip_suffix(&format!(".{MDNS_SERVICE_TYPE}"))
                                .unwrap_or(&fullname)
                                .to_string();

                            let entry = DiscoveredHost {
                                fullname: fullname.clone(),
                                name,
                                ip,
                                control_port,
                                audio_port,
                                pin_required,
                            };

                            if let Ok(mut list) = hosts_ref.lock() {
                                list.retain(|h| h.fullname != fullname);
                                list.push(entry);
                            }
                        }
                        Ok(ServiceEvent::ServiceRemoved(_ty, fullname)) => {
                            if let Ok(mut list) = hosts_ref.lock() {
                                list.retain(|h| h.fullname != fullname);
                            }
                        }
                        Ok(_) | Err(mdns_sd::RecvTimeoutError::Timeout) => {}
                        Err(mdns_sd::RecvTimeoutError::Disconnected) => break,
                    }
                }
                let _ = daemon.shutdown();
            })
            .map_err(|e| format!("failed to spawn mdns browser thread: {e}"))?;

        Ok(Self {
            hosts,
            running,
            handle: Some(handle),
        })
    }

    pub fn list(&self) -> Vec<DiscoveredHost> {
        self.hosts.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl Drop for MdnsBrowser {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_pairing_qr_svg() {
        let uri = PairingUri::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)), 47810, Some("1234".into()));
        let svg = render_pairing_qr_svg(&uri).unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));
        assert!(svg.contains("#0b0d14"));
    }
}
