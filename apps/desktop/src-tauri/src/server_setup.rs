#[path = "server_setup/process.rs"]
mod process;
#[path = "server_setup/records.rs"]
pub(crate) mod records;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::managed_check::{ActiveCheck, CheckResult, ManagedCheck, RetirementEvidence};
use crate::server_artifact::binding;
use crate::tunnel_config::ManagedDestination;
pub(crate) use records::SetupOutcome;
use records::{Operation, StartupRefusal};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetupCapability {
    available: bool,
    version: Option<&'static str>,
    source: Option<&'static str>,
    archive_sha256: Option<&'static str>,
}

#[tauri::command]
pub(crate) fn server_setup_capability() -> SetupCapability {
    let binding = binding();
    SetupCapability {
        available: binding.is_some(),
        version: binding.map(|value| value.version),
        source: binding.map(|value| value.source),
        archive_sha256: binding.map(|value| value.sha256),
    }
}

#[tauri::command]
pub(crate) async fn probe_managed_server(
    request_id: Value,
    destination: Value,
    check: tauri::State<'_, Arc<ManagedCheck>>,
) -> Result<SetupOutcome, ()> {
    Ok(start(
        check.inner(),
        request_id,
        destination,
        Operation::Probe,
        None,
    )
    .await)
}

#[tauri::command]
pub(crate) async fn install_managed_server(
    request_id: Value,
    destination: Value,
    startup_file: String,
    check: tauri::State<'_, Arc<ManagedCheck>>,
) -> Result<SetupOutcome, ()> {
    Ok(start(
        check.inner(),
        request_id,
        destination,
        Operation::Install,
        Some(startup_file),
    )
    .await)
}

async fn start(
    check: &Arc<ManagedCheck>,
    request_id: Value,
    destination: Value,
    operation: Operation,
    startup_file: Option<String>,
) -> SetupOutcome {
    let deadline = deadline(operation);
    let Some(binding) = binding() else {
        return SetupOutcome::Unavailable;
    };
    let active = match check.admit(request_id.as_u64().unwrap_or(0)) {
        Ok(active) => active,
        Err(reason) => return failed(reason),
    };
    tauri::async_runtime::spawn_blocking(move || {
        run_operation(
            active,
            destination,
            deadline,
            operation,
            startup_file,
            |destination, deadline, cancelled, startup| {
                process::run(
                    operation,
                    binding,
                    destination,
                    startup,
                    deadline,
                    cancelled,
                )
            },
        )
    })
    .await
    .unwrap_or_else(|_| failed(CheckResult::RetirementUnconfirmed))
}

fn deadline(operation: Operation) -> Instant {
    Instant::now()
        + Duration::from_secs(match operation {
            Operation::Probe => 20,
            Operation::Install => 1800,
        })
}

fn failed(reason: CheckResult) -> SetupOutcome {
    match reason {
        CheckResult::Cancelled | CheckResult::Timeout => SetupOutcome::Stopped,
        reason => SetupOutcome::Failed { reason },
    }
}

fn run_operation(
    active: ActiveCheck,
    destination: Value,
    deadline: Instant,
    operation: Operation,
    startup_file: Option<String>,
    run: impl FnOnce(
        &ManagedDestination,
        Instant,
        &AtomicBool,
        &str,
    ) -> Result<SetupOutcome, RetirementEvidence>,
) -> SetupOutcome {
    active
        .run_operation(destination, deadline, |destination, deadline, cancelled| {
            let startup = match (operation, startup_file.as_deref()) {
                (Operation::Probe, _) => "",
                (Operation::Install, Some(file))
                    if file.len() <= 1024
                        && (file.starts_with('/') || file.starts_with("~/"))
                        && !file.chars().any(char::is_control) =>
                {
                    file
                }
                (Operation::Install, _) => {
                    return Ok(SetupOutcome::InvalidStartupFile {
                        reason: StartupRefusal::InvalidPath,
                    });
                }
            };
            run(destination, deadline, cancelled, startup)
        })
        .unwrap_or_else(failed)
}

