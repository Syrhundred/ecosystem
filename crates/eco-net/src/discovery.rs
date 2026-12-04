//! mDNS / DNS-SD: анонс своего сервиса и поиск других устройств.
//!
//! Имя экземпляра — DeviceId (уникально и стабильно). TXT содержит только
//! публичные данные (см. `docs/protocol.md`, раздел Discovery).
//!
//! `mdns-sd` работает в собственном потоке и отдаёт события через блокирующий
//! канал, поэтому их читает отдельный OS-поток.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use eco_protocol::constants::{txt, MDNS_SERVICE_TYPE, PROTOCOL_VERSION};
use eco_protocol::{DeviceId, Platform};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::error::Result;
use crate::events::{DiscoveredPeer, NodeEvent};
use crate::node::Inner;

pub(crate) struct Discovery {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Discovery {
    pub fn start(inner: Arc<Inner>, port: u16) -> Result<Self> {
        let daemon = ServiceDaemon::new()?;
        let id = inner.identity.device_id.to_string();
        // Значение TXT-записи ограничено 255 байтами; имя берём с запасом.
        let name: String = inner.local_device.name.chars().take(63).collect();
        let fingerprint = inner.identity.fingerprint();
        let version = PROTOCOL_VERSION.to_string();
        let properties = [
            (txt::DEVICE_ID, id.as_str()),
            (txt::NAME, name.as_str()),
            (txt::PLATFORM, inner.local_device.platform.as_str()),
            (txt::PROTOCOL_VERSION, version.as_str()),
            (txt::KEY_FINGERPRINT, fingerprint.as_str()),
        ];

        // Пустой IP + enable_addr_auto: адреса всех интерфейсов, и они
        // обновляются при смене сети (Wi-Fi ↔ Ethernet, новый DHCP-адрес).
        let info = ServiceInfo::new(MDNS_SERVICE_TYPE, &id, &format!("{id}.local."), "", port, &properties[..])?
            .enable_addr_auto();
        let fullname = info.get_fullname().to_owned();
        daemon.register(info)?;

        let events = daemon.browse(MDNS_SERVICE_TYPE)?;
        let runtime = tokio::runtime::Handle::current();
        std::thread::Builder::new()
            .name("eco-mdns".into())
            .spawn(move || {
                let _guard = runtime.enter(); // для tokio::spawn внутри maybe_auto_connect
                while let Ok(event) = events.recv() {
                    handle_event(&inner, event);
                }
            })?;

        log::info!("mDNS: advertising {fullname} on port {port}");
        Ok(Self { daemon, fullname })
    }

    pub fn stop(self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

fn handle_event(inner: &Arc<Inner>, event: ServiceEvent) {
    match event {
        ServiceEvent::ServiceResolved(svc) => {
            let Some(device_id) = svc.get_property_val_str(txt::DEVICE_ID).and_then(|s| s.parse::<DeviceId>().ok())
            else {
                return;
            };
            if device_id == inner.identity.device_id {
                return; // это мы сами
            }
            let fingerprint = svc.get_property_val_str(txt::KEY_FINGERPRINT).unwrap_or_default().to_owned();

            // IPv4 вперёд; link-local IPv6 без scope id подключить нельзя — пропускаем.
            let mut addrs: Vec<SocketAddr> = svc
                .addresses
                .iter()
                .map(|a| a.to_ip_addr())
                .filter(|ip| match ip {
                    IpAddr::V4(_) => true,
                    IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) != 0xfe80,
                })
                .map(|ip| SocketAddr::new(ip, svc.port))
                .collect();
            addrs.sort_by_key(|a| !a.is_ipv4());

            let peer = DiscoveredPeer {
                device_id: device_id.clone(),
                name: svc.get_property_val_str(txt::NAME).unwrap_or("unknown").to_owned(),
                platform: svc
                    .get_property_val_str(txt::PLATFORM)
                    .and_then(|p| serde_json::from_value::<Platform>(p.into()).ok()),
                protocol_version: svc.get_property_val_str(txt::PROTOCOL_VERSION).and_then(|v| v.parse().ok()),
                paired: inner.trust.has_fingerprint(&fingerprint),
                fingerprint,
                addrs,
            };
            log::debug!("mDNS: resolved {} ({}) at {:?}", peer.name, peer.device_id, peer.addrs);

            let is_new = inner.discovered.lock().unwrap().insert(device_id, peer.clone()).is_none();
            inner.maybe_auto_connect(&peer);
            if is_new {
                let _ = inner.events.blocking_send(NodeEvent::PeerDiscovered(peer));
            }
        }
        ServiceEvent::ServiceRemoved(_, fullname) => {
            let Some(device_id) = fullname.split('.').next().and_then(|s| s.parse::<DeviceId>().ok()) else {
                return;
            };
            if inner.discovered.lock().unwrap().remove(&device_id).is_some() {
                let _ = inner.events.blocking_send(NodeEvent::PeerLost { device_id });
            }
        }
        _ => {}
    }
}
