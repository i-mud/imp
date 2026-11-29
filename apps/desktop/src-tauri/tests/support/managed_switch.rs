use std::io::{self, BufRead, Write};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;

use crate::managed_check::ManagedCheck;
use crate::tunnel::{self, Retirement, TunnelSupervisor, SSH_FORWARD_PORT};
use crate::tunnel_config::{self, ConnectionConfigStore, ConnectionSettingsUpdate, SaveOutcome};

#[derive(Deserialize)]
struct Request {
    boot: Option<bool>,
    ready: Option<bool>,
    settings: Option<bool>,
    generation: Option<u64>,
    update: Option<ConnectionSettingsUpdate>,
    #[serde(default)]
    connect: bool,
}

pub fn run(root: &Path, path: &Path) {
    let config = tunnel_config::load(path);
    assert_eq!(config, tunnel_config::LoadedConfig::Unconfigured);
    let check = Arc::new(ManagedCheck::default());
    let store = ConnectionConfigStore::new(path.to_owned(), config)
        .with_tunnel(TunnelSupervisor::inactive(), check.gameplay_fault_flag());
    let fixture_config = root.join("ssh.config");
    let mut generation = 0;
    for line in io::stdin().lock().lines() {
        let request: Request = serde_json::from_str(&line.unwrap()).unwrap();
        let requested = request.generation.unwrap_or(generation);
        let reply = if request.boot == Some(true) {
            let page = store.boot().unwrap();
            generation = page.generation;
            serde_json::to_value(page).unwrap()
        } else if request.ready == Some(true) {
            json!({"ready": store.managed_gameplay_ready(requested),
                "diagnostic": store.tunnel_status(Some(requested)).map(|status| status.diagnostic)})
        } else if request.settings == Some(true) {
            serde_json::to_value(store.settings().unwrap()).unwrap()
        } else {
            let outcome = store
                .apply_with(
                    &check,
                    requested,
                    request.update.unwrap(),
                    request.connect,
                    |destination, port, fault| {
                        assert_eq!(port, SSH_FORWARD_PORT);
                        let production = tunnel::ssh_command(&destination, port);
                        let mut command = Command::new(production.get_program());
                        command
                            .arg("-F")
                            .arg(&fixture_config)
                            .args(production.get_args());
                        TunnelSupervisor::prepare_live_command(command, port, fault)
                    },
                )
                .unwrap_or_else(|error| SaveOutcome::Refused { error });
            serde_json::to_value(outcome).unwrap()
        };
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "{reply}").unwrap();
        stdout.flush().unwrap();
    }
    assert_eq!(store.selected_tunnel().shutdown(), Retirement::Confirmed);
}
