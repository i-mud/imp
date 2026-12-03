mod gateway;
mod managed_check;
mod mudlet;
mod node;
mod remote_access;
mod runtime;
mod server_artifact;
mod server_setup;
mod topmost;
mod tray;
mod tunnel;
mod tunnel_config;

use std::sync::Arc;

use tauri::Manager;

use gateway::{GatewayStatus, GatewaySupervisor};
use managed_check::{ExitReadiness, ManagedCheck};
use node::{NodeStatus, NodeSupervisor};
use tunnel::{TunnelStatus, TunnelSupervisor, NODE_PORT, SSH_FORWARD_PORT};
use tunnel_config::{
    ConnectionConfigStore, ConnectionSettingsStatus, ConnectionSettingsUpdate, LoadedConfig,
    PageConnection, SaveOutcome, TunnelMode,
};

/// The desktop connection controller's exposure point for transport
/// diagnostics. Returns only a diagnostic enum - never ssh argv, a PID, or a
/// raw process error.
#[tauri::command]
fn tunnel_status(
    store: tauri::State<'_, Arc<ConnectionConfigStore>>,
    generation: Option<u64>,
) -> Option<TunnelStatus> {
    store.tunnel_status(generation)
}

#[tauri::command]
fn managed_gameplay_ready(
    store: tauri::State<'_, Arc<ConnectionConfigStore>>,
    generation: u64,
) -> bool {
    store.managed_gameplay_ready(generation)
}

/// Returns only the renderer-facing connection tuple. SSH target/process
/// details never cross this boundary.
#[tauri::command]
fn node_status(supervisor: tauri::State<'_, Arc<NodeSupervisor>>) -> NodeStatus {
    supervisor.status()
}

#[tauri::command]
fn gateway_status(supervisor: tauri::State<'_, Arc<GatewaySupervisor>>) -> GatewayStatus {
    supervisor.status()
}

/// Boots one renderer page: the running transport and the page generation
/// that its settings changes must present. Waits behind an in-progress save.
#[tauri::command]
async fn connection_config(
    store: tauri::State<'_, Arc<ConnectionConfigStore>>,
) -> Result<PageConnection, String> {
    let store = Arc::clone(store.inner());
    tauri::async_runtime::spawn_blocking(move || store.boot())
        .await
        .map_err(|_| "Imp could not read connection settings.".to_owned())?
}

#[tauri::command]
async fn connection_settings(
    store: tauri::State<'_, Arc<ConnectionConfigStore>>,
) -> Result<ConnectionSettingsStatus, String> {
    let store = Arc::clone(store.inner());
    tauri::async_runtime::spawn_blocking(move || store.settings())
        .await
        .map_err(|_| "Imp could not read connection settings.".to_owned())?
}

/// Saves one update and, with `connect`, attempts the same candidate live.
#[tauri::command]
async fn save_connection_settings(
    store: tauri::State<'_, Arc<ConnectionConfigStore>>,
    check: tauri::State<'_, Arc<ManagedCheck>>,
    generation: u64,
    connect: bool,
    update: ConnectionSettingsUpdate,
) -> Result<SaveOutcome, String> {
    let store = Arc::clone(store.inner());
    let check = Arc::clone(check.inner());
    tauri::async_runtime::spawn_blocking(move || {
        store
            .apply(&check, generation, update, connect)
            .unwrap_or_else(|error| SaveOutcome::Refused { error })
    })
    .await
    .map_err(|_| "Imp could not save connection settings.".to_owned())
}

