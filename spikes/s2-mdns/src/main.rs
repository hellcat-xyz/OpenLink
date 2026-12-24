//! M2.1 spike S2: `mdns-sd` next to the Windows mDNS responder, compared with Windows' own
//! DNS-SD API (`DnsServiceRegister`/`DnsServiceBrowse`, served by the `dnscache` service).
//!
//! Every subcommand prints timestamped lines on stdout. Synthetic data only: the instance name is
//! `openlink-<8 hex>` and the TXT records are `v=1` and a random `id`, as in specification §10.

use std::time::{Duration, Instant};

use anyhow::Context;
use clap::{Parser, Subcommand};
use mdns_sd::{DaemonEvent, DaemonStatus, IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};

const SERVICE: &str = "_openlink._tcp.local.";

#[derive(Parser)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show which sockets and interfaces mdns-sd uses.
    Status {
        /// Restrict to these interface names (repeatable). Default: all.
        #[arg(long)]
        interface: Vec<String>,
    },
    /// Advertise one OpenLink service with mdns-sd, then unregister and shut down.
    Advertise {
        #[arg(long, default_value_t = 47000)]
        port: u16,
        #[arg(long, default_value_t = 20)]
        seconds: u64,
        #[arg(long)]
        interface: Vec<String>,
        /// Exit without unregistering (simulates a crash).
        #[arg(long)]
        no_cleanup: bool,
    },
    /// Browse for OpenLink services with mdns-sd.
    Browse {
        #[arg(long, default_value_t = 20)]
        seconds: u64,
        #[arg(long)]
        interface: Vec<String>,
        /// Disable every interface (multicast unavailable).
        #[arg(long)]
        no_interfaces: bool,
    },
    /// Advertise through Windows' DNS-SD API (dnscache service).
    #[cfg(windows)]
    WinAdvertise {
        #[arg(long, default_value_t = 47001)]
        port: u16,
        #[arg(long, default_value_t = 20)]
        seconds: u64,
        /// Host name to register instead of `<computer name>.local`.
        #[arg(long)]
        host: Option<String>,
        /// IPv4 address to register with the instance.
        #[arg(long)]
        ip4: Option<std::net::Ipv4Addr>,
    },
    /// Browse and resolve through Windows' DNS-SD API (dnscache service).
    #[cfg(windows)]
    WinBrowse {
        #[arg(long, default_value_t = 15)]
        seconds: u64,
    },
}

fn main() -> anyhow::Result<()> {
    let started = Instant::now();
    let log = move |msg: String| println!("[{:>7.3}s] {msg}", started.elapsed().as_secs_f64());
    match Args::parse().command {
        Command::Status { interface } => {
            let daemon = daemon(&interface, false)?;
            std::thread::sleep(Duration::from_millis(500));
            print_status(&daemon, &log)?;
            shutdown(&daemon, &log)?;
        }
        Command::Advertise {
            port,
            seconds,
            interface,
            no_cleanup,
        } => advertise(port, seconds, &interface, no_cleanup, &log)?,
        Command::Browse {
            seconds,
            interface,
            no_interfaces,
        } => browse(seconds, &interface, no_interfaces, &log)?,
        #[cfg(windows)]
        Command::WinAdvertise {
            port,
            seconds,
            host,
            ip4,
        } => win::advertise(port, seconds, host, ip4, &log)?,
        #[cfg(windows)]
        Command::WinBrowse { seconds } => win::browse(seconds, &log)?,
    }
    Ok(())
}

fn daemon(interfaces: &[String], none: bool) -> anyhow::Result<ServiceDaemon> {
    let daemon = ServiceDaemon::new().context("mdns-sd daemon")?;
    if none || !interfaces.is_empty() {
        daemon.disable_interface(IfKind::All)?;
    }
    for name in interfaces {
        daemon.enable_interface(IfKind::Name(name.clone()))?;
    }
    Ok(daemon)
}

fn print_status(daemon: &ServiceDaemon, log: &impl Fn(String)) -> anyhow::Result<()> {
    match daemon.status()?.recv_timeout(Duration::from_secs(2))? {
        DaemonStatus::Running(state) => {
            for (family, socket) in [("ipv4", state.ipv4_socket()), ("ipv6", state.ipv6_socket())] {
                log(format!(
                    "socket {family}: bound={} error={:?}",
                    socket.is_bound(),
                    socket.bind_error()
                ));
            }
            for intf in state.enabled_intfs() {
                let fmt = |m: Option<&mdns_sd::Membership>| {
                    m.map(|m| {
                        format!(
                            "joined={} addrs={:?} error={:?}",
                            m.is_joined(),
                            m.addrs(),
                            m.join_error()
                        )
                    })
                    .unwrap_or_else(|| "-".into())
                };
                log(format!(
                    "interface {:?} index={} v4[{}] v6[{}]",
                    intf.name(),
                    intf.index(),
                    fmt(intf.ipv4()),
                    fmt(intf.ipv6())
                ));
            }
        }
        other => log(format!("daemon status {other:?}")),
    }
    Ok(())
}

