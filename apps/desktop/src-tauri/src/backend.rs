//! Runs the `openlink-core` engine inside the Tauri process and bridges its snapshots to the UI.
//!
//! The engine publishes on a `watch` channel; one bridge task converts each new snapshot and
//! emits it as the `engine` event. A slow web view only delays that task, never the engine.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use openlink_core::engine::{Engine, EngineConfig};
use openlink_core::identity::{Identity, IdentityError};
use tauri::{AppHandle, Emitter, Manager};

use crate::keystore::CredentialManagerKeyStore;
use crate::view::{self, EngineStatus, EngineView};

/// Event carrying an [`EngineView`] after every engine change.
pub const ENGINE_EVENT: &str = "engine";

/// The engine and the latest view.
pub struct Backend {
    engine: tokio::sync::RwLock<Option<Engine>>,
    view: Mutex<EngineView>,
}

impl Backend {
    /// A backend whose engine has not started yet.
    pub fn new(name: String) -> Self {
        Self {
            engine: tokio::sync::RwLock::new(None),
            view: Mutex::new(view::placeholder(EngineStatus::Starting, name)),
        }
    }

    /// The latest view.
    pub fn view(&self) -> EngineView {
        self.view
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_view(&self, app: &AppHandle, view: EngineView) {
        *self.view.lock().unwrap_or_else(PoisonError::into_inner) = view.clone();
        crate::tray::update(app, &view);
        let _ = app.emit(ENGINE_EVENT, view);
    }

    /// Runs `f` with the engine, or fails if it is not running.
    pub async fn with_engine<R>(
        &self,
        f: impl AsyncFnOnce(&Engine) -> Result<R, String>,
    ) -> Result<R, String> {
        let guard = self.engine.read().await;
        match guard.as_ref() {
            Some(engine) => f(engine).await,
            None => Err("OpenLink is not ready to connect devices.".to_owned()),
        }
    }

    /// Stops the engine: sessions end with `goodbye`, the mDNS record is withdrawn and pending
    /// trust writes are flushed. Bounded so that Quit always completes.
    pub async fn shutdown(&self) {
        let engine = self.engine.write().await.take();
        if let Some(engine) = engine {
            let _ = tokio::time::timeout(Duration::from_secs(4), engine.shutdown()).await;
        }
    }
}

fn identity_failure(error: &IdentityError) -> EngineStatus {
    match error {
        IdentityError::Storage(_) => EngineStatus::Failed {
            title: "This PC's identity could not be read".into(),
            detail: "Windows Credential Manager did not answer. Sign in to Windows normally and restart OpenLink. A new identity is not created automatically, because that would disconnect every paired phone.".into(),
        },
        IdentityError::Corrupt => EngineStatus::Failed {
            title: "This PC's identity is damaged".into(),
            detail: "The OpenLink key in Windows Credential Manager cannot be used. Remove the credential \"io.github.hellcatxyz.openlink\" in Credential Manager and restart OpenLink; then pair your phones again.".into(),
        },
        IdentityError::Crypto(_) => EngineStatus::Failed {
            title: "This PC's identity could not be created".into(),
            detail: "Restart OpenLink. If this keeps happening, report it with the diagnostic log.".into(),
        },
    }
}

/// Loads the identity, starts the engine and bridges snapshots until the engine stops.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let Some(backend) = app.try_state::<Backend>() else {
            return;
        };
        let name = crate::commands::computer_name();
        let loaded = tokio::task::spawn_blocking(|| {
            let store = CredentialManagerKeyStore::open()?;
            Identity::load_or_create(&store)
        })
        .await;
        let identity = match loaded {
            Ok(Ok((identity, created))) => {
                if created {
                    tracing::info!(fingerprint = %identity.fingerprint(), "created device identity");
                }
                identity
            }
            Ok(Err(error)) => {
                tracing::error!(%error, "identity unavailable");
                backend.set_view(&app, view::placeholder(identity_failure(&error), name));
                return;
            }
            Err(error) => {
                tracing::error!(%error, "identity task failed");
                return;
            }
        };
        let data_dir = match app.path().app_data_dir() {
            Ok(dir) => dir,
            Err(error) => {
                backend.set_view(
                    &app,
                    view::placeholder(
                        EngineStatus::Failed {
                            title: "OpenLink's data folder is unavailable".into(),
                            detail: error.to_string(),
                        },
                        name,
                    ),
                );
                return;
            }
        };
        let config =
            EngineConfig::new(name.clone(), env!("CARGO_PKG_VERSION").to_owned(), data_dir);
        let engine = match Engine::start(config, identity).await {
            Ok(engine) => engine,
            Err(error) => {
                tracing::error!(%error, "engine failed to start");
                backend.set_view(
                    &app,
                    view::placeholder(
                        EngineStatus::Failed {
                            title: "Paired devices could not be loaded".into(),
                            detail: format!("{error}. OpenLink did not change the file; close programs that may lock it and restart OpenLink."),
                        },
                        name,
                    ),
                );
                return;
            }
        };
        let mut snapshots = engine.subscribe();
        *backend.engine.write().await = Some(engine);
        loop {
            let current = view::from_snapshot(&snapshots.borrow_and_update());
            backend.set_view(&app, current);
            if snapshots.changed().await.is_err() {
                break;
            }
        }
    });
}
