//! Developer phone simulator over the production TLS transport: pairs from a QR payload, then
//! keeps a trusted session that reports `device_info` and `battery`. Its identity key is a
//! development key in a file under `target/`; real devices keep keys in Android Keystore.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, bail};
use openlink_core::identity::{Fingerprint, Identity};
use openlink_core::pairing::QrPayload;
use openlink_core::pairing::client::pair;
use openlink_core::protocol::{
    Battery, BoundedString, CAP_BATTERY, CAP_DEVICE_INFO, Capabilities, Capability, DeviceInfo,
    DeviceKind, GoodbyeReason, Hello, Message, PowerSource,
};
use openlink_core::session::{self, Role, SessionCommand, SessionConfig, SessionState};
use openlink_core::transport::tls::{ALPN_TRUSTED, client_config, connect};
use tracing::info;

fn load_identity(path: &Path) -> anyhow::Result<Identity> {
    if let Ok(bytes) = std::fs::read(path) {
        return Identity::from_pkcs8(&bytes).context("damaged development identity");
    }
    let identity = Identity::generate()?;
    let rustls::pki_types::PrivateKeyDer::Pkcs8(key) = identity.private_key() else {
        bail!("unexpected key format");
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, key.secret_pkcs8_der())?;
    Ok(identity)
}

fn hello(name: &str, capabilities: &[&str]) -> anyhow::Result<Hello> {
    Ok(Hello {
        app_version: BoundedString::new(env!("CARGO_PKG_VERSION"))?,
        device_name: BoundedString::new(name)?,
        device_kind: DeviceKind::Phone,
        platform: BoundedString::new("android")?,
        capabilities: Capabilities::new(
            capabilities
                .iter()
                .map(|c| Capability::new(*c))
                .collect::<Result<_, _>>()?,
        )?,
    })
}

/// Pairs with the PC whose QR payload is `qr` (text, or `@file`).
pub async fn run_pair(qr: &str, identity: &Path, name: &str) -> anyhow::Result<()> {
    let text = match qr.strip_prefix('@') {
        Some(file) => std::fs::read_to_string(file)?.trim().to_owned(),
        None => qr.to_owned(),
    };
    let payload = QrPayload::parse(&text)?;
    let identity = load_identity(identity)?;
    let paired = pair(&payload, &identity, hello(name, &[])?, |sas| {
        println!("sas {sas}");
    })
    .await?;
    println!(
        "paired {} {}",
        payload.pc.device_id(),
        paired.pc.device_name.as_str()
    );
    Ok(())
}

/// Options of the trusted session.
pub struct PhoneOptions {
    pub addr: SocketAddr,
    pub pc: String,
    pub name: String,
    pub battery: u8,
    pub charging: bool,
    pub seconds: u64,
    pub unpair: bool,
}

/// Opens a trusted session, reports device info and battery, and holds it for `seconds`.
pub async fn run_session(identity: &Path, options: PhoneOptions) -> anyhow::Result<()> {
    let pc = Fingerprint::from_device_id(&options.pc).context("invalid PC device ID")?;
    let identity = load_identity(identity)?;
    let stream = connect(options.addr, client_config(&identity, pc, ALPN_TRUSTED)?).await?;
    let config = SessionConfig::new(
        Role::Client,
        hello(&options.name, &[CAP_DEVICE_INFO, CAP_BATTERY])?,
    );
    let (mut handle, task) = session::spawn(stream, config);
    handle
        .state
        .wait_for(|s| !matches!(s, SessionState::AwaitingHello))
        .await?;
    if let SessionState::Closed { reason } = &*handle.state.borrow() {
        bail!("session closed: {reason:?}");
    }
    info!("trusted session established");
    let send = |m| handle.commands.send(SessionCommand::Send(m));
    send(Message::DeviceInfo(DeviceInfo {
        model: BoundedString::new("SIM-CLI")?,
        manufacturer: BoundedString::new("OpenLink developer tool")?,
        os_version: BoundedString::new("17")?,
        api_level: Some(37),
    }))
    .await?;
    send(Message::Battery(Battery {
        level: options.battery.min(100),
        charging: options.charging,
        plugged: if options.charging {
            PowerSource::Usb
        } else {
            PowerSource::None
        },
    }))
    .await?;
    if options.unpair {
        send(Message::Unpair).await?;
    }
    let closed = handle
        .state
        .wait_for(|s| matches!(s, SessionState::Closed { .. }));
    if let Ok(result) = tokio::time::timeout(Duration::from_secs(options.seconds), closed).await {
        let state = result.map(|s| s.clone())?;
        println!("closed {state:?}");
    } else {
        handle
            .commands
            .send(SessionCommand::CloseWith(GoodbyeReason::Shutdown))
            .await?;
    }
    let _ = task.await;
    Ok(())
}
