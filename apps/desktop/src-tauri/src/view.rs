//! IPC view types: the engine snapshot as the frontend receives it. Timestamps are f64
//! milliseconds (JavaScript numbers); the QR code is sent as a module matrix so the pairing
//! secret never reaches the web content as text.

use openlink_core::engine::{
    ConnectionStatus, DiscoveryStatus, ListenerStatus, PairingFailure, PairingNotice,
    PairingSnapshot, Snapshot, TrustNotice,
};
use serde::Serialize;

#[allow(clippy::cast_precision_loss)]
fn ms(value: u64) -> f64 {
    value as f64
}

/// Engine availability.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EngineStatus {
    /// Loading the identity and binding the listener.
    Starting,
    /// Running; `view` is current.
    Running,
    /// The engine could not start; no connections are possible.
    Failed {
        /// What went wrong, for the user.
        title: String,
        /// How to fix it.
        detail: String,
    },
}

/// Everything the UI shows about connectivity.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct EngineView {
    /// Availability.
    pub status: EngineStatus,
    /// Snapshot revision.
    #[specta(type = u32)]
    pub revision: f64,
    /// This PC.
    pub local: LocalView,
    /// Listener.
    pub listener: ListenerView,
    /// mDNS.
    pub discovery: DiscoveryView,
    /// Trusted devices.
    pub devices: Vec<DeviceView>,
    /// Pairing window.
    pub pairing: PairingView,
    /// Trust-store warning.
    pub trust_notice: Option<TrustNoticeView>,
}

/// This PC.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct LocalView {
    /// Device ID.
    pub device_id: String,
    /// Name.
    pub name: String,
    /// LAN addresses.
    pub addresses: Vec<String>,
}

/// Listener state.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ListenerView {
    /// Binding.
    Starting,
    /// Accepting connections.
    Listening {
        /// Port.
        port: u16,
        /// The default port was busy.
        fallback: bool,
    },
    /// Failed.
    Failed {
        /// OS error.
        message: String,
    },
}

/// mDNS state.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DiscoveryView {
    /// Off.
    Disabled,
    /// Announcing.
    Advertising,
    /// Failed.
    Failed {
        /// Error.
        message: String,
    },
}

/// Connection state of a device.
#[derive(Debug, Clone, Copy, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionView {
    /// Session established.
    Connected,
    /// Hello exchange in progress.
    Connecting,
    /// Not connected.
    Disconnected,
    /// Disconnected by the user on this PC.
    DisconnectedByUser,
}

/// Device description.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct DeviceInfoView {
    /// Model.
    pub model: String,
    /// Manufacturer.
    pub manufacturer: Option<String>,
    /// OS version.
    pub os_version: Option<String>,
    /// API level.
    pub api_level: Option<u32>,
    /// From the current session.
    pub live: bool,
}

/// Battery.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct BatteryView {
    /// 0-100.
    pub level: u8,
    /// Charging.
    pub charging: bool,
    /// Power source.
    pub plugged: String,
    /// Received at.
    #[specta(type = u32)]
    pub updated_ms: f64,
}

/// A trusted device.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct DeviceView {
    /// Device ID.
    pub id: String,
    /// Shown name.
    pub display_name: String,
    /// Name reported by the device.
    pub reported_name: String,
    /// Local name, if set.
    pub local_name: Option<String>,
    /// Kind.
    pub kind: String,
    /// Platform.
    pub platform: String,
    /// Paired at.
    #[specta(type = u32)]
    pub paired_at_ms: f64,
    /// Last connected.
    #[specta(type = Option<u32>)]
    pub last_seen_ms: Option<f64>,
    /// Connection.
    pub connection: ConnectionView,
    /// Connected since.
    #[specta(type = Option<u32>)]
    pub connected_since_ms: Option<f64>,
    /// Ever connected after pairing.
    pub connected_once: bool,
    /// Description.
    pub info: Option<DeviceInfoView>,
    /// Battery, only while connected.
    pub battery: Option<BatteryView>,
    /// Remote address.
    pub address: Option<String>,
    /// Feature permissions granted on this PC.
    pub permissions: crate::features_view::PermissionsView,
}

/// QR module matrix, row-major, `1` dark.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct QrView {
    /// Modules per side.
    pub size: u32,
    /// `size * size` characters of `0`/`1`.
    pub modules: String,
}

/// Pairing window state.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PairingView {
    /// No window.
    Closed,
    /// Showing a code.
    Open {
        /// The code.
        qr: QrView,
        /// Addresses in the code.
        addresses: Vec<String>,
        /// Expiry.
        #[specta(type = u32)]
        expires_at_ms: f64,
        /// Notice.
        notice: Option<String>,
    },
    /// A phone is waiting for the user's decision.
    AwaitingDecision {
        /// Must accompany the decision.
        #[specta(type = u32)]
        request_id: f64,
        /// Phone name.
        phone_name: String,
        /// Phone platform.
        platform: String,
        /// Verification code.
        sas: String,
        /// Decision deadline.
        #[specta(type = u32)]
        deadline_ms: f64,
    },
    /// Paired.
    Succeeded {
        /// Device ID.
        device_id: String,
        /// Name.
        name: String,
    },
    /// The code expired.
    Expired,
    /// Pairing failed.
    Failed {
        /// Reason key.
        reason: String,
    },
}

/// Trust-store warning.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrustNoticeView {
    /// The store was damaged and moved aside.
    Recovered {
        /// Where the damaged file is.
        backup: String,
    },
    /// A removal is not saved yet.
    RemovalNotSaved,
}