#[cfg(feature = "runtime-acceptance")]
#[allow(dead_code, clippy::too_many_arguments)] // The acceptance harness compiles its own copy.
pub(crate) fn run_fixture(
    check: &Arc<ManagedCheck>,
    id: u64,
    operation: Operation,
    destination: Value,
    startup_file: Option<String>,
    program: &std::ffi::OsStr,
    config: &std::ffi::OsStr,
    on_spawn: impl FnOnce(u32),
    on_cleanup: impl FnOnce(Duration),
) -> SetupOutcome {
    let deadline = deadline(operation);
    let Some(binding) = binding() else {
        return SetupOutcome::Unavailable;
    };
    let active = match check.admit(id) {
        Ok(active) => active,
        Err(reason) => return failed(reason),
    };
    run_operation(
        active,
        destination,
        deadline,
        operation,
        startup_file,
        |destination, deadline, cancelled, startup| {
            process::run_fixture(
                operation,
                binding,
                destination,
                startup,
                deadline,
                cancelled,
                program,
                config,
                on_spawn,
                on_cleanup,
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managed_check::{ExitReadiness, ShutdownOutcome};
    use serde_json::json;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::thread;

    fn alias() -> Value {
        json!({"sshTarget": "example"})
    }

    #[test]
    fn setup_shares_check_save_cancel_and_shutdown_admission() {
        let check = Arc::new(ManagedCheck::default());
        let save = check.reserve_save().unwrap();
        assert_eq!(check.admit(1).err(), Some(CheckResult::Busy));
        drop(save);
        assert_eq!(check.admit(1).err(), Some(CheckResult::Cancelled));

        for (request_id, operation) in [(2, Operation::Probe), (4, Operation::Install)] {
            let active = check.admit(request_id).unwrap();
            let (started, ready) = mpsc::channel();
            let (release, proceed) = mpsc::channel();
            let worker = thread::spawn(move || {
                run_operation(
                    active,
                    alias(),
                    deadline(operation),
                    operation,
                    Some("/home/player/tf.conf".into()),
                    |_, _, cancelled, _| {
                        started.send(()).unwrap();
                        proceed.recv().unwrap();
                        assert!(cancelled.load(Ordering::Acquire));
                        Ok(SetupOutcome::InvalidResponse)
                    },
                )
            });
            ready.recv().unwrap();
            assert_eq!(
                check.run_with(request_id + 1, alias(), |_, _, _| panic!(
                    "check was admitted"
                )),
                CheckResult::Busy
            );
            assert!(check.reserve_save().is_err());
            if operation == Operation::Install {
                assert_eq!(check.begin_shutdown(), ExitReadiness::NeedsWait);
            } else {
                check.cancel(request_id);
            }
            release.send(()).unwrap();
            assert!(matches!(worker.join().unwrap(), SetupOutcome::Stopped));
        }
        assert_eq!(check.shutdown(), ShutdownOutcome::Retired);
        assert_eq!(check.admit(6).err(), Some(CheckResult::Cancelled));
    }

    #[test]
    fn bad_destination_or_startup_never_reaches_process() {
        let check = Arc::new(ManagedCheck::default());
        for (id, destination, startup_file) in [
            (
                1,
                json!({"sshTarget": "-oProxyCommand=foo"}),
                Some("valid".into()),
            ),
            (2, alias(), None),
            (3, alias(), Some("".into())),
            (4, alias(), Some("a/relative/path".into())),
            (5, alias(), Some("~user/path".into())),
            (6, alias(), Some("/a\0b".into())),
            (7, alias(), Some("/a\tb".into())),
            (8, alias(), Some("/a\n".into())),
            (9, alias(), Some("/a\u{7f}b".into())),
            (10, alias(), Some("~/a\u{85}b".into())),
            (11, alias(), Some(format!("/{}", "é".repeat(512)))),
        ] {
            let result = run_operation(
                check.admit(id).unwrap(),
                destination,
                deadline(Operation::Install),
                Operation::Install,
                startup_file,
                |_, _, _, _| panic!("invalid input reached SSH"),
            );
            if id == 1 {
                assert!(matches!(
                    result,
                    SetupOutcome::Failed {
                        reason: CheckResult::InvalidDestination
                    }
                ));
            } else {
                assert!(matches!(
                    result,
                    SetupOutcome::InvalidStartupFile {
                        reason: StartupRefusal::InvalidPath
                    }
                ));
            }
        }
    }

    #[test]
    fn valid_startup_reaches_process_unchanged() {
        let check = Arc::new(ManagedCheck::default());
        for (index, startup) in [
            format!("/{}x", "é".repeat(511)),
            "~/tf ' $(touch unexpected); `echo shell` \\ café".to_owned(),
        ]
        .into_iter()
        .enumerate()
        {
            let result = run_operation(
                check.admit(index as u64 + 1).unwrap(),
                alias(),
                deadline(Operation::Install),
                Operation::Install,
                Some(startup.clone()),
                |_, _, _, supplied| {
                    assert_eq!(supplied, startup);
                    Ok(SetupOutcome::InvalidResponse)
                },
            );
            assert!(matches!(result, SetupOutcome::InvalidResponse));
        }
    }
}
