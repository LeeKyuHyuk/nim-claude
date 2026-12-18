//! eframe GUI: Status, Provider, Integrations, and Logs tabs.

use std::sync::{Arc, Mutex};

use eframe::egui;

use crate::config::{self, ProxySettings};
use crate::integrations::{self, IntegrationError, IntegrationPaths};
use crate::logging::LogBuffer;
use crate::proxy::nim::{self, NimTarget};
use crate::proxy::state::{AppState, ServerStatus};

/// The eframe application wiring the GUI tabs to the shared proxy state.
pub struct NimClaudeApp {
    state: Arc<AppState>,
    logs: Arc<LogBuffer>,
    /// Draft edits on the Provider tab; only "Save" applies them.
    draft: DraftSettings,
    active_tab: Tab,
    model_fetch: Arc<Mutex<ModelFetch>>,
    /// API key the last successful model fetch used, to skip refetches.
    fetched_key: Arc<Mutex<String>>,
    /// Result of the latest background provider task, drained each frame.
    task_result: Arc<Mutex<Option<ProviderOutcome>>>,
    fetching: Arc<std::sync::atomic::AtomicBool>,
    saving: Arc<std::sync::atomic::AtomicBool>,
    save_message: Option<(String, bool)>,
    /// Well-known client config locations; `None` when home is undetectable.
    integrations: Option<IntegrationPaths>,
    integration_message: Option<(String, bool)>,
    /// Handle to the running tokio runtime, used to spawn background probes.
    runtime: Option<tokio::runtime::Handle>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Status,
    Provider,
    Integrations,
    Logs,
}

#[derive(Clone)]
struct DraftSettings {
    base_url: String,
    api_key: String,
    model: String,
    port: String,
}

impl DraftSettings {
    fn from_settings(settings: &ProxySettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            api_key: settings.api_key.clone(),
            model: settings.model.clone(),
            port: settings.port.to_string(),
        }
    }

    fn to_settings(&self) -> Result<ProxySettings, String> {
        let port: u16 = self
            .port
            .trim()
            .parse()
            .map_err(|_| format!("'{}' is not a valid port", self.port))?;
        if self.base_url.trim().is_empty() {
            return Err("base URL must not be empty".to_string());
        }
        Ok(ProxySettings {
            base_url: self.base_url.trim().trim_end_matches('/').to_string(),
            api_key: self.api_key.trim().to_string(),
            model: self.model.trim().to_string(),
            port,
        })
    }
}

/// Lifecycle of the model-list fetch shown on the Provider tab.
#[derive(Clone)]
enum ModelFetch {
    /// No key entered yet (or the key changed since the last fetch).
    NotChecked,
    Checking,
    Available(Vec<String>),
    Failed(String),
}

/// Outcome of a background provider task, delivered back to the GUI thread.
enum ProviderOutcome {
    Models {
        key: String,
        models: Vec<String>,
    },
    ModelsFailed {
        key: String,
        error: String,
    },
    Speed {
        settings: ProxySettings,
        tok_per_sec: f64,
    },
    SaveFailed {
        error: String,
    },
}

impl NimClaudeApp {
    pub fn new(
        state: Arc<AppState>,
        logs: Arc<LogBuffer>,
        runtime: Option<tokio::runtime::Handle>,
    ) -> Self {
        let draft = DraftSettings::from_settings(&state.snapshot_settings());
        Self {
            state,
            logs,
            draft,
            active_tab: Tab::Status,
            model_fetch: Arc::new(Mutex::new(ModelFetch::NotChecked)),
            fetched_key: Arc::new(Mutex::new(String::new())),
            task_result: Arc::new(Mutex::new(None)),
            fetching: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            saving: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            save_message: None,
            integrations: IntegrationPaths::detect(),
            integration_message: None,
            runtime,
        }
    }

    // -- Provider tab actions ------------------------------------------------

