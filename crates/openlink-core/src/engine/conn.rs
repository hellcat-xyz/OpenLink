//! Accept loop, connection limits and supervision of trusted sessions.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_util::task::TaskTracker;

use super::state::{Conn, Shared};
use super::{DiscoveryStatus, ListenerStatus};
use crate::protocol::GoodbyeReason;
use crate::session::{self, Role, SessionConfig, SessionEvent, SessionState};
use crate::transport::tls::ConnKind;

/// Connections that have not completed TLS and `hello` (specification §6.3).
const MAX_HANDSHAKING: usize = 8;
/// All connections, including handshaking ones.
const MAX_TOTAL: usize = 16;
/// Pairing-only connections, counted separately.
const MAX_PAIRING: usize = 4;
/// File-transfer data connections, counted separately (specification §11.7.3).
const MAX_FILE: usize = 8;
/// Screen video connections; one stream exists at a time, the second slot covers a replacement.
const MAX_SCREEN: usize = 2;
/// Interval of file-transfer deadlines and progress publication (4 Hz keeps the UI cheap).
const FILES_TICK: Duration = Duration::from_millis(250);
/// How often LAN addresses are re-read for the UI and QR codes.
const ADDRESS_REFRESH: Duration = Duration::from_secs(30);
/// Interval of feature timeouts and expiry.
const FEATURE_TICK: Duration = Duration::from_secs(1);

/// Decrements a counter when dropped.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn try_take(counter: &Arc<AtomicUsize>, max: usize) -> Option<Self> {
        counter
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < max).then_some(n + 1)
            })
            .ok()
            .map(|_| Self(Arc::clone(counter)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Counters {
    total: Arc<AtomicUsize>,
    handshaking: Arc<AtomicUsize>,
    pairing: Arc<AtomicUsize>,
    file: Arc<AtomicUsize>,
    screen: Arc<AtomicUsize>,
    gallery: Arc<AtomicUsize>,
    webcam: Arc<AtomicUsize>,
}

/// Starts the accept loop and, when listening succeeded, the mDNS advertiser.
pub(super) fn start(
    shared: Arc<Shared>,
    listener: Result<(TcpListener, bool), std::io::Error>,
    advertise: bool,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let (listener, fallback) = match listener {
            Ok(pair) => pair,
            Err(error) => {
                tracing::error!(%error, "cannot listen");
                shared.set_listener(ListenerStatus::Failed {
                    message: error.to_string(),
                });
                shared.cancel.cancelled().await;
                return;
            }
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        shared.set_listener(ListenerStatus::Listening { port, fallback });
        tracing::info!(port, fallback, "listening");

        let advertiser = if advertise {
            let fp = shared.fingerprint;
            match tokio::task::spawn_blocking(move || {
                crate::discovery::Advertiser::start(&fp, port)
            })
            .await
            {
                Ok(Ok(advertiser)) => {
                    shared.set_discovery(DiscoveryStatus::Advertising);
                    Some(advertiser)
                }
                Ok(Err(error)) => {
                    tracing::warn!(%error, "mDNS unavailable");
                    shared.set_discovery(DiscoveryStatus::Failed {
                        message: error.to_string(),
                    });
                    None
                }
                Err(error) => {
                    shared.set_discovery(DiscoveryStatus::Failed {
                        message: error.to_string(),
                    });
                    None
                }
            }
        } else {
            None
        };

        let tracker = TaskTracker::new();
        let counters = Counters::default();
        let mut refresh = tokio::time::interval(ADDRESS_REFRESH);
        refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Feature timeouts (dismissal results, clipboard answers, expiry): one cheap check per
        // second under the state lock; nothing is sent unless something is due.
        let mut features = tokio::time::interval(FEATURE_TICK);
        features.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut files = tokio::time::interval(FILES_TICK);
        files.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = shared.cancel.cancelled() => break,
                _ = refresh.tick() => shared.refresh_addresses(),
                _ = features.tick() => shared.feature_tick(),
                _ = files.tick() => shared.files_tick(),
                accepted = listener.accept() => match accepted {
                    Ok((tcp, peer)) => {
                        let Some(total) = Slot::try_take(&counters.total, MAX_TOTAL) else {
                            tracing::debug!("connection limit reached; closing");
                            continue;
                        };
                        let Some(handshaking) = Slot::try_take(&counters.handshaking, MAX_HANDSHAKING) else {
                            tracing::debug!("handshake limit reached; closing");
                            continue;
                        };
                        let _ = tcp.set_nodelay(true);
                        let shared = Arc::clone(&shared);
                        let pairing = Arc::clone(&counters.pairing);
                        let file = Arc::clone(&counters.file);
                        let screen = Arc::clone(&counters.screen);
                        let gallery = Arc::clone(&counters.gallery);
                        let webcam = Arc::clone(&counters.webcam);
                        tracker.spawn(async move {
                            handle(shared, tcp, peer, [pairing, file, screen, gallery, webcam], handshaking).await;
                            drop(total);
                        });
                    }
                    Err(error) => {
                        tracing::warn!(%error, "accept failed");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                },
            }
        }
        drop(listener);
        tracker.close();
        tracker.wait().await;
        if let Some(advertiser) = advertiser {
            let _ = tokio::task::spawn_blocking(move || advertiser.stop()).await;
        }
    })
}