fn qr(payload: &str) -> QrView {
    match qrcode::QrCode::with_error_correction_level(payload.as_bytes(), qrcode::EcLevel::M) {
        Ok(code) => {
            let size = u32::try_from(code.width()).unwrap_or(0);
            let modules = code
                .to_colors()
                .iter()
                .map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' })
                .collect();
            QrView { size, modules }
        }
        Err(_) => QrView {
            size: 0,
            modules: String::new(),
        },
    }
}

fn notice(n: PairingNotice) -> String {
    match n {
        PairingNotice::InvalidAttempt => "invalid_attempt",
        PairingNotice::Rejected => "rejected",
        PairingNotice::PhoneLeft => "phone_left",
        PairingNotice::TimedOut => "timed_out",
    }
    .to_owned()
}

/// Converts an engine snapshot.
pub fn from_snapshot(snapshot: &Snapshot) -> EngineView {
    let pairing = match &snapshot.pairing {
        PairingSnapshot::Closed => PairingView::Closed,
        PairingSnapshot::Open {
            qr_payload,
            addresses,
            expires_at_ms,
            notice: n,
        } => PairingView::Open {
            qr: qr(qr_payload),
            addresses: addresses.iter().map(ToString::to_string).collect(),
            expires_at_ms: ms(*expires_at_ms),
            notice: n.map(notice),
        },
        PairingSnapshot::AwaitingDecision {
            request_id,
            phone_name,
            platform,
            sas,
            decision_deadline_ms,
        } => PairingView::AwaitingDecision {
            request_id: ms(*request_id),
            phone_name: phone_name.clone(),
            platform: platform.clone(),
            sas: sas.clone(),
            deadline_ms: ms(*decision_deadline_ms),
        },
        PairingSnapshot::Succeeded { device_id, name } => PairingView::Succeeded {
            device_id: device_id.clone(),
            name: name.clone(),
        },
        PairingSnapshot::Expired => PairingView::Expired,
        PairingSnapshot::Failed { reason } => PairingView::Failed {
            reason: match reason {
                PairingFailure::TrustNotSaved => "trust_not_saved".to_owned(),
            },
        },
    };
    EngineView {
        status: EngineStatus::Running,
        revision: ms(snapshot.revision),
        local: LocalView {
            device_id: snapshot.local.device_id.clone(),
            name: snapshot.local.name.clone(),
            addresses: snapshot
                .local
                .addresses
                .iter()
                .map(ToString::to_string)
                .collect(),
        },
        listener: match &snapshot.listener {
            ListenerStatus::Starting => ListenerView::Starting,
            ListenerStatus::Listening { port, fallback } => ListenerView::Listening {
                port: *port,
                fallback: *fallback,
            },
            ListenerStatus::Failed { message } => ListenerView::Failed {
                message: message.clone(),
            },
        },
        discovery: match &snapshot.discovery {
            DiscoveryStatus::Disabled => DiscoveryView::Disabled,
            DiscoveryStatus::Advertising => DiscoveryView::Advertising,
            DiscoveryStatus::Failed { message } => DiscoveryView::Failed {
                message: message.clone(),
            },
        },
        devices: snapshot
            .devices
            .iter()
            .map(|d| DeviceView {
                id: d.id.clone(),
                display_name: d.display_name.clone(),
                reported_name: d.reported_name.clone(),
                local_name: d.local_name.clone(),
                kind: d.kind.clone(),
                platform: d.platform.clone(),
                paired_at_ms: ms(d.paired_at_ms),
                last_seen_ms: d.last_seen_ms.map(ms),
                connection: match d.connection {
                    ConnectionStatus::Connected { .. } => ConnectionView::Connected,
                    ConnectionStatus::Connecting => ConnectionView::Connecting,
                    ConnectionStatus::Disconnected => ConnectionView::Disconnected,
                    ConnectionStatus::DisconnectedByUser => ConnectionView::DisconnectedByUser,
                },
                connected_since_ms: match d.connection {
                    ConnectionStatus::Connected { since_ms } => Some(ms(since_ms)),
                    _ => None,
                },
                connected_once: d.connected_once,
                info: d.info.as_ref().map(|i| DeviceInfoView {
                    model: i.model.clone(),
                    manufacturer: i.manufacturer.clone(),
                    os_version: i.os_version.clone(),
                    api_level: i.api_level,
                    live: i.live,
                }),
                battery: d.battery.map(|b| BatteryView {
                    level: b.level,
                    charging: b.charging,
                    plugged: b.plugged.to_owned(),
                    updated_ms: ms(b.updated_ms),
                }),
                address: d.address.map(|a| a.ip().to_string()),
                permissions: d.permissions.into(),
            })
            .collect(),
        pairing,
        trust_notice: snapshot.trust_notice.as_ref().map(|n| match n {
            TrustNotice::Recovered { backup } => TrustNoticeView::Recovered {
                backup: backup.display().to_string(),
            },
            TrustNotice::RemovalNotSaved => TrustNoticeView::RemovalNotSaved,
        }),
    }
}

/// The view before the engine runs, or after it failed.
pub fn placeholder(status: EngineStatus, name: String) -> EngineView {
    EngineView {
        status,
        revision: 0.0,
        local: LocalView {
            device_id: String::new(),
            name,
            addresses: Vec::new(),
        },
        listener: ListenerView::Starting,
        discovery: DiscoveryView::Disabled,
        devices: Vec::new(),
        pairing: PairingView::Closed,
        trust_notice: None,
    }
}