fn shutdown(daemon: &ServiceDaemon, log: &impl Fn(String)) -> anyhow::Result<()> {
    let status = daemon.shutdown()?.recv_timeout(Duration::from_secs(3))?;
    log(format!("daemon shutdown: {status:?}"));
    Ok(())
}

fn random_id() -> String {
    // Synthetic stand-in for a device ID; not security relevant.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!(
        "{:016x}{:016x}",
        nanos as u64,
        std::process::id() as u64 * 0x9E37_79B9
    )
}

fn advertise(
    port: u16,
    seconds: u64,
    interfaces: &[String],
    no_cleanup: bool,
    log: &impl Fn(String),
) -> anyhow::Result<()> {
    let daemon = daemon(interfaces, false)?;
    let monitor = daemon.monitor()?;
    let id = random_id();
    let instance = format!("openlink-{}", &id[..8]);
    let host = format!("{instance}.local.");
    let info = ServiceInfo::new(
        SERVICE,
        &instance,
        &host,
        (),
        port,
        &[("v", "1"), ("id", id.as_str())][..],
    )?
    .enable_addr_auto();
    let fullname = info.get_fullname().to_string();
    daemon.register(info)?;
    log(format!("registered {fullname} port {port}"));
    std::thread::sleep(Duration::from_millis(300));
    print_status(&daemon, log)?;
    let until = Instant::now() + Duration::from_secs(seconds);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match monitor.recv_timeout(left) {
            Ok(DaemonEvent::Announce(name, addrs)) => log(format!("announce {name} on {addrs}")),
            Ok(DaemonEvent::Respond(name)) => log(format!("responded to a query for {name}")),
            Ok(DaemonEvent::Error(e)) => log(format!("daemon error {e}")),
            Ok(other) => log(format!("daemon event {other:?}")),
            Err(_) => break,
        }
    }
    if no_cleanup {
        log("exiting without unregister (simulated crash)".into());
        std::process::exit(0);
    }
    let status = daemon
        .unregister(&fullname)?
        .recv_timeout(Duration::from_secs(3))?;
    log(format!("unregister: {status:?}"));
    shutdown(&daemon, log)
}

fn browse(
    seconds: u64,
    interfaces: &[String],
    no_interfaces: bool,
    log: &impl Fn(String),
) -> anyhow::Result<()> {
    let daemon = daemon(interfaces, no_interfaces)?;
    let events = daemon.browse(SERVICE)?;
    let until = Instant::now() + Duration::from_secs(seconds);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match events.recv_timeout(left) {
            Ok(ServiceEvent::ServiceFound(_, name)) => log(format!("found {name}")),
            Ok(ServiceEvent::ServiceResolved(service)) => log(format!(
                "resolved {} host={} port={} addrs={:?} txt v={:?} id={:?}",
                service.get_fullname(),
                service.get_hostname(),
                service.get_port(),
                service.get_addresses(),
                service.get_property_val_str("v"),
                service
                    .get_property_val_str("id")
                    .map(|id| &id[..8.min(id.len())]),
            )),
            Ok(ServiceEvent::ServiceRemoved(_, name)) => log(format!("removed {name}")),
            Ok(other) => log(format!("event {other:?}")),
            Err(_) => break,
        }
    }
    log("browse finished".into());
    let _ = daemon.stop_browse(SERVICE);
    shutdown(&daemon, log)
}

#[cfg(windows)]
mod win {
    //! Windows DNS-SD (windns.h). All calls follow the documented request/callback contract;
    //! callbacks only copy data out and signal a channel.