async fn handle(
    shared: Arc<Shared>,
    tcp: TcpStream,
    peer: SocketAddr,
    [pairing, file, screen, gallery, webcam]: [Arc<AtomicUsize>; 5],
    handshaking: Slot,
) {
    let accepted = tokio::select! {
        result = shared.tls.accept(tcp) => result,
        () = shared.cancel.cancelled() => return,
    };
    let (stream, fingerprint, kind) = match accepted {
        Ok(accepted) => accepted,
        Err(error) => {
            tracing::debug!(%peer, %error, "connection rejected");
            return;
        }
    };
    match kind {
        ConnKind::Pairing => {
            drop(handshaking);
            let Some(_pairing) = Slot::try_take(&pairing, MAX_PAIRING) else {
                return;
            };
            tracing::info!(%peer, device = %fingerprint, "pairing connection");
            super::pairing::serve(shared, stream, fingerprint).await;
        }
        ConnKind::Trusted => serve_trusted(shared, stream, fingerprint, peer, handshaking).await,
        ConnKind::File => {
            drop(handshaking);
            let Some(_file) = Slot::try_take(&file, MAX_FILE) else {
                return;
            };
            super::state::file_ops::serve_data(shared, stream, fingerprint).await;
        }
        ConnKind::Gallery => {
            drop(handshaking);
            let Some(_gallery) = Slot::try_take(&gallery, 2) else {
                return;
            };
            super::state::gallery_ops::serve(shared, stream, fingerprint).await;
        }
        ConnKind::Webcam => {
            drop(handshaking);
            let Some(_webcam) = Slot::try_take(&webcam, 2) else {
                return;
            };
            super::state::webcam_ops::serve(shared, stream, fingerprint).await;
        }
        ConnKind::Screen => {
            drop(handshaking);
            let Some(_screen) = Slot::try_take(&screen, MAX_SCREEN) else {
                return;
            };
            super::state::screen_ops::serve_video(shared, stream, fingerprint).await;
        }
    }
}

async fn serve_trusted(
    shared: Arc<Shared>,
    stream: crate::transport::tls::ServerStream,
    fingerprint: crate::identity::Fingerprint,
    peer: SocketAddr,
    handshaking: Slot,
) {
    let mut config = SessionConfig::new(Role::Server, shared.session_hello.clone());
    config.timing = shared.timing.session;
    // The unpair hook revokes inside the session task (§9). The generation is known once the
    // connection is registered, which happens before this task awaits anything.
    let generation_cell = Arc::new(std::sync::OnceLock::new());
    let hook: session::UnpairHook = {
        let shared = Arc::clone(&shared);
        let cell = Arc::clone(&generation_cell);
        Arc::new(move || shared.peer_unpaired(&fingerprint, cell.get().copied()))
    };
    let (mut handle, task) = session::spawn_with_hook(stream, config, Some(hook));
    let conn_id = shared.next_id();
    let conn = Conn {
        id: conn_id,
        commands: handle.commands.clone(),
        cancel: handle.cancel.clone(),
        address: peer,
        established_ms: None,
    };
    // Registration re-checks trust under the same lock as revocation (§9.2).
    let generation = match shared.register(fingerprint, conn) {
        Ok((generation, Some(old))) => {
            old.close(GoodbyeReason::Replaced);
            generation
        }
        Ok((generation, None)) => generation,
        Err(conn) => {
            let _ = generation_cell.set(u64::MAX);
            tracing::info!(device = %fingerprint, "revoked during handshake");
            conn.close(GoodbyeReason::Unpaired);
            let _ = task.await;
            return;
        }
    };
    let _ = generation_cell.set(generation);
    tracing::info!(%peer, device = %fingerprint, "trusted connection");
    let cancel = shared.cancel.clone();
    let mut handshaking = Some(handshaking);
    let mut events_open = true;
    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                handle.cancel.cancel();
                break;
            }
            changed = handle.state.changed() => {
                if changed.is_err() {
                    break;
                }
                let state = handle.state.borrow_and_update().clone();
                match state {
                    SessionState::AwaitingHello => {}
                    SessionState::Established { peer } => {
                        handshaking.take();
                        shared.established(&fingerprint, conn_id, &peer);
                    }
                    SessionState::Closed { reason } => {
                        tracing::info!(device = %fingerprint, ?reason, "session closed");
                        break;
                    }
                }
            }
            changed = handle.peer_unpaired.changed() => {
                if changed.is_err() {
                    break;
                }
                if *handle.peer_unpaired.borrow_and_update() {
                    shared.peer_unpaired(&fingerprint, Some(generation));
                }
            }
            changed = handle.dropped_feature_events.changed() => {
                if changed.is_err() {
                    break;
                }
                handle.dropped_feature_events.borrow_and_update();
                shared.feature_overflow(&fingerprint, conn_id);
            }
            event = handle.events.recv(), if events_open => match event {
                Some(SessionEvent::Received(message)) => shared.received(&fingerprint, conn_id, message),
                Some(_) => {}
                None => events_open = false,
            },
        }
    }
    drop(handshaking);
    let _ = task.await;
    // The flag is set before the session processes any later frame, so an `unpair` followed by
    // `goodbye` is seen here even if `Closed` won the race in the loop above.
    if *handle.peer_unpaired.borrow() {
        shared.peer_unpaired(&fingerprint, Some(generation));
    }
    shared.unregister(&fingerprint, conn_id);
}
