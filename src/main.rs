//! nim-claude entry point: boots the tokio runtime, starts the proxy server
//! in the background, then hands control to the eframe GUI.

// Release builds must open the GUI only — no console window next to it on
// Windows (the GUI's Logs tab is where output goes). Debug builds keep the
// console so `cargo run` diagnostics stay visible.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod icon_data;
mod integrations;
mod logging;
mod proxy;

use std::sync::Arc;

use eframe::egui;

use crate::logging::LogBuffer;
use crate::proxy::state::{AppState, ServerStatus};

fn main() {
    let logs = Arc::new(LogBuffer::new(logging::LOG_BUFFER_CAPACITY));
    if let Err(error) = logging::init(Arc::clone(&logs)) {
        eprintln!("logging setup failed: {error}");
    }

    let settings = config::config_path()
        .and_then(|path| match config::load(&path) {
            Ok(settings) => Some(settings),
            Err(error) => {
                log::warn!("ignoring unreadable config file: {error}");
                None
            }
        })
        .unwrap_or_default();

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("failed to start async runtime: {error}");
            std::process::exit(1);
        }
    };

    let state = AppState::new(settings.clone());
    spawn_proxy_server(runtime.handle(), Arc::clone(&state), settings.port);
    spawn_startup_check(runtime.handle(), Arc::clone(&state), settings.clone());

    let gui_result = run_gui(Arc::clone(&state), logs, runtime.handle().clone());
    if let Err(error) = gui_result {
        eprintln!("GUI failed: {error}");
        std::process::exit(1);
    }
}

/// Start the axum proxy inside the shared runtime; failures surface in the
/// GUI status and logs instead of aborting the app.
fn spawn_proxy_server(runtime: &tokio::runtime::Handle, state: Arc<AppState>, port: u16) {
    runtime.spawn(async move {
        if let Err(error) = proxy::server::run(state.clone(), port).await {
            log::error!("proxy server stopped: {error}");
            state.set_status(ServerStatus::Failed {
                message: error.to_string(),
            });
        }
    });
}

/// With a complete saved configuration, verify the configured model at
/// startup and report reachability plus throughput to the Logs tab.
fn spawn_startup_check(
    runtime: &tokio::runtime::Handle,
    state: Arc<AppState>,
    settings: config::ProxySettings,
) {
    if !settings.is_complete() {
        log::info!("startup check skipped: configuration is incomplete");
        return;
    }
    runtime.spawn(async move {
        // The probe is a real NIM call, so it waits in the RPM queue too.
        state.limiter.acquire().await;
        let target = crate::proxy::nim::NimTarget {
            base_url: settings.base_url.clone(),
            api_key: settings.api_key.clone(),
        };
        let model = settings.model.clone();
        match crate::proxy::nim::http_client() {
            Ok(client) => match crate::proxy::nim::speed_probe(&client, &target, &model).await {
                Ok(tok_per_sec) => {
                    log::info!(
                        "startup check: model '{model}' reachable (~{tok_per_sec:.1} tok/s)"
                    );
                }
                Err(error) => {
                    log::warn!("startup check failed for model '{model}': {error}");
                }
            },
            Err(error) => {
                log::warn!("startup check failed: {error}");
            }
        }
    });
}

/// Decode the generated pixel data into egui's icon format.
///
/// The 128x128 square ships as generated source (see `icon_data`), so no
/// image decoder is pulled in just for the window icon. A malformed array
/// is a build-time bug, not a runtime case, so the size math cannot fail.
fn window_icon() -> egui::IconData {
    egui::IconData {
        width: icon_data::ICON_WIDTH,
        height: icon_data::ICON_HEIGHT,
        rgba: icon_data::ICON_RGBA.to_vec(),
    }
}

/// Build and run the eframe window on the current thread.
fn run_gui(
    state: Arc<AppState>,
    logs: Arc<LogBuffer>,
    runtime: tokio::runtime::Handle,
) -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([860.0, 560.0])
            .with_title("nim-claude")
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "nim-claude",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(app::NimClaudeApp::new(state, logs, Some(runtime)))
                as Box<dyn eframe::App>)
        }),
    )
}
