//! Runs the `openlink-core` engine inside the Tauri process and bridges its snapshots to the UI.
//!
//! The engine publishes on a `watch` channel; one bridge task converts each new snapshot and
//! emits it as the `engine` event. A slow web view only delays that task, never the engine.
//! Without a window nothing is serialized or emitted; a new window reads the stored views.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use openlink_core::engine::{Engine, EngineConfig};
use openlink_core::identity::{Identity, IdentityError};
use tauri::{AppHandle, Emitter, Manager};

use crate::keystore::CredentialManagerKeyStore;
use crate::view::{self, EngineStatus, EngineView};

/// Event carrying an [`EngineView`] after every engine change.
pub const ENGINE_EVENT: &str = "engine";

/// The engine and the latest views.
pub struct Backend {
    engine: tokio::sync::RwLock<Option<Engine>>,
    view: Mutex<EngineView>,
    features: Mutex<crate::features_view::FeaturesView>,
    files: Mutex<crate::files::FilesView>,
    bridge: std::sync::OnceLock<std::sync::Arc<crate::feature_bridge::Bridge>>,
}

impl Backend {
    /// A backend whose engine has not started yet.
    pub fn new(name: String) -> Self {
        Self {
            engine: tokio::sync::RwLock::new(None),
            view: Mutex::new(view::placeholder(EngineStatus::Starting, name)),
            features: Mutex::new(crate::features_view::FeaturesView {
                revision: 0.0,
                devices: Vec::new(),
                clipboard: Vec::new(),
            }),
            files: Mutex::new(crate::files::FilesView::empty()),
            bridge: std::sync::OnceLock::new(),
        }
    }

    /// The latest file-transfer view.
    pub fn files(&self) -> crate::files::FilesView {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Stores and publishes a file-transfer view.
    pub fn set_files(&self, app: &AppHandle, view: crate::files::FilesView) {
        *self.files.lock().unwrap_or_else(PoisonError::into_inner) = view.clone();
        if crate::window::exists(app) {
            let _ = app.emit(crate::files::FILES_EVENT, view);
        }
    }

    /// The latest feature view.
    pub fn features(&self) -> crate::features_view::FeaturesView {
        self.features
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Stores and publishes a feature view.
    pub fn set_features(&self, app: &AppHandle, view: crate::features_view::FeaturesView) {
        *self.features.lock().unwrap_or_else(PoisonError::into_inner) = view.clone();
        if crate::window::exists(app) {
            let _ = app.emit(crate::feature_bridge::FEATURES_EVENT, view);
        }
    }

    /// The Windows clipboard bridge, once the engine runs.
    pub fn bridge(&self) -> Option<std::sync::Arc<crate::feature_bridge::Bridge>> {
        self.bridge.get().cloned()
    }

    /// Applies the clipboard history preferences to the engine.
    pub async fn configure_history(&self, settings: &crate::settings::Settings) {
        let config = openlink_core::features::clipboard::HistoryConfig {
            enabled: settings.clipboard_history,
            limit: settings.clipboard_history_limit as usize,
            ..openlink_core::features::clipboard::HistoryConfig::default()
        };
        let _ = self
            .with_engine(async |engine| {
                engine.configure_clipboard_history(config);
                Ok(())
            })
            .await;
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
        if crate::window::exists(app) {
            let _ = app.emit(ENGINE_EVENT, view);
        }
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
        let features = engine.subscribe_features();
        let files = engine.subscribe_files();
        let screen = engine.subscribe_screen();
        let webcam = engine.subscribe_webcam();
        if let Some(dir) = crate::files::download_dir(&app) {
            engine.set_download_dir(dir);
        }
        *backend.engine.write().await = Some(engine);
        if let Some(state) = app.try_state::<crate::AppState>() {
            backend.configure_history(&state.settings()).await;
        }
        let bridge = crate::feature_bridge::start(&app, &backend, features);
        crate::files::start(&app, files);
        crate::screen::start(&app, screen);
        crate::screen::start_webcam_bridge(&app, webcam);
        let _ = backend.bridge.set(std::sync::Arc::clone(&bridge));
        let mut listening = false;
        loop {
            let current = view::from_snapshot(&snapshots.borrow_and_update());
            // The clipboard listener is registered only while automatic sharing is on.
            let wanted = crate::feature_bridge::wants_listener(&current);
            if wanted != listening {
                if let Some(clipboard) = &bridge.clipboard {
                    clipboard.set_listening(wanted);
                }
                listening = wanted;
            }
            backend.set_view(&app, current);
            if snapshots.changed().await.is_err() {
                break;
            }
        }
    });
}
