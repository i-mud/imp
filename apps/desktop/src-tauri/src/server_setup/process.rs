use std::ffi::OsStr;
use std::fmt::Write as _;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD, Engine as _};

use super::failed;
use super::records::{parse, Operation, ParseError, SetupOutcome, MAX_STDOUT_BYTES};
use crate::managed_check::process::{run_exchange, SshExit};
use crate::managed_check::{CheckResult, RetirementEvidence};
use crate::server_artifact::ServerBinding;
use crate::tunnel::{ssh_destination_args, strict_host_key_args};
use crate::tunnel_config::ManagedDestination;

const READINESS: &str = include_str!("../../../../../deploy/host-readiness.sh");
const RECORDS: &str = include_str!("../../../../../deploy/provision-records.sh");
const PROVISION: &str = include_str!("../../../../../deploy/provision.sh");
const STOCK_GATEWAY_CHECK: &str = concat!(
    "imp_stock_gateway_cmp() {\n",
    "  cmp -s -- \"$1\" - <<'IMP_STOCK_GATEWAY_UNIT'\n",
    include_str!("../../../../../deploy/systemd/imp-gateway.service"),
    "IMP_STOCK_GATEWAY_UNIT\n}\n",
);
// Linux limits each exec argument to 32 pages (128 KiB on 4 KiB pages).
const _: () = assert!(
    READINESS.len() + RECORDS.len() + PROVISION.len() + STOCK_GATEWAY_CHECK.len() + 5 <= 128 * 1024
);

// Keep the invocation in one compound command: an EOF before `)` cannot launch it.
const DISPATCH: &str = concat!(
    "IMP_SETUP_PAYLOAD\n) || exit 1\n",
    "(exec /bin/sh -c \"$IMP_SCRIPT\" imp-foreground \"$IMP_SCRIPT\" ",
    "\"$IMP_OP\" \"$IMP_VERSION\" \"$IMP_ARCHIVE_SHA256\" \"$IMP_SOURCE\" ",
    "\"$IMP_STARTUP_B64\" \"$IMP_REQUIRED_KB\" \"$IMP_INSTALL_TIMEOUT\" \"$IMP_INSTALL_KILL_AFTER\")\n",
);

fn ssh_command(
    destination: &ManagedDestination,
    program: &OsStr,
    config: Option<&OsStr>,
) -> Command {
    let mut command = Command::new(program);
    if let Some(config) = config {
        command.arg("-F").arg(config);
    }
    command.args(["-T", "-S", "none"]);
    for option in [
        "SessionType=default",
        "RemoteCommand=none",
        "RequestTTY=no",
        "PermitLocalCommand=no",
        "StdinNull=no",
        "ClearAllForwardings=yes",
        "Tunnel=no",
        "ForwardAgent=no",
        "ForwardX11=no",
        "ControlMaster=no",
        "ControlPersist=no",
        "ForkAfterAuthentication=no",
        "BatchMode=yes",
        "ConnectionAttempts=1",
        "AddKeysToAgent=no",
        "ServerAliveInterval=15",
        "ServerAliveCountMax=3",
        "LogLevel=QUIET",
        "LogVerbose=*sshconnect2.c:verify_host_key_callback():*,*sshconnect2.c:userauth():*",
    ] {
        command.arg("-o").arg(option);
    }
    strict_host_key_args(&mut command);
    ssh_destination_args(&mut command, destination);
    command.args(["/bin/sh", "-s"]);
    command
}