    use std::ffi::c_void;
    use std::sync::mpsc;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::DNS_REQUEST_PENDING;
    use windows_sys::Win32::NetworkManagement::Dns::{
        DNS_QUERY_REQUEST_VERSION1, DNS_RECORDW, DNS_SERVICE_BROWSE_REQUEST,
        DNS_SERVICE_BROWSE_REQUEST_0, DNS_SERVICE_CANCEL, DNS_SERVICE_INSTANCE,
        DNS_SERVICE_REGISTER_REQUEST, DNS_SERVICE_RESOLVE_REQUEST, DNS_TYPE_PTR, DnsFree,
        DnsFreeRecordList, DnsServiceBrowse, DnsServiceBrowseCancel, DnsServiceConstructInstance,
        DnsServiceDeRegister, DnsServiceFreeInstance, DnsServiceRegister, DnsServiceResolve,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// # Safety
    /// `p` must be null or point to a NUL-terminated UTF-16 string.
    unsafe fn from_wide(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut len = 0;
        // SAFETY: the caller guarantees a NUL terminator.
        while unsafe { *p.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: `len` elements were just read.
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
    }

    /// # Safety
    /// `instance` must be a valid instance returned by the API.
    unsafe fn describe(instance: *const DNS_SERVICE_INSTANCE) -> String {
        // SAFETY: valid per the caller.
        let i = unsafe { &*instance };
        let ip4 = if i.ip4Address.is_null() {
            None
        } else {
            // SAFETY: non-null pointer to an IP4_ADDRESS in network byte order.
            Some(std::net::Ipv4Addr::from(u32::from_be(unsafe {
                *i.ip4Address
            })))
        };
        let mut props = Vec::new();
        for k in 0..i.dwPropertyCount as usize {
            // SAFETY: `keys`/`values` have `dwPropertyCount` entries.
            let (key, value) = unsafe { (from_wide(*i.keys.add(k)), from_wide(*i.values.add(k))) };
            let value = if key == "id" {
                value.chars().take(8).collect()
            } else {
                value
            };
            props.push(format!("{key}={value}"));
        }
        // SAFETY: strings owned by the instance.
        let (name, host) = unsafe { (from_wide(i.pszInstanceName), from_wide(i.pszHostName)) };
        format!(
            "{name} host={host} port={} ip4={ip4:?} if={} txt={props:?}",
            i.wPort, i.dwInterfaceIndex
        )
    }

    type Tx = mpsc::Sender<String>;

    unsafe extern "system" fn on_register(
        status: u32,
        ctx: *const c_void,
        instance: *const DNS_SERVICE_INSTANCE,
    ) {
        // SAFETY: `ctx` is the `Tx` passed in the request and outlives it.
        let tx = unsafe { &*(ctx as *const Tx) };
        let _ = tx.send(format!("register callback status={status}"));
        if !instance.is_null() {
            // SAFETY: the API hands us ownership of the instance.
            unsafe { DnsServiceFreeInstance(instance as *mut _) };
        }
    }

    pub fn advertise(
        port: u16,
        seconds: u64,
        host: Option<String>,
        ip4: Option<std::net::Ipv4Addr>,
        log: &impl Fn(String),
    ) -> anyhow::Result<()> {
        let id = super::random_id();
        let instance = format!("openlink-{}._openlink._tcp.local", &id[..8]);
        let host = host.unwrap_or_else(|| format!("{}.local", hostname()));
        let (name_w, host_w) = (wide(&instance), wide(&host));
        let (k_v, v_v, k_id, v_id) = (wide("v"), wide("1"), wide("id"), wide(&id));
        let keys = [k_v.as_ptr(), k_id.as_ptr()];
        let values = [v_v.as_ptr(), v_id.as_ptr()];
        // IP4_ADDRESS is in network byte order. Without it, dnscache answers with the host's own
        // addresses, but only for its own host name.
        let ip4_raw = ip4.map(|a| u32::from_ne_bytes(a.octets()));
        let ip4_ptr = ip4_raw
            .as_ref()
            .map_or(std::ptr::null(), |a| a as *const u32);
        // SAFETY: all pointers are valid for the duration of the call; the API copies them.
        let svc = unsafe {
            DnsServiceConstructInstance(
                name_w.as_ptr(),
                host_w.as_ptr(),
                ip4_ptr,
                std::ptr::null(),
                port,
                0,
                0,
                2,
                keys.as_ptr(),
                values.as_ptr(),
            )
        };
        anyhow::ensure!(!svc.is_null(), "DnsServiceConstructInstance failed");
        let (tx, rx) = mpsc::channel::<String>();
        let tx = Box::new(tx);
        let request = DNS_SERVICE_REGISTER_REQUEST {
            Version: DNS_QUERY_REQUEST_VERSION1,
            InterfaceIndex: 0,
            pServiceInstance: svc,
            pRegisterCompletionCallback: Some(on_register),
            pQueryContext: &*tx as *const Tx as *mut c_void,
            hCredentials: std::ptr::null_mut(),
            unicastEnabled: 0,
        };
        // SAFETY: request and context outlive the registration (deregistered below).
        let status = unsafe { DnsServiceRegister(&request, std::ptr::null_mut()) };
        log(format!(
            "DnsServiceRegister {instance} port {port} -> {status} (pending={})",
            status == DNS_REQUEST_PENDING as u32
        ));
        if let Ok(msg) = rx.recv_timeout(Duration::from_secs(5)) {
            log(msg);
        }
        std::thread::sleep(Duration::from_secs(seconds));
        // SAFETY: same request as registered.
        let status = unsafe { DnsServiceDeRegister(&request, std::ptr::null_mut()) };
        log(format!("DnsServiceDeRegister -> {status}"));
        if let Ok(msg) = rx.recv_timeout(Duration::from_secs(5)) {
            log(msg);
        }
        // SAFETY: we own `svc`.
        unsafe { DnsServiceFreeInstance(svc) };
        Ok(())
    }

    unsafe extern "system" fn on_browse(
        status: u32,
        ctx: *const c_void,
        records: *const DNS_RECORDW,
    ) {
        // SAFETY: `ctx` is the `Tx` passed in the request.
        let tx = unsafe { &*(ctx as *const Tx) };
        let mut r = records;
        while !r.is_null() {
            // SAFETY: linked list owned by the API until freed below.
            let rec = unsafe { &*r };
            if rec.wType == DNS_TYPE_PTR {
                // SAFETY: PTR records carry a PTR payload.
                let target = unsafe { from_wide(rec.Data.PTR.pNameHost) };
                let _ = tx.send(format!(
                    "browse status={status} ptr {target} ttl={}",
                    rec.dwTtl
                ));
            }
            r = rec.pNext;
        }
        if !records.is_null() {
            // SAFETY: freeing the list the API allocated.
            unsafe { DnsFree(records as *const c_void, DnsFreeRecordList) };
        }
    }

    unsafe extern "system" fn on_resolve(
        status: u32,
        ctx: *const c_void,
        instance: *const DNS_SERVICE_INSTANCE,
    ) {
        // SAFETY: `ctx` is the `Tx` passed in the request.
        let tx = unsafe { &*(ctx as *const Tx) };
        let text = if instance.is_null() {
            format!("resolve status={status} (no instance)")
        } else {
            // SAFETY: valid instance from the API; freed right after.
            let text = format!("resolve status={status} {}", unsafe { describe(instance) });
            unsafe { DnsServiceFreeInstance(instance as *mut _) };
            text
        };
        let _ = tx.send(text);
    }

    pub fn browse(seconds: u64, log: &impl Fn(String)) -> anyhow::Result<()> {
        let (tx, rx) = mpsc::channel::<String>();
        let tx = Box::new(tx);
        let query = wide("_openlink._tcp.local");
        let request = DNS_SERVICE_BROWSE_REQUEST {
            Version: DNS_QUERY_REQUEST_VERSION1,
            InterfaceIndex: 0,
            QueryName: query.as_ptr(),
            Anonymous: DNS_SERVICE_BROWSE_REQUEST_0 {
                pBrowseCallback: Some(on_browse),
            },
            pQueryContext: &*tx as *const Tx as *mut c_void,
        };
        // SAFETY: zeroed cancel handle is the documented initial state.
        let mut cancel: DNS_SERVICE_CANCEL = unsafe { std::mem::zeroed() };
        // SAFETY: request, query and context outlive the browse (cancelled below).
        let status = unsafe { DnsServiceBrowse(&request, &mut cancel) };
        log(format!(
            "DnsServiceBrowse -> {status} (pending={})",
            status == DNS_REQUEST_PENDING
        ));
        let until = std::time::Instant::now() + Duration::from_secs(seconds);
        let mut resolving = Vec::new();
        while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
            let Ok(msg) = rx.recv_timeout(left) else {
                break;
            };
            log(msg.clone());
            if let Some(target) = msg.split(" ptr ").nth(1).and_then(|t| t.split(' ').next()) {
                let name = wide(target);
                let req = Box::new(DNS_SERVICE_RESOLVE_REQUEST {
                    Version: DNS_QUERY_REQUEST_VERSION1,
                    InterfaceIndex: 0,
                    QueryName: name.as_ptr() as *mut u16,
                    pResolveCompletionCallback: Some(on_resolve),
                    pQueryContext: &*tx as *const Tx as *mut c_void,
                });
                // SAFETY: zeroed cancel handle; request kept alive in `resolving`.
                let mut rc: DNS_SERVICE_CANCEL = unsafe { std::mem::zeroed() };
                let s = unsafe { DnsServiceResolve(&*req, &mut rc) };
                log(format!("DnsServiceResolve {target} -> {s}"));
                resolving.push((name, req, rc));
            }
        }
        // SAFETY: cancelling the browse started above.
        let status = unsafe { DnsServiceBrowseCancel(&cancel) };
        log(format!("DnsServiceBrowseCancel -> {status}"));
        std::thread::sleep(Duration::from_millis(300));
        drop(resolving);
        Ok(())
    }

    fn hostname() -> String {
        std::env::var("COMPUTERNAME")
            .unwrap_or_else(|_| "openlink-pc".into())
            .to_lowercase()
    }
}