#[tauri::command]
fn alerts_muted(state: tauri::State<'_, tray::AlertMuteState>) -> bool {
    state.is_muted()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    runtime::run_helper_if_requested();
    #[cfg(imp_server_binding)]
    server_artifact::retain_marker();
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(tauri_plugin_window_state::StateFlags::POSITION)
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            tunnel_status,
            managed_gameplay_ready,
            node_status,
            gateway_status,
            connection_config,
            connection_settings,
            save_connection_settings,
            managed_check::check_managed_connection,
            managed_check::cancel_managed_connection,
            managed_check::managed_check_state,
            server_setup::server_setup_capability,
            server_setup::probe_managed_server,
            server_setup::install_managed_server,
            alerts_muted
        ])
        .setup(|app| {
            match mudlet::provision_helper(app.handle()) {
                Ok(path) => {
                    eprintln!("imp: Mudlet helper ready at {}", path.display());
                }
                Err(error) => {
                    eprintln!("imp: Mudlet helper provisioning skipped: {error}");
                }
            }

            app.manage(tray::AlertMuteState::default());
            tray::install(app)?;

            if let Some(hud) = app.get_webview_window("hud") {
                topmost::install(&hud)?;

                let app_handle = app.handle().clone();
                hud.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        app_handle.exit(0);
                    }
                });
            }

            let config_dir = app.path().app_config_dir()?;
            let runtime_owner =
                Arc::new(runtime::RuntimeOwner::new().map_err(|error| {
                    format!("failed to initialize Imp runtime ownership: {error}")
                })?);
            let config_path = config_dir.join("tunnel.json");
            let remote_access_path = config_dir.join("remote-access.json");

            let config = tunnel_config::load(&config_path);
            let remote_access = remote_access::load_or_init(&remote_access_path);
            let check = Arc::new(ManagedCheck::default());
            let gameplay_fault = check.gameplay_fault_flag();
            let tunnel_supervisor = match &config {
                LoadedConfig::Configured(config) => match config.mode {
                    TunnelMode::External => TunnelSupervisor::external(),
                    TunnelMode::Local => TunnelSupervisor::inactive(),
                    TunnelMode::Managed => match config.managed_destination() {
                        Ok(destination) => TunnelSupervisor::managed_startup(
                            destination,
                            SSH_FORWARD_PORT,
                            Arc::clone(&gameplay_fault),
                        ),
                        Err(error) => {
                            eprintln!("imp: invalid managed tunnel destination: {error}");
                            TunnelSupervisor::inactive()
                        }
                    },
                    TunnelMode::Direct => TunnelSupervisor::direct(),
                },
                LoadedConfig::Unconfigured | LoadedConfig::Unavailable => {
                    TunnelSupervisor::inactive()
                }
            };
            let config_store = ConnectionConfigStore::new(config_path, config)
                .with_tunnel(tunnel_supervisor, gameplay_fault);
            let node_supervisor =
                NodeSupervisor::local(app.handle().clone(), NODE_PORT, Arc::clone(&runtime_owner));
            let gateway_supervisor = if remote_access.wss_enabled {
                GatewaySupervisor::local(
                    app.handle().clone(),
                    remote_access.gateway_port,
                    NODE_PORT,
                    remote_access.pairing_token_sha256.clone(),
                    Arc::clone(&runtime_owner),
                )
            } else {
                GatewaySupervisor::inactive()
            };

            app.manage(Arc::new(config_store));
            app.manage(check);
            app.manage(runtime_owner);
            app.manage(node_supervisor);
            app.manage(gateway_supervisor);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running Imp")
        .run(|app_handle, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = &event {
                if let Some(check) = app_handle.try_state::<Arc<ManagedCheck>>() {
                    let readiness = check.begin_shutdown();
                    if let Some(store) = app_handle.try_state::<Arc<ConnectionConfigStore>>() {
                        store.selected_tunnel().request_stop();
                    }
                    match readiness {
                        ExitReadiness::Ready(_) => {}
                        ExitReadiness::Waiting => api.prevent_exit(),
                        ExitReadiness::NeedsWait => {
                            api.prevent_exit();
                            let check = Arc::clone(check.inner());
                            let app = app_handle.clone();
                            let code = code.unwrap_or(0);
                            tauri::async_runtime::spawn_blocking(move || {
                                check.shutdown();
                                app.exit(code);
                            });
                        }
                    }
                }
            }

            // Clean up only processes owned by this Imp instance when the
            // event loop is actually exiting, rather than when exit is merely
            // requested. Stop the gateway before its local node.
            if let tauri::RunEvent::Exit = event {
                if let Some(check) = app_handle.try_state::<Arc<ManagedCheck>>() {
                    match check.begin_shutdown() {
                        ExitReadiness::Ready(outcome) => outcome.report(),
                        ExitReadiness::NeedsWait | ExitReadiness::Waiting => {
                            eprintln!(
                                "imp: exit started before connection settings shutdown completed"
                            );
                        }
                    }
                }
                if let (Some(store), Some(check)) = (
                    app_handle.try_state::<Arc<ConnectionConfigStore>>(),
                    app_handle.try_state::<Arc<ManagedCheck>>(),
                ) {
                    if store
                        .selected_tunnel()
                        .shutdown_until(check.shutdown_deadline())
                        == tunnel::Retirement::Unconfirmed
                    {
                        eprintln!("imp: exiting without confirmation of managed SSH retirement");
                    }
                }
                if let Some(supervisor) = app_handle.try_state::<Arc<GatewaySupervisor>>() {
                    supervisor.shutdown();
                }
                if let Some(supervisor) = app_handle.try_state::<Arc<NodeSupervisor>>() {
                    supervisor.shutdown();
                }
            }
        });
}