    /// After focus leaves the API key field: fetch the model list once per key.
    fn fetch_models_after_key_edit(&mut self) {
        let key = self.draft.api_key.trim().to_string();
        if key.is_empty() {
            if let Ok(mut fetch) = self.model_fetch.lock() {
                *fetch = ModelFetch::NotChecked;
            }
            return;
        }
        if self.fetching() {
            return;
        }
        if self.fetched_key() == key {
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        if let Ok(mut fetch) = self.model_fetch.lock() {
            *fetch = ModelFetch::Checking;
        }
        self.fetching
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let base_url = if self.draft.base_url.trim().is_empty() {
            config::NIM_BASE_URL.to_string()
        } else {
            self.draft.base_url.trim().trim_end_matches('/').to_string()
        };
        let task_result = Arc::clone(&self.task_result);
        let fetching = Arc::clone(&self.fetching);
        let state = Arc::clone(&self.state);
        runtime.spawn(async move {
            // Model lookups share the same NIM quota as proxy traffic.
            state.limiter.acquire().await;
            let target = NimTarget {
                base_url,
                api_key: key.clone(),
            };
            let outcome = match nim::http_client() {
                Ok(client) => match nim::list_models(&client, &target).await {
                    Ok(models) => ProviderOutcome::Models {
                        key,
                        models: if models.is_empty() {
                            vec![crate::config::DEFAULT_MODEL.to_string()]
                        } else {
                            models
                        },
                    },
                    Err(error) => ProviderOutcome::ModelsFailed {
                        key,
                        error: error.to_string(),
                    },
                },
                Err(error) => ProviderOutcome::ModelsFailed {
                    key,
                    error: error.to_string(),
                },
            };
            if let Ok(mut slot) = task_result.lock() {
                *slot = Some(outcome);
            }
            fetching.store(false, std::sync::atomic::Ordering::Relaxed);
        });
    }

    /// Save button: probe the selected model for tok/s, then persist settings.
    fn save_settings(&mut self) {
        let settings = match self.draft.to_settings() {
            Ok(settings) => settings,
            Err(message) => {
                self.save_message = Some((message, false));
                return;
            }
        };
        if settings.api_key.trim().is_empty() {
            self.save_message = Some(("Set an API key first.".to_string(), false));
            return;
        }
        if settings.model.trim().is_empty() {
            self.save_message = Some(("Select a model first.".to_string(), false));
            return;
        }
        if self.saving() || self.fetching() {
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            self.save_message = Some((
                "No async runtime available; cannot test.".to_string(),
                false,
            ));
            return;
        };
        self.saving
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.save_message = Some((format!("Testing '{}' …", settings.model), true));
        let task_result = Arc::clone(&self.task_result);
        let saving = Arc::clone(&self.saving);
        let state = Arc::clone(&self.state);
        runtime.spawn(async move {
            // The save probe shares the same NIM quota as proxy traffic.
            state.limiter.acquire().await;
            let target = NimTarget {
                base_url: settings.base_url.clone(),
                api_key: settings.api_key.clone(),
            };
            let outcome = match nim::http_client() {
                Ok(client) => match nim::speed_probe(&client, &target, &settings.model).await {
                    Ok(tok_per_sec) => {
                        let persist = crate::config::config_path()
                            .ok_or_else(|| "could not resolve the config path".to_string())
                            .and_then(|path| {
                                crate::config::save(&path, &settings).map_err(|e| e.to_string())
                            });
                        match persist {
                            Ok(()) => {
                                log::info!(
                                    "settings saved (model: {}, ~{tok_per_sec:.1} tok/s)",
                                    settings.model
                                );
                                ProviderOutcome::Speed {
                                    settings,
                                    tok_per_sec,
                                }
                            }
                            Err(error) => ProviderOutcome::SaveFailed { error },
                        }
                    }
                    Err(error) => ProviderOutcome::SaveFailed {
                        error: error.to_string(),
                    },
                },
                Err(error) => ProviderOutcome::SaveFailed {
                    error: error.to_string(),
                },
            };
            if let Ok(mut slot) = task_result.lock() {
                *slot = Some(outcome);
            }
            saving.store(false, std::sync::atomic::Ordering::Relaxed);
        });
    }

    // -- Shared-state plumbing ------------------------------------------------

    fn drain_task_result(&mut self) {
        let outcome = match self.task_result.lock() {
            Ok(mut slot) => slot.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        match outcome {
            Some(ProviderOutcome::Models { key, models }) => {
                *self.fetched_key_mut() = key;
                if let Ok(mut fetch) = self.model_fetch.lock() {
                    *fetch = ModelFetch::Available(models.clone());
                }
                self.draft.model = pick_model(&self.draft.model, &models);
                log::info!("model list fetched ({} models)", models.len());
            }
            Some(ProviderOutcome::ModelsFailed { key, error }) => {
                *self.fetched_key_mut() = key;
                if let Ok(mut fetch) = self.model_fetch.lock() {
                    *fetch = ModelFetch::Failed(error.clone());
                }
                log::warn!("model list fetch failed: {error}");
            }
            Some(ProviderOutcome::Speed {
                settings,
                tok_per_sec,
            }) => {
                self.state.store_settings(settings.clone());
                self.draft = DraftSettings::from_settings(&settings);
                self.save_message = Some((
                    format!(
                        "Saved — '{}' is ready (~{tok_per_sec:.1} tok/s).",
                        settings.model
                    ),
                    true,
                ));
            }
            Some(ProviderOutcome::SaveFailed { error }) => {
                self.save_message = Some((format!("Save failed: {error}"), false));
                log::warn!("provider test on save failed: {error}");
            }
            None => {}
        }
    }

    fn fetched_key(&self) -> String {
        match self.fetched_key.lock() {
            Ok(key) => key.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn fetched_key_mut(&self) -> std::sync::MutexGuard<'_, String> {
        match self.fetched_key.lock() {
            Ok(key) => key,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn model_fetch_snapshot(&self) -> ModelFetch {
        match self.model_fetch.lock() {
            Ok(fetch) => fetch.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn fetching(&self) -> bool {
        self.fetching.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn saving(&self) -> bool {
        self.saving.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Choose the dropdown's model after a fetch: keep the current selection when
/// it is still valid, otherwise fall back to the first listed model.
fn pick_model(current: &str, models: &[String]) -> String {
    if models.iter().any(|model| model == current) {
        current.to_string()
    } else {
        models.first().cloned().unwrap_or_default()
    }
}

/// Human-friendly count: comma-grouped below 10 000, k/M units above.
fn format_count(count: u64) -> String {
    if count < 10_000 {
        group_digits(count)
    } else if count < 1_000_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        format!("{:.2}M", count as f64 / 1_000_000.0)
    }
}

fn group_digits(count: u64) -> String {
    let digits = count.to_string();
    let len = digits.len();
    digits
        .chars()
        .enumerate()
        .map(|(index, digit)| {
            let mut chunk = String::new();
            if index > 0 && (len - index).is_multiple_of(3) {
                chunk.push(',');
            }
            chunk.push(digit);
            chunk
        })
        .collect()
}

impl eframe::App for NimClaudeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_task_result();

        egui::Panel::top("header").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("nim-claude");
                ui.separator();
                let status = self.state.status();
                let (label, color) = match &status {
                    ServerStatus::Running { .. } => ("● running", egui::Color32::GREEN),
                    ServerStatus::Starting => ("● starting", egui::Color32::YELLOW),
                    ServerStatus::Failed { .. } => ("● failed", egui::Color32::RED),
                };
                ui.colored_label(color, label);
                if let ServerStatus::Running { addr } = &status {
                    ui.monospace(format!("http://{addr}/v1/messages"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let counters = &self.state.counters;
                    ui.label(format!(
                        "requests: {} ok / {} failed",
                        counters.load_u64(&counters.requests_ok),
                        counters.load_u64(&counters.requests_failed),
                    ));
                });
            });
            ui.weak(
                "NVIDIA NIM free tier: prompts may be used to train models — never route \
                 sensitive code or data through this proxy.",
            );
        });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (Tab::Status, "Status"),
                    (Tab::Provider, "Provider"),
                    (Tab::Integrations, "Integrations"),
                    (Tab::Logs, "Logs"),
                ] {
                    if ui.selectable_label(self.active_tab == tab, label).clicked() {
                        self.active_tab = tab;
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| match self.active_tab {
                    Tab::Status => self.show_status_tab(ui),
                    Tab::Provider => self.show_provider_tab(ui),
                    Tab::Integrations => self.show_integrations_tab(ui),
                    Tab::Logs => self.show_logs_tab(ui),
                });
        });

        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
}

impl NimClaudeApp {
    fn show_status_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Status");
        ui.separator();
        match self.state.status() {
            ServerStatus::Running { addr } => {
                ui.label(format!("Proxy listening on http://{addr}"));
                ui.label("Point Claude Code at this URL as the Anthropic base URL.");
            }
            ServerStatus::Starting => {
                ui.label("Proxy is starting…");
            }
            ServerStatus::Failed { message } => {
                ui.colored_label(egui::Color32::RED, format!("Proxy failed: {message}"));
            }
        }
        ui.add_space(8.0);

        egui::Grid::new("status_grid")
            .num_columns(2)
            .show(ui, |ui| {
                let counters = &self.state.counters;
                ui.label("Requests total");
                ui.label(counters.load_u64(&counters.requests_total).to_string());
                ui.end_row();
                ui.label("Requests ok");
                ui.label(counters.load_u64(&counters.requests_ok).to_string());
                ui.end_row();
                ui.label("Requests failed");
                ui.label(counters.load_u64(&counters.requests_failed).to_string());
                ui.end_row();
                let tokens_in = counters.load_u64(&counters.tokens_in);
                let tokens_out = counters.load_u64(&counters.tokens_out);
                ui.label("Tokens in");
                ui.label(format_count(tokens_in));
                ui.end_row();
                ui.label("Tokens out");
                ui.label(format_count(tokens_out));
                ui.end_row();
                ui.label("Total tokens");
                ui.label(format_count(tokens_in.saturating_add(tokens_out)));
                ui.end_row();
                ui.label("Avg tok/s");
                ui.label(format!("{:.1}", counters.avg_tokens_per_second()));
                ui.end_row();
            });
        ui.add_space(8.0);

        let in_window = self.state.rpm_in_window();
        let limit = config::MAX_REQUESTS_PER_WINDOW;
        ui.label(format!(
            "RPM usage: {in_window} / {limit} (60 s sliding window)"
        ));
        let fraction = (in_window as f32 / limit as f32).clamp(0.0, 1.0);
        ui.add(
            egui::ProgressBar::new(fraction)
                .desired_width(320.0)
                .text(format!("{in_window} / {limit}")),
        );
        if fraction >= 0.85 {
            ui.colored_label(
                egui::Color32::RED,
                "Near the 40 RPM cap — requests will queue.",
            );
        }
    }

    fn show_provider_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Provider (NVIDIA NIM)");
        ui.separator();

        // Refresh the model list on entry (and after key edits below); the
        // guards inside make every-frame calls a no-op once fetched.
        self.fetch_models_after_key_edit();
        egui::Grid::new("provider_grid")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Base URL");
                ui.add(egui::TextEdit::singleline(&mut self.draft.base_url).desired_width(420.0));
                ui.end_row();

                ui.label("API key");
                let key_response = ui.add(
                    egui::TextEdit::singleline(&mut self.draft.api_key)
                        .password(true)
                        .desired_width(420.0),
                );
                ui.end_row();
                // Fetch the model list as soon as focus leaves the key field.
                if key_response.lost_focus() {
                    self.fetch_models_after_key_edit();
                }

                ui.label("Model");
                self.show_model_selector(ui);
                ui.end_row();

                ui.label("Proxy port");
                ui.add(egui::TextEdit::singleline(&mut self.draft.port).desired_width(120.0));
                ui.end_row();
            });
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            let busy = self.saving() || self.fetching();
            let save_label = if self.saving() { "Saving…" } else { "Save" };
            if ui
                .add_enabled(!busy, egui::Button::new(save_label))
                .clicked()
            {
                self.save_settings();
            }
        });
        if let Some((message, ok)) = &self.save_message {
            ui.colored_label(
                if *ok {
                    egui::Color32::GREEN
                } else {
                    egui::Color32::RED
                },
                message,
            );
        }
        ui.add_space(8.0);
        ui.label(format!(
            "Settings file: {}",
            config::config_path().map_or_else(
                || "<unavailable>".to_string(),
                |path| path.display().to_string(),
            )
        ));
    }

    /// The model dropdown: enabled only with a key and a fetched list; while
    /// the connection test runs it is disabled and shows a status message.
    fn show_model_selector(&mut self, ui: &mut egui::Ui) {
        let key_entered = !self.draft.api_key.trim().is_empty();
        if !key_entered {
            ui.add_enabled(false, egui::Button::new("Enter API key first  ▾"));
            return;
        }
        let fetch = self.model_fetch_snapshot();
        match fetch {
            ModelFetch::Checking => {
                // The configured model stays intact underneath; the full list
                // replaces this placeholder once the fetch lands.
                ui.add_enabled(false, egui::Button::new("Testing connection…  ▾"));
            }
            ModelFetch::Available(models) => {
                self.show_model_combobox(ui, &models);
            }
            // Before (or despite) a fetch the configured model is still
            // usable: offer it as a one-entry dropdown instead of disabling.
            ModelFetch::NotChecked => {
                if self.draft.model.is_empty() {
                    ui.add_enabled(false, egui::Button::new("Not checked yet  ▾"));
                } else {
                    let configured = vec![self.draft.model.clone()];
                    self.show_model_combobox(ui, &configured);
                }
            }
            ModelFetch::Failed(error) => {
                if self.draft.model.is_empty() {
                    ui.add_enabled(false, egui::Button::new("Connection failed  ▾"));
                } else {
                    let configured = vec![self.draft.model.clone()];
                    self.show_model_combobox(ui, &configured);
                }
                if ui
                    .selectable_label(false, "retry")
                    .on_hover_text(error)
                    .clicked()
                {
                    *self.fetched_key_mut() = String::new();
                    self.fetch_models_after_key_edit();
                }
            }
        }
    }

    fn show_model_combobox(&mut self, ui: &mut egui::Ui, models: &[String]) {
        let selected = if self.draft.model.is_empty() {
            "Select a model".to_string()
        } else {
            self.draft.model.clone()
        };
        egui::ComboBox::from_id_salt("model_select")
            .selected_text(selected)
            .width(430.0)
            .show_ui(ui, |ui| {
                for model in models {
                    ui.selectable_value(&mut self.draft.model, model.clone(), model.clone());
                }
            });
    }

    fn show_integrations_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Integrations");
        ui.separator();
        ui.weak(
            "Wire Claude Code surfaces to this proxy. Connect merges a few settings into each \
             client's config file; nothing else is touched.",
        );
        ui.add_space(8.0);

        let Some(paths) = self.integrations.clone() else {
            ui.colored_label(
                egui::Color32::RED,
                "Could not locate the home directory; integrations are unavailable.",
            );
            return;
        };
        let port = self.state.snapshot_settings().port;

        ui.group(|ui| {
            ui.strong("Claude Code onboarding");
            ui.weak("Complete Claude Code's first-time setup for this user.");
            ui.horizontal(
                |ui| match integrations::onboarding_status_at(&paths.claude_state) {
                    Ok(true) => {
                        ui.colored_label(egui::Color32::GREEN, "✓ Setup complete");
                    }
                    Ok(false) => {
                        ui.weak("First-run setup has not been marked complete.");
                        if ui.button("Mark setup complete").clicked() {
                            let path = paths.claude_state.clone();
                            self.run_integration_action("Onboarding", || {
                                integrations::complete_onboarding_at(&path)
                            });
                        };
                    }
                    Err(error) => {
                        ui.colored_label(egui::Color32::RED, error.to_string());
                    }
                },
            );
            ui.weak(paths.claude_state.display().to_string());
            ui.add_space(4.0);
            ui.weak(
                "The onboarding flag only skips first-run setup. To use NVIDIA NIM in the \
                 `claude` CLI, launch it with environment variables pointing at this proxy:",
            );
            ui.horizontal(|ui| {
                let command = integrations::cli_launch_command(port);
                ui.monospace(&command);
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(command);
                }
            });
        });
        ui.add_space(8.0);

        ui.group(|ui| {
            ui.strong("Claude Code in VS Code");
            ui.weak("Use NVIDIA NIM models in the Claude Code extension for VS Code.");
            ui.horizontal(|ui| {
                match integrations::vscode_connected_at(&paths.vscode_settings, port) {
                    Ok(true) => {
                        ui.colored_label(egui::Color32::GREEN, "✓ Connected");
                    }
                    Ok(false) => {
                        ui.weak("Not connected.");
                        if ui.button("Connect").clicked() {
                            let path = paths.vscode_settings.clone();
                            self.run_integration_action("VS Code", || {
                                integrations::vscode_connect_at(&path, port)
                            });
                        };
                    }
                    Err(error) => {
                        ui.colored_label(egui::Color32::RED, error.to_string());
                    }
                }
                if ui.button("Disconnect").clicked() {
                    let path = paths.vscode_settings.clone();
                    self.run_integration_action("VS Code", || {
                        integrations::vscode_disconnect_at(&path, port)
                    });
                }
            });
            ui.weak(paths.vscode_settings.display().to_string());
        });
        ui.add_space(8.0);

        ui.group(|ui| {
            ui.strong("Claude Code in the Claude desktop app");
            ui.weak("Use NVIDIA NIM models in the Claude desktop app via the local gateway.");
            ui.horizontal(|ui| {
                match integrations::desktop_connected_at(&paths.desktop_config, port) {
                    Ok(true) => {
                        ui.colored_label(egui::Color32::GREEN, "✓ Connected");
                    }
                    Ok(false) => {
                        ui.weak("Not connected.");
                        if ui.button("Connect").clicked() {
                            let path = paths.desktop_config.clone();
                            self.run_integration_action("Desktop app", || {
                                integrations::desktop_connect_at(&path, port)
                            });
                        };
                    }
                    Err(error) => {
                        ui.colored_label(egui::Color32::RED, error.to_string());
                    }
                }
                if ui.button("Disconnect").clicked() {
                    let path = paths.desktop_config.clone();
                    self.run_integration_action("Desktop app", || {
                        integrations::desktop_disconnect_at(&path)
                    });
                }
            });
            ui.weak(paths.desktop_config.display().to_string());
            ui.weak(
                "Requires a Claude desktop build with third-party inference gateway support; \
                 restart the app after connecting.",
            );
        });

        if let Some((message, ok)) = &self.integration_message {
            ui.add_space(8.0);
            ui.colored_label(
                if *ok {
                    egui::Color32::GREEN
                } else {
                    egui::Color32::RED
                },
                message,
            );
        }
    }

    /// Run a config-file action on the GUI thread and report the result both
    /// inline and to the Logs tab. Clicking the button is the confirmation.
    fn run_integration_action<F>(&mut self, name: &str, action: F)
    where
        F: FnOnce() -> Result<bool, IntegrationError>,
    {
        match action() {
            Ok(true) => {
                log::info!("integration '{name}': config updated");
                self.integration_message = Some((format!("{name}: config updated."), true));
            }
            Ok(false) => {
                log::info!("integration '{name}': already up to date");
                self.integration_message = Some((format!("{name}: already up to date."), true));
            }
            Err(error) => {
                log::warn!("integration '{name}' failed: {error}");
                self.integration_message = Some((format!("{name} failed: {error}"), false));
            }
        }
    }

    fn show_logs_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Logs");
        ui.separator();
        let dropped = self.logs.dropped_count();
        if dropped > 0 {
            ui.weak(format!(
                "Showing the newest {} lines; {dropped} older lines were dropped.",
                crate::logging::LOG_BUFFER_CAPACITY
            ));
        }
        let lines = self.logs.snapshot(crate::logging::LOG_BUFFER_CAPACITY);
        if lines.is_empty() {
            ui.weak("No log lines yet.");
        }
        for line in lines {
            ui.monospace(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_round_trips_valid_settings() {
        let settings = ProxySettings {
            base_url: "https://example.invalid/v1/".to_string(),
            api_key: " nvapi-test ".to_string(),
            model: " test-model ".to_string(),
            port: 9000,
        };

        let draft = DraftSettings::from_settings(&settings);
        let parsed = draft.to_settings().unwrap();

        assert_eq!(parsed.base_url, "https://example.invalid/v1");
        assert_eq!(parsed.api_key, "nvapi-test");
        assert_eq!(parsed.model, "test-model");
        assert_eq!(parsed.port, 9000);
    }

    #[test]
    fn draft_rejects_non_numeric_port() {
        let mut draft = DraftSettings::from_settings(&ProxySettings::default());
        draft.port = "not-a-port".to_string();

        let error = draft.to_settings().unwrap_err();

        assert!(error.contains("not a valid port"));
    }

    #[test]
    fn draft_rejects_empty_base_url() {
        let mut draft = DraftSettings::from_settings(&ProxySettings::default());
        draft.base_url = "   ".to_string();

        assert!(draft.to_settings().is_err());
    }

    #[test]
    fn pick_model_keeps_a_selection_that_is_still_listed() {
        let models = vec!["a".to_string(), "b".to_string()];

        assert_eq!(pick_model("b", &models), "b");
    }

    #[test]
    fn pick_model_falls_back_to_the_first_listed_model() {
        let models = vec!["a".to_string(), "b".to_string()];

        assert_eq!(pick_model("gone", &models), "a");
        assert_eq!(pick_model("", &models), "a");
    }

    #[test]
    fn pick_model_handles_an_empty_list() {
        assert_eq!(pick_model("x", &[]), "");
    }

    #[test]
    fn format_count_groups_small_numbers_with_commas() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(9_999), "9,999");
    }

    #[test]
    fn format_count_uses_k_and_m_units_for_large_numbers() {
        assert_eq!(format_count(10_000), "10.0k");
        assert_eq!(format_count(123_456), "123.5k");
        assert_eq!(format_count(1_234_567), "1.23M");
    }
}