fn render(operation: Operation, binding: ServerBinding, startup: &str) -> String {
    let mut script = String::with_capacity(
        READINESS.len()
            + RECORDS.len()
            + PROVISION.len()
            + STOCK_GATEWAY_CHECK.len()
            + 512
            + 4 * startup.len().div_ceil(3),
    );
    write!(
        script,
        "IMP_OP='{}'\nIMP_VERSION='{}'\nIMP_ARCHIVE_SHA256='{}'\nIMP_SOURCE='{}'\nIMP_STARTUP_B64='",
        operation.as_str(), binding.version, binding.sha256, binding.source,
    )
    .unwrap();
    STANDARD.encode_string(startup, &mut script);
    write!(
        script,
        "'\nIMP_REQUIRED_KB='{}'\nIMP_INSTALL_TIMEOUT='900'\nIMP_INSTALL_KILL_AFTER='60'\n",
        binding.required_kb,
    )
    .unwrap();
    // The entire compiled payload must arrive before the shell can execute main.
    script.push_str(
        "unset IMP_SCRIPT\nIMP_SCRIPT=$(while IFS= read -r imp_line; do printf '%s\\n' \"$imp_line\"; done <<'IMP_SETUP_PAYLOAD'\n",
    );
    for block in [STOCK_GATEWAY_CHECK, READINESS, RECORDS, PROVISION] {
        script.push_str(block);
        if !block.ends_with('\n') {
            script.push('\n');
        }
    }
    script.push_str(DISPATCH);
    script
}

pub(super) fn run(
    operation: Operation,
    binding: ServerBinding,
    destination: &ManagedDestination,
    startup: &str,
    deadline: Instant,
    cancelled: &AtomicBool,
) -> Result<SetupOutcome, RetirementEvidence> {
    run_command(
        operation,
        binding,
        &ssh_command(destination, OsStr::new("ssh"), None),
        startup,
        deadline,
        cancelled,
        |_| {},
        |_| {},
    )
}

#[cfg(feature = "runtime-acceptance")]
#[allow(clippy::too_many_arguments)]
pub(super) fn run_fixture(
    operation: Operation,
    binding: ServerBinding,
    destination: &ManagedDestination,
    startup: &str,
    deadline: Instant,
    cancelled: &AtomicBool,
    program: &OsStr,
    config: &OsStr,
    on_spawn: impl FnOnce(u32),
    on_cleanup: impl FnOnce(Duration),
) -> Result<SetupOutcome, RetirementEvidence> {
    run_command(
        operation,
        binding,
        &ssh_command(destination, program, Some(config)),
        startup,
        deadline,
        cancelled,
        on_spawn,
        on_cleanup,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_command(
    operation: Operation,
    binding: ServerBinding,
    command: &Command,
    startup: &str,
    deadline: Instant,
    cancelled: &AtomicBool,
    on_spawn: impl FnOnce(u32),
    on_cleanup: impl FnOnce(Duration),
) -> Result<SetupOutcome, RetirementEvidence> {
    let script = render(operation, binding, startup);
    let result = run_exchange(
        command,
        deadline,
        cancelled,
        on_spawn,
        on_cleanup,
        |stream| {
            let mut output = Vec::new();
            match stream.transfer(script.as_bytes(), &mut output, MAX_STDOUT_BYTES) {
                Ok(Some(exit)) => classify(operation, binding, &output, exit),
                Ok(None) => SetupOutcome::InvalidResponse,
                Err(_) if operation == Operation::Install => SetupOutcome::Stopped,
                Err(_) => failed(CheckResult::ConnectionFailed),
            }
        },
    )?;
    Ok(result.unwrap_or_else(failed))
}

fn classify(
    operation: Operation,
    binding: ServerBinding,
    output: &[u8],
    exit: SshExit,
) -> SetupOutcome {
    let lines = || output.split(|&byte| byte == b'\n');
    match parse(
        operation,
        output,
        binding.version,
        binding.sha256,
        binding.required_kb,
    ) {
        Ok(result) if exit.delivered => result,
        Err(ParseError::NoBegin) => match exit.code {
            Some(255) => failed(match exit.fatal {
                Some(reason @ (CheckResult::Authentication | CheckResult::HostVerification)) => {
                    reason
                }
                _ => CheckResult::ConnectionFailed,
            }),
            Some(_) => SetupOutcome::CommandUnavailable,
            None => failed(CheckResult::ConnectionFailed),
        },
        Err(ParseError::Invalid)
            if operation == Operation::Install
                && matches!(exit.code, None | Some(255))
                && lines().any(|line| line == b"IMP1 begin=install")
                && !lines().any(|line| line == b"IMP1 end=install") =>
        {
            SetupOutcome::Stopped
        }
        _ => SetupOutcome::InvalidResponse,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BINDING: ServerBinding = ServerBinding {
        version: "1.2.3",
        sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        source: "preseeded",
        required_kb: 50123,
    };

    #[test]
    fn setup_uses_only_fixed_remote_command_and_strict_ssh_options() {
        let destination =
            ManagedDestination::from_check_input(json!({"sshTarget": "example"})).unwrap();
        let command = ssh_command(&destination, OsStr::new("ssh"), None);
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert_eq!(&args[..3], &["-T", "-S", "none"]);
        assert!(args[..args.len() - 4].contains(&"SessionType=default"));
        assert!(args[..args.len() - 4].contains(&"StrictHostKeyChecking=yes"));
        assert!(args.contains(&"ClearAllForwardings=yes"));
        assert!(args.contains(&"ForwardAgent=no"));
        assert!(args.contains(&"BatchMode=yes"));
        assert_eq!(&args[args.len() - 4..], &["--", "example", "/bin/sh", "-s"]);
    }

    #[test]
    fn adversarial_startup_changes_only_the_base64_field() {
        let startup = "~/tf ' $(touch unexpected); `echo shell` \\ café";
        let script = render(Operation::Install, BINDING, startup);
        let baseline = render(Operation::Install, BINDING, "");
        let (prefix, rest) = script.split_once("IMP_STARTUP_B64='").unwrap();
        let (encoded, suffix) = rest.split_once('\'').unwrap();
        assert_eq!(STANDARD.decode(encoded).unwrap(), startup.as_bytes());
        assert_eq!(format!("{prefix}IMP_STARTUP_B64=''{suffix}"), baseline);
        assert!(prefix.contains(BINDING.sha256));
        assert!(suffix.starts_with("\nIMP_REQUIRED_KB='50123'\n"));
        assert!(suffix.ends_with(DISPATCH));
        assert_eq!(
            suffix
                .lines()
                .filter(|line| *line == "IMP_SETUP_PAYLOAD")
                .count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn truncated_delivery_never_dispatches_the_shell() {
        use std::io::Write as _;
        use std::process::Stdio;

        let compiled = render(Operation::Install, BINDING, "test-startup");
        let marker = "<<'IMP_SETUP_PAYLOAD'\n";
        let start = compiled.find(marker).unwrap() + marker.len();
        let mut sample = compiled[..start].to_owned();
        sample.push_str(
            "test \"${IMP_SCRIPT+x}\" != x && test \"$0:$#:$2\" = imp-foreground:9:install && printf dispatched\n",
        );
        let payload_end = sample.len();
        sample.push_str(DISPATCH);
        let invoke = sample.find("(exec /bin/sh").unwrap();
        let close = sample.rfind(')').unwrap();

        for end in [payload_end, invoke, close, sample.len()] {
            let mut child = Command::new("/bin/sh")
                .arg("-s")
                .env("IMP_SCRIPT", "printf inherited")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(&sample.as_bytes()[..end])
                .unwrap();
            let output = child.wait_with_output().unwrap();
            if end == sample.len() {
                assert!(output.status.success());
                assert_eq!(output.stdout, b"dispatched");
            } else {
                assert!(output.stdout.is_empty());
            }
        }
    }

    #[test]
    fn no_frame_only_uses_ssh_diagnostics_on_255() {
        for (code, expected) in [(255, "failed"), (1, "command_unavailable")] {
            let result = classify(
                Operation::Probe,
                BINDING,
                b"ignored login output\n",
                SshExit {
                    code: Some(code),
                    fatal: Some(CheckResult::HostVerification),
                    delivered: false,
                },
            );
            let value = serde_json::to_value(result).unwrap();
            assert_eq!(value["result"], expected);
            if code == 255 {
                assert_eq!(value["reason"], "host_verification");
            }
        }
    }

    #[test]
    fn interrupted_install_claims_no_remote_result() {
        let classify = |output: &[u8]| {
            classify(
                Operation::Install,
                BINDING,
                output,
                SshExit {
                    code: Some(255),
                    fatal: None,
                    delivered: true,
                },
            )
        };
        assert!(matches!(
            classify(b"IMP1 begin=install\n"),
            SetupOutcome::Stopped
        ));
        assert!(matches!(
            classify(b"IMP1 begin=install\nIMP1 end=install\n"),
            SetupOutcome::InvalidResponse
        ));
    }
}
