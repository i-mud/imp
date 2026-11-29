//! Supervises Imp's own SSH local-forward child.
//!
//! Uses the platform's system OpenSSH client as a direct-argv subprocess, so
//! the user's existing `~/.ssh/config`, `known_hosts` and agent keep working
//! unmodified: this module never parses SSH config, stores a password, or
//! embeds a key. Structured server destinations require a trusted host key
//! and do not learn additional keys; legacy aliases keep their own SSH policy.
//!
//! Diagnostics (`TunnelDiagnostic`) are internal: the desktop connection
//! controller may use them to enrich a reconnect message, but they are never
//! handed to a Svelte component as SSH argv, a PID, or a raw process error.

use std::collections::VecDeque;
use std::io;
use std::io::Read;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;

use crate::runtime::{confirm_retirement, OwnedChild as Child, RuntimeOwner, RuntimeStdout};
use crate::tunnel_config::ManagedDestination;

pub const NODE_PORT: u16 = 8787;
pub const SSH_FORWARD_PORT: u16 = 8789;
const CONNECT_PROBE_TIMEOUT: Duration = Duration::from_millis(500);
/// An adopted endpoint is normally reached through an SSH forward, so its
/// `/healthz` round trip pays real network latency while the local connect
/// costs nothing - `ssh` accepts immediately whatever the far side is doing.
/// Reading the answer therefore must not share the connect probe's window: a
/// slow but valid relay read as "not a relay" makes a healthy adopted
/// endpoint flap between diagnostics.
const HEALTH_RESPONSE_TIMEOUT: Duration = Duration::from_secs(2);
/// Cap on what an unknown listener can make this process read.
const HEALTH_RESPONSE_BYTES: usize = 4096;
const READY_TIMEOUT: Duration = Duration::from_secs(10);
const ATTEMPT_RETIREMENT: Duration = Duration::from_secs(1);
// Allows an in-flight port watch (health response and two connect probes)
// or interruptible startup to finish, plus the attempt cleanup budget.
const ROUTE_RETIREMENT: Duration = Duration::from_secs(4);
const POLL_INTERVAL: Duration = Duration::from_millis(150);
/// How often an occupied local port is re-probed while managed mode waits
/// for it: slow enough not to busy-loop, quick enough that a vanished relay
/// is taken over in about a second.
const PORT_WATCH_INTERVAL: Duration = Duration::from_secs(1);
const INITIAL_BACKOFF: Duration = Duration::from_millis(500);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
const STDERR_TAIL_BYTES: usize = 4096;
const STOPPED: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum TunnelDiagnostic {
    /// Managed mode is off; Imp does not own a tunnel.
    External,
    /// Direct WSS mode; no local SSH child or forwarded port is owned.
    Direct,
    /// The local port is held by something that answers like a usable relay
    /// endpoint. Managed mode adopts it: no child is spawned on top of it,
    /// and it is monitored so the forward can be taken over when it goes.
    ExternalPortInUse,
    /// The local port is unavailable. Imp waits rather than kill the owner.
    LocalPortUnavailable,
    /// A managed SSH child could not establish or keep the forward.
    SshUnavailable,
    /// Establishing or re-establishing the managed tunnel.
    Reconnecting,
    /// The managed forward is up.
    Live,
    /// Not started, or stopped.
    Down,
}

impl TunnelDiagnostic {
    fn from_worker_status(status: u8) -> Self {
        const DIAGNOSTICS: [TunnelDiagnostic; TunnelDiagnostic::Down as usize + 1] = [
            TunnelDiagnostic::External,
            TunnelDiagnostic::Direct,
            TunnelDiagnostic::ExternalPortInUse,
            TunnelDiagnostic::LocalPortUnavailable,
            TunnelDiagnostic::SshUnavailable,
            TunnelDiagnostic::Reconnecting,
            TunnelDiagnostic::Live,
            TunnelDiagnostic::Down,
        ];
        DIAGNOSTICS[usize::from(status & !STOPPED)]
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TunnelStatus {
    pub diagnostic: TunnelDiagnostic,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Retirement {
    Confirmed,
    Unconfirmed,
}

/// Owns one worker. Each attempt has an exclusive native process container;
/// no retry can start before the previous attempt has retired.
pub struct TunnelSupervisor {
    control: Arc<WorkerControl>,
    worker: Mutex<Worker>,
    wake: OnceLock<thread::Thread>,
}

type WorkerThread = thread::JoinHandle<Result<(), RetirementEvidence>>;

enum Worker {
    Absent,
    Running(WorkerThread),
    Retired,
    Unconfirmed {
        _thread: Option<WorkerThread>,
        _evidence: Option<RetirementEvidence>,
    },
}

struct WorkerControl {
    // The stop bit and diagnostic share an atomic so a worker publication
    // cannot race past a nonblocking stop request.
    status: AtomicU8,
    fault: Arc<AtomicBool>,
    live_only: bool,
}

enum RetirementEvidence {
    Attempt {
        _attempt: Box<Attempt>,
    },
    #[cfg(unix)]
    Startup {
        _error: crate::runtime::StartupRetirementUnconfirmed,
    },
}

struct Attempt {
    owner: RuntimeOwner,
    child: Child,
    stderr: Option<thread::JoinHandle<()>>,
}

impl TunnelSupervisor {
    fn new(diagnostic: TunnelDiagnostic, fault: Arc<AtomicBool>, live_only: bool) -> Arc<Self> {
        Arc::new(Self {
            control: Arc::new(WorkerControl {
                status: AtomicU8::new(diagnostic as u8),
                fault,
                live_only,
            }),
            worker: Mutex::new(Worker::Absent),
            wake: OnceLock::new(),
        })
    }

    /// No SSH transport is active. Used by Local mode, where node
    /// supervision is owned separately.
    pub fn inactive() -> Arc<Self> {
        Self::new(TunnelDiagnostic::External, Arc::default(), false)
    }

    /// External/manual mode: Imp owns no process. Kept for compatibility.
    pub fn external() -> Arc<Self> {
        eprintln!("imp: external tunnel mode; no SSH child");
        Self::inactive()
    }

    /// Direct WSS mode: Imp owns no SSH process or local forward.
    pub fn direct() -> Arc<Self> {
        eprintln!("imp: direct WSS mode; no SSH child");
        Self::new(TunnelDiagnostic::Direct, Arc::default(), false)
    }

    /// Managed mode: spawn and supervise `ssh` in the background. Imp
    /// never kills whatever already owns the local port. An existing usable
    /// relay endpoint is adopted - reported, monitored, and left alone - and
    /// the worker takes the forward over only once that endpoint is gone and
    /// the port is free again. An unrelated listener at startup is a refusal:
    /// no child, no supervision.
    pub(crate) fn managed_startup(
        destination: ManagedDestination,
        local_port: u16,
        fault: Arc<AtomicBool>,
    ) -> Arc<Self> {
        if matches!(&destination, ManagedDestination::Alias(alias) if alias.trim().is_empty()) {
            let supervisor = Self::new(TunnelDiagnostic::SshUnavailable, fault, false);
            eprintln!("imp: managed tunnel requires a non-empty sshTarget");
            return supervisor;
        }
        Self::startup_command(ssh_command(&destination, local_port), local_port, fault)
    }

    #[cfg(test)]
    fn managed(destination: ManagedDestination, local_port: u16) -> Arc<Self> {
        Self::managed_startup(destination, local_port, Arc::default())
    }

    #[allow(dead_code)] // Used by the acceptance harness's copy of this module.
    pub(crate) fn managed_command(command: Command, local_port: u16) -> Arc<Self> {
        Self::startup_command(command, local_port, Arc::default())
    }

    fn startup_command(command: Command, local_port: u16, fault: Arc<AtomicBool>) -> Arc<Self> {
        let supervisor = Self::new(TunnelDiagnostic::Reconnecting, fault, false);

        if probe_relay_healthz(local_port) {
            // Classified here so the diagnostic is already accurate when this
            // returns; the worker re-probes and owns it from then on.
            supervisor
                .control
                .publish(TunnelDiagnostic::ExternalPortInUse);
        } else if probe_open(local_port) {
            supervisor
                .control
                .publish(TunnelDiagnostic::LocalPortUnavailable);
            eprintln!("imp: local port 127.0.0.1:{local_port} is unavailable");
            return supervisor;
        }

        if let Err(error) = supervisor.start_worker(move |control| {
            control.run(local_port, || Attempt::spawn(&command, control))
        }) {
            eprintln!("imp: failed to start SSH supervisor: {error}");
            supervisor.control.publish(TunnelDiagnostic::SshUnavailable);
        }
        supervisor
    }

    /// Prepares a worker without probing the port or starting SSH until commit.
    pub(crate) fn prepare_live(
        destination: ManagedDestination,
        local_port: u16,
        fault: Arc<AtomicBool>,
    ) -> io::Result<(Arc<Self>, Sender<()>)> {
        if matches!(&destination, ManagedDestination::Alias(alias) if alias.trim().is_empty()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty SSH target",
            ));
        }
        Self::prepare_live_command(ssh_command(&destination, local_port), local_port, fault)
    }

    pub(crate) fn prepare_live_command(
        command: Command,
        local_port: u16,
        fault: Arc<AtomicBool>,
    ) -> io::Result<(Arc<Self>, Sender<()>)> {
        let supervisor = Self::new(TunnelDiagnostic::Reconnecting, fault, true);
        let (commit, launch) = mpsc::channel();
        supervisor.start_worker(move |control| {
            while !control.stopped() {
                match launch.recv_timeout(POLL_INTERVAL) {
                    Ok(()) => {
                        drop(launch);
                        return control.run(local_port, || Attempt::spawn(&command, control));
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
            Ok(())
        })?;
        Ok((supervisor, commit))
    }

    pub fn status(&self) -> TunnelStatus {
        TunnelStatus {
            diagnostic: TunnelDiagnostic::from_worker_status(
                self.control.status.load(Ordering::Acquire),
            ),
        }
    }

    pub(crate) fn owns_forward(&self) -> bool {
        self.status().diagnostic == TunnelDiagnostic::Live
    }

    pub(crate) fn permits_gameplay(&self) -> bool {
        let status = self.control.status.load(Ordering::Acquire);
        (!self.control.live_only || status == TunnelDiagnostic::Live as u8)
            && status & STOPPED == 0
            && !self.control.fault.load(Ordering::Acquire)
    }

    fn start_worker(
        &self,
        run: impl FnOnce(&WorkerControl) -> Result<(), RetirementEvidence> + Send + 'static,
    ) -> io::Result<()> {
        let control = Arc::clone(&self.control);
        let handle = thread::Builder::new()
            .name("imp-ssh".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| run(&control)));
                if !matches!(&result, Ok(Ok(()))) {
                    control.fault.store(true, Ordering::Release);
                    control.publish(TunnelDiagnostic::SshUnavailable);
                    eprintln!("imp: managed SSH retirement could not be confirmed");
                }
                match result {
                    Ok(result) => result,
                    Err(panic) => resume_unwind(panic),
                }
            })?;
        let _ = self.wake.set(handle.thread().clone());
        *self.worker.lock() = Worker::Running(handle);
        Ok(())
    }

    pub fn shutdown(&self) -> Retirement {
        self.shutdown_until(Instant::now() + ROUTE_RETIREMENT)
    }

    pub(crate) fn shutdown_until(&self, deadline: Instant) -> Retirement {
        let deadline = deadline.min(Instant::now() + ROUTE_RETIREMENT);
        self.request_stop();
        if confirm_retirement(deadline, || {
            let mut worker = self.worker.lock();
            match &*worker {
                Worker::Absent | Worker::Retired => return Ok(true),
                Worker::Unconfirmed { .. } => {
                    return Err(io::Error::other("managed SSH retirement unconfirmed"));
                }
                Worker::Running(handle) if !handle.is_finished() => return Ok(false),
                Worker::Running(_) => {}
            }
            let Worker::Running(handle) = std::mem::replace(&mut *worker, Worker::Retired) else {
                unreachable!()
            };
            match handle.join() {
                Ok(Ok(())) => {
                    self.control.finish(TunnelDiagnostic::Down);
                    Ok(true)
                }
                outcome => {
                    self.control.fault.store(true, Ordering::Release);
                    *worker = Worker::Unconfirmed {
                        _thread: None,
                        _evidence: outcome.ok().and_then(Result::err),
                    };
                    Err(io::Error::other("managed SSH retirement unconfirmed"))
                }
            }
        }) {
            return Retirement::Confirmed;
        }

        let mut worker = self.worker.lock();
        match &mut *worker {
            Worker::Absent | Worker::Retired => return Retirement::Confirmed,
            Worker::Unconfirmed { .. } => {}
            Worker::Running(_) => {
                let Worker::Running(handle) = std::mem::replace(&mut *worker, Worker::Retired)
                else {
                    unreachable!()
                };
                *worker = Worker::Unconfirmed {
                    _thread: Some(handle),
                    _evidence: None,
                };
            }
        }
        self.control.fault.store(true, Ordering::Release);
        self.control.finish(TunnelDiagnostic::SshUnavailable);
        Retirement::Unconfirmed
    }

    /// Requests cancellation without joining or waiting for process retirement.
    pub(crate) fn request_stop(&self) {
        self.control.status.fetch_or(STOPPED, Ordering::AcqRel);
        if let Some(worker) = self.wake.get() {
            worker.unpark();
        }
    }
}

impl Drop for TunnelSupervisor {
    fn drop(&mut self) {
        self.request_stop();
    }
}

impl WorkerControl {
    fn stopped(&self) -> bool {
        self.status.load(Ordering::Acquire) & STOPPED != 0 || self.fault.load(Ordering::Acquire)
    }

    fn check_running(&self) -> io::Result<()> {
        if self.stopped() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }

    fn publish(&self, diagnostic: TunnelDiagnostic) {
        let _ = self
            .status
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |status| {
                (status & STOPPED == 0).then_some(diagnostic as u8)
            });
    }

    fn finish(&self, diagnostic: TunnelDiagnostic) {
        self.status
            .store(STOPPED | diagnostic as u8, Ordering::Release);
    }

    fn run(
        &self,
        local_port: u16,
        spawn: impl Fn() -> io::Result<Attempt>,
    ) -> Result<(), RetirementEvidence> {
        let mut backoff = INITIAL_BACKOFF;
        while !self.stopped() {
            self.await_free_local_port(local_port);
            if self.stopped() {
                break;
            }
            self.publish(TunnelDiagnostic::Reconnecting);
            eprintln!("imp: SSH tunnel starting on 127.0.0.1:{local_port}");

            match spawn() {
                Ok(mut attempt) => {
                    let ready = self.wait_for_ready(&mut attempt.child, local_port);
                    if ready {
                        eprintln!("imp: SSH tunnel established");
                        backoff = INITIAL_BACKOFF;
                        self.publish(TunnelDiagnostic::Live);
                        while !self.stopped() && matches!(attempt.child.try_wait(), Ok(None)) {
                            self.pause(POLL_INTERVAL);
                        }
                    }
                    self.publish(TunnelDiagnostic::SshUnavailable);
                    attempt.retire(Instant::now() + ATTEMPT_RETIREMENT)?;
                }
                Err(error) => {
                    #[cfg(unix)]
                    let error =
                        match error.downcast::<crate::runtime::StartupRetirementUnconfirmed>() {
                            Ok(error) => return Err(RetirementEvidence::Startup { _error: error }),
                            Err(error) => error,
                        };
                    if !self.stopped() {
                        eprintln!("imp: SSH tunnel failed to start: {error}");
                        self.publish(TunnelDiagnostic::SshUnavailable);
                    }
                }
            }

            self.pause(backoff);
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
        Ok(())
    }

    /// Only startup watches a pre-existing relay's health. A live-selected
    /// route waits for an occupied port without talking to its owner.
    fn await_free_local_port(&self, local_port: u16) {
        let mut reported: Option<LocalPortState> = None;
        while !self.stopped() {
            let state = if !self.live_only {
                classify_local_port(local_port)
            } else if !forward_port_free(local_port) {
                LocalPortState::Foreign
            } else {
                LocalPortState::Free
            };
            let previous = reported.replace(state);
            let changed = previous != Some(state);
            match state {
                LocalPortState::RelayEndpoint => {
                    if changed {
                        eprintln!("imp: using existing Imp relay on 127.0.0.1:{local_port}");
                    }
                    self.publish(TunnelDiagnostic::ExternalPortInUse);
                }
                LocalPortState::Foreign => {
                    if changed {
                        eprintln!("imp: local port 127.0.0.1:{local_port} is unavailable");
                    }
                    self.publish(TunnelDiagnostic::LocalPortUnavailable);
                }
                LocalPortState::Free => {
                    if previous.is_some() {
                        eprintln!("imp: 127.0.0.1:{local_port} is free again");
                    }
                    return;
                }
            }
            self.pause(PORT_WATCH_INTERVAL);
        }
    }

    /// A loopback connection while the child is alive is readiness evidence,
    /// not attribution of the listener or any gameplay connection to ssh.
    fn wait_for_ready(&self, child: &mut Child, local_port: u16) -> bool {
        let deadline = Instant::now() + READY_TIMEOUT;
        while !self.stopped() && Instant::now() < deadline {
            if !matches!(child.try_wait(), Ok(None)) {
                return false;
            }
            if probe_open(local_port) {
                return true;
            }
            self.pause(POLL_INTERVAL);
        }
        false
    }

    fn pause(&self, duration: Duration) {
        let deadline = Instant::now() + duration;
        while !self.stopped() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            thread::park_timeout(left);
        }
    }
}

fn local_addr(local_port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], local_port))
}

/// Tests whether loopback can be bound without sending anything to a listener.
pub(crate) fn forward_port_free(local_port: u16) -> bool {
    TcpListener::bind(local_addr(local_port)).is_ok()
}

/// What the local port looked like in one watch cycle. The probes are ordered
/// here, once, so a caller never has to sequence them itself - and never
/// publishes an intermediate answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LocalPortState {
    /// Held by something that answers like a usable Imp relay.
    RelayEndpoint,
    /// Held by something else; not ours to bind over or kill.
    Foreign,
    /// Nothing is listening; managed mode may take the forward.
    Free,
}

pub(crate) fn classify_local_port(local_port: u16) -> LocalPortState {
    if probe_relay_healthz(local_port) {
        LocalPortState::RelayEndpoint
    } else if probe_open(local_port) {
        LocalPortState::Foreign
    } else {
        LocalPortState::Free
    }
}

/// True if something already accepts connections on the local port.
pub(crate) fn probe_open(local_port: u16) -> bool {
    TcpStream::connect_timeout(&local_addr(local_port), CONNECT_PROBE_TIMEOUT).is_ok()
}

/// Best-effort bounded HTTP/JSON probe of one loopback `/healthz` endpoint.
///
/// The service-specific probes below validate the returned JSON shape. Keeping
/// transport/framing here preserves the existing segmented-response handling
/// for both relay and gateway health checks.
fn probe_healthz_json(local_port: u16) -> Option<serde_json::Value> {
    use std::io::{Read, Write};

    let Ok(mut stream) = TcpStream::connect_timeout(&local_addr(local_port), CONNECT_PROBE_TIMEOUT)
    else {
        return None;
    };

    let deadline = Instant::now() + HEALTH_RESPONSE_TIMEOUT;
    stream
        .set_write_timeout(Some(HEALTH_RESPONSE_TIMEOUT))
        .ok()?;
    let request = format!(
        "GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{local_port}\r\nConnection: close\r\n\r\n"
    );

    if stream.write_all(request.as_bytes()).is_err() {
        return None;
    }

    // Read to EOF within one overall deadline rather than giving up on the
    // first short read: a tunnelled endpoint may answer in several segments.
    let mut response = Vec::new();
    let mut chunk = [0u8; 512];
    while response.len() < HEALTH_RESPONSE_BYTES {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };

        if stream.set_read_timeout(Some(remaining)).is_err() {
            return None;
        }

        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => response.extend_from_slice(&chunk[..read]),
        }
    }

    let body_start = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")?;

    let headers = &response[..body_start];
    if !(headers.starts_with(b"HTTP/1.1 200") || headers.starts_with(b"HTTP/1.0 200")) {
        return None;
    }

    serde_json::from_slice::<serde_json::Value>(&response[body_start + 4..]).ok()
}

/// True only when the local `/healthz` response has the established Imp relay
/// health shape.
pub(crate) fn probe_relay_healthz(local_port: u16) -> bool {
    let Some(health) = probe_healthz_json(local_port) else {
        return false;
    };

    matches!(
        health.get("feed").and_then(serde_json::Value::as_str),
        Some("down" | "stale" | "live")
    ) && health
        .get("producer_count")
        .and_then(serde_json::Value::as_u64)
        .is_some()
        && health
            .get("has_snapshot")
            .and_then(serde_json::Value::as_bool)
            .is_some()
        && health
            .get("seq")
            .is_some_and(|seq| seq.is_null() || seq.as_u64().is_some())
}

/// True only when the local `/healthz` response has the deliberately minimal
/// authenticated-gateway shape.
///
/// Gateway health contains no credential or relay information, so this proves
/// service identity only. It must never be used to authorize adoption of an
/// already-running gateway process.
pub(crate) fn probe_gateway_healthz(local_port: u16) -> bool {
    let Some(health) = probe_healthz_json(local_port) else {
        return false;
    };
    let Some(object) = health.as_object() else {
        return false;
    };

    object.len() == 1 && object.get("status").and_then(serde_json::Value::as_str) == Some("ok")
}

pub(crate) fn ssh_command(destination: &ManagedDestination, local_port: u16) -> Command {
    let mut command = Command::new("ssh");
    command
        .arg("-N")
        .arg("-T")
        .arg("-S")
        .arg("none")
        .arg("-o")
        .arg("ForkAfterAuthentication=no")
        .arg("-o")
        .arg("BatchMode=yes")
        .arg("-o")
        .arg("ExitOnForwardFailure=yes")
        .arg("-o")
        .arg("ServerAliveInterval=15")
        .arg("-o")
        .arg("ServerAliveCountMax=3")
        .arg("-L")
        .arg(format!("127.0.0.1:{local_port}:127.0.0.1:{NODE_PORT}"));
    if matches!(destination, ManagedDestination::Server(_)) {
        strict_host_key_args(&mut command);
    }
    ssh_destination_args(&mut command, destination);
    command
}

pub(crate) fn strict_host_key_args(command: &mut Command) {
    command.args([
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "UpdateHostKeys=no",
        "-o",
        "VerifyHostKeyDNS=no",
        "-o",
        "NoHostAuthenticationForLocalhost=no",
    ]);
}

pub(crate) fn ssh_destination_args(command: &mut Command, destination: &ManagedDestination) {
    let host = match destination {
        ManagedDestination::Alias(alias) => alias,
        ManagedDestination::Server(destination) => {
            command.args(["-l", &destination.username]);
            if let Some(port) = destination.port {
                command.arg("-p").arg(port.to_string());
            }
            &destination.host
        }
    };
    command.arg("--").arg(host);
}

impl Attempt {
    fn spawn(command: &Command, control: &WorkerControl) -> io::Result<Self> {
        let owner = RuntimeOwner::new()?;
        let mut child = owner.spawn_interruptible(
            command.get_program(),
            command.get_args(),
            RuntimeStdout::Null,
            &|| control.check_running(),
        )?;
        eprintln!("imp: owned SSH pid={}", child.id());
        let stderr = child.stderr.take().and_then(|pipe| {
            thread::Builder::new()
                .name("imp-ssh-stderr".into())
                .spawn(move || drain_stderr(pipe))
                .ok()
        });
        Ok(Self {
            owner,
            child,
            stderr,
        })
    }

    fn retire(mut self, deadline: Instant) -> Result<(), RetirementEvidence> {
        let retired = if matches!(self.owner.tree_retired(&mut self.child), Ok(true)) {
            true
        } else if self.owner.begin_tree_retirement(&mut self.child).is_ok() {
            confirm_retirement(deadline, || self.owner.tree_retired(&mut self.child))
        } else {
            matches!(self.owner.tree_retired(&mut self.child), Ok(true))
        };
        if retired
            && confirm_retirement(deadline, || {
                Ok(self
                    .stderr
                    .as_ref()
                    .is_none_or(thread::JoinHandle::is_finished))
            })
        {
            if let Some(stderr) = self.stderr.take() {
                // A panicked reader has unwound and released its pipe too.
                let _ = stderr.join();
            }
            Ok(())
        } else {
            Err(RetirementEvidence::Attempt {
                _attempt: Box::new(self),
            })
        }
    }
}

/// Drains the entire pipe so OpenSSH can never block on stderr, retaining
/// only a bounded tail for failure diagnostics.
fn drain_stderr(mut stderr: std::fs::File) {
    let mut tail = VecDeque::with_capacity(STDERR_TAIL_BYTES);
    let mut chunk = [0u8; 512];
    loop {
        match stderr.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                for byte in &chunk[..read] {
                    if tail.len() == STDERR_TAIL_BYTES {
                        tail.pop_front();
                    }
                    tail.push_back(*byte);
                }
            }
        }
    }

    let bytes = tail.into_iter().collect::<Vec<_>>();
    for line in String::from_utf8_lossy(&bytes).lines() {
        eprintln!("imp: ssh: {line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tunnel_config::SshDestination;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn legacy_ssh_argv_preserves_the_alias_and_its_host_key_policy() {
        let command = ssh_command(&ManagedDestination::Alias("existing-alias".into()), 9876);

        assert_eq!(command.get_program(), "ssh");
        assert!(command.get_args().eq([
            "-N",
            "-T",
            "-S",
            "none",
            "-o",
            "ForkAfterAuthentication=no",
            "-o",
            "BatchMode=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
            "-L",
            "127.0.0.1:9876:127.0.0.1:8787",
            "--",
            "existing-alias",
        ]));
    }

    #[test]
    fn structured_ssh_argv_separates_host_user_and_optional_port() {
        let alias = ssh_command(&ManagedDestination::Alias("existing-alias".into()), 9876);
        for port in [Some(2222), None] {
            let command = ssh_command(
                &ManagedDestination::Server(SshDestination {
                    host: "2001:db8::1".into(),
                    username: "_player".into(),
                    port,
                }),
                9876,
            );
            let mut args = command.get_args();
            let common = alias.get_args().len() - 2;
            assert!(args.by_ref().take(common).eq(alias.get_args().take(common)));
            assert!(args.by_ref().take(10).eq([
                "-o",
                "StrictHostKeyChecking=yes",
                "-o",
                "UpdateHostKeys=no",
                "-o",
                "VerifyHostKeyDNS=no",
                "-o",
                "NoHostAuthenticationForLocalhost=no",
                "-l",
                "_player",
            ]));
            if port.is_some() {
                assert!(args.by_ref().take(2).eq(["-p", "2222"]));
            }
            assert!(args.eq(["--", "2001:db8::1"]));
        }
    }

    #[test]
    fn external_mode_owns_no_child() {
        let supervisor = TunnelSupervisor::external();

        assert_eq!(supervisor.status().diagnostic, TunnelDiagnostic::External);
        supervisor.shutdown(); // no-op; must not panic without a child
    }

    #[test]
    fn direct_mode_owns_no_ssh_child() {
        let supervisor = TunnelSupervisor::direct();

        assert_eq!(supervisor.status().diagnostic, TunnelDiagnostic::Direct);

        supervisor.shutdown();

        assert_eq!(supervisor.status().diagnostic, TunnelDiagnostic::Direct);
    }

    #[test]
    fn managed_mode_never_kills_a_pre_existing_listener_on_the_local_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let accept_thread = thread::spawn(move || {
            for _ in 0..3 {
                let _ = listener.accept();
            }
        });

        let supervisor = TunnelSupervisor::managed(
            ManagedDestination::Alias("unreachable-alias-for-test".into()),
            port,
        );
        let status = supervisor.status();

        assert_eq!(status.diagnostic, TunnelDiagnostic::LocalPortUnavailable);
        assert!(
            matches!(*supervisor.worker.lock(), Worker::Absent),
            "no child should have been spawned"
        );
        supervisor.shutdown();
        drop(TcpStream::connect(("127.0.0.1", port)));
        let _ = accept_thread.join();
    }

    const RELAY_HEALTHZ: &str = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"feed\":\"down\",\"producer_count\":0,\"has_snapshot\":false,\"seq\":null}";
    const RELAY_HEALTHZ_HEAD: &str = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
    const STALE_RELAY_BODY: &str =
        "{\"feed\":\"stale\",\"producer_count\":1,\"has_snapshot\":true,\"seq\":7}";
    const GATEWAY_HEALTHZ: &str = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}";
    const GATEWAY_HEALTHZ_HEAD: &str = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
    const GATEWAY_HEALTHZ_BODY: &str = "{\"status\":\"ok\"}";
    const GENERIC_STATUS_OK: &str =
        "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"status\":\"ok\",\"extra\":true}";
    const NOT_A_RELAY: &str = "HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\nnope";
    /// Long enough that headers and body cannot land in one read.
    const SEGMENT_GAP: Duration = Duration::from_millis(150);

    #[derive(Clone, Copy)]
    enum Reply {
        /// One write, as a loopback relay answers.
        Whole(&'static str),
        /// Headers then body, as a relay behind an SSH forward may arrive.
        Segmented(&'static str, &'static str),
        /// Accepts and then answers nothing, holding the connection open.
        Stall,
    }

    /// A loopback listener standing in for a process Imp does not own.
    /// It answers every request with the current reply, so a test can change
    /// how an adopted endpoint behaves without releasing the port: the port
    /// stays occupied throughout, leaving no window in which a takeover could
    /// race the test.
    struct ForeignListener {
        port: u16,
        reply: Arc<Mutex<Reply>>,
        requests: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
        server: Option<thread::JoinHandle<()>>,
    }

    impl ForeignListener {
        fn start(body: &'static str) -> Self {
            Self::slow(body, Duration::ZERO)
        }

        /// Answers after `delay`, standing in for an endpoint reached through
        /// an SSH forward rather than on loopback.
        fn slow(body: &'static str, delay: Duration) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let reply = Arc::new(Mutex::new(Reply::Whole(body)));
            let requests = Arc::new(AtomicUsize::new(0));
            let stop = Arc::new(AtomicBool::new(false));
            let replies = Arc::clone(&reply);
            let served = Arc::clone(&requests);
            let serving = Arc::clone(&stop);
            let server = thread::spawn(move || {
                use std::io::{Read, Write};
                while !serving.load(Ordering::SeqCst) {
                    let Ok((mut stream, _)) = listener.accept() else {
                        thread::sleep(Duration::from_millis(20));
                        continue;
                    };
                    stream.set_nonblocking(false).unwrap();
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                    let _ = stream.read(&mut [0u8; 512]);
                    let reply = *replies.lock();
                    served.fetch_add(1, Ordering::SeqCst);
                    thread::sleep(delay);
                    match reply {
                        Reply::Whole(body) => {
                            let _ = stream.write_all(body.as_bytes());
                        }
                        Reply::Segmented(head, body) => {
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.flush();
                            thread::sleep(SEGMENT_GAP);
                            let _ = stream.write_all(body.as_bytes());
                        }
                        Reply::Stall => {
                            while !serving.load(Ordering::SeqCst) {
                                thread::sleep(Duration::from_millis(20));
                            }
                        }
                    }
                }
            });
            Self {
                port,
                reply,
                requests,
                stop,
                server: Some(server),
            }
        }

        fn reply(&self, reply: Reply) {
            *self.reply.lock() = reply;
        }

        /// How many requests this listener has read so far; lets a test wait
        /// for a probe to be in flight instead of sleeping for one.
        fn requests(&self) -> usize {
            self.requests.load(Ordering::SeqCst)
        }

        /// Releases the port, as a vanishing relay endpoint would.
        fn stop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(server) = self.server.take() {
                server.join().unwrap();
            }
        }
    }

    impl Drop for ForeignListener {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn wait_for_diagnostic(
        supervisor: &TunnelSupervisor,
        wanted: TunnelDiagnostic,
        timeout: Duration,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if supervisor.status().diagnostic == wanted {
                return true;
            }
            thread::sleep(Duration::from_millis(25));
        }
        false
    }

    #[test]
    fn managed_mode_adopts_an_existing_relay_endpoint_without_owning_it() {
        let relay = ForeignListener::start(RELAY_HEALTHZ);

        let supervisor = TunnelSupervisor::managed(
            ManagedDestination::Alias("definitely-not-a-configured-host".into()),
            relay.port,
        );

        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::ExternalPortInUse
        );
        thread::sleep(PORT_WATCH_INTERVAL * 2 + POLL_INTERVAL);
        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::ExternalPortInUse,
            "a healthy endpoint stays adopted across watch cycles"
        );
        assert!(
            probe_relay_healthz(relay.port),
            "the external endpoint must be left running"
        );

        supervisor.shutdown();
    }

    #[test]
    fn classify_local_port_distinguishes_a_relay_a_foreign_owner_and_a_free_port() {
        let relay = ForeignListener::start(RELAY_HEALTHZ);
        for _ in 0..5 {
            assert_eq!(
                classify_local_port(relay.port),
                LocalPortState::RelayEndpoint,
                "a healthy endpoint classifies the same way every cycle"
            );
        }

        relay.reply(Reply::Whole(NOT_A_RELAY));
        assert_eq!(classify_local_port(relay.port), LocalPortState::Foreign);

        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let free_port = free.local_addr().unwrap().port();
        drop(free);
        assert_eq!(classify_local_port(free_port), LocalPortState::Free);
    }

    #[test]
    fn a_segmented_stale_health_response_is_still_a_relay_endpoint() {
        let relay = ForeignListener::start(RELAY_HEALTHZ);
        relay.reply(Reply::Segmented(RELAY_HEALTHZ_HEAD, STALE_RELAY_BODY));

        assert_eq!(
            classify_local_port(relay.port),
            LocalPortState::RelayEndpoint,
            "headers and body in separate reads, and a stale feed, are both still an adoptable relay"
        );
    }

    #[test]
    fn gateway_health_probe_accepts_only_gateway_shape() {
        let endpoint = ForeignListener::start(GATEWAY_HEALTHZ);

        assert!(probe_gateway_healthz(endpoint.port));
        assert!(!probe_relay_healthz(endpoint.port));

        endpoint.reply(Reply::Whole(RELAY_HEALTHZ));
        assert!(!probe_gateway_healthz(endpoint.port));
        assert!(probe_relay_healthz(endpoint.port));

        endpoint.reply(Reply::Whole(GENERIC_STATUS_OK));
        assert!(
            !probe_gateway_healthz(endpoint.port),
            "a generic service returning status=ok must not identify as the Imp gateway"
        );

        endpoint.reply(Reply::Whole(NOT_A_RELAY));
        assert!(!probe_gateway_healthz(endpoint.port));
    }

    #[test]
    fn segmented_gateway_health_response_is_accepted() {
        let endpoint = ForeignListener::start(GATEWAY_HEALTHZ);
        endpoint.reply(Reply::Segmented(GATEWAY_HEALTHZ_HEAD, GATEWAY_HEALTHZ_BODY));

        assert!(
            probe_gateway_healthz(endpoint.port),
            "gateway health must tolerate headers and body arriving separately"
        );
    }

    #[test]
    fn shutdown_during_a_stalled_health_read_stays_within_the_probe_bound() {
        let relay = ForeignListener::start(RELAY_HEALTHZ);
        let supervisor = TunnelSupervisor::managed(
            ManagedDestination::Alias("definitely-not-a-configured-host".into()),
            relay.port,
        );
        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::ExternalPortInUse
        );

        // Wait for a probe the listener has read but will never answer, so
        // shutdown lands squarely inside an outstanding health read.
        relay.reply(Reply::Stall);
        let before = relay.requests();
        while relay.requests() == before {
            thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(supervisor.shutdown(), Retirement::Confirmed);
        assert_eq!(supervisor.status().diagnostic, TunnelDiagnostic::Down);
        assert!(
            TcpStream::connect(("127.0.0.1", relay.port)).is_ok(),
            "the external listener must be left running"
        );
    }

    #[test]
    fn a_slow_adopted_endpoint_never_reports_a_transient_conflict() {
        // Answers well past the connect-probe window, like a relay reached
        // through an SSH forward: slow is not the same as foreign.
        let relay = ForeignListener::slow(RELAY_HEALTHZ, Duration::from_millis(800));
        assert_eq!(
            classify_local_port(relay.port),
            LocalPortState::RelayEndpoint
        );

        let supervisor = TunnelSupervisor::managed(
            ManagedDestination::Alias("definitely-not-a-configured-host".into()),
            relay.port,
        );

        let deadline = Instant::now() + PORT_WATCH_INTERVAL * 2;
        while Instant::now() < deadline {
            assert_eq!(
                supervisor.status().diagnostic,
                TunnelDiagnostic::ExternalPortInUse,
                "a healthy adopted endpoint must stay adopted, never flap to a conflict"
            );
            thread::sleep(Duration::from_millis(10));
        }

        supervisor.shutdown();
    }

    #[test]
    fn managed_mode_takes_over_after_the_adopted_endpoint_disappears() {
        let mut relay = ForeignListener::start(RELAY_HEALTHZ);
        let supervisor = TunnelSupervisor::managed(
            ManagedDestination::Alias("definitely-not-a-configured-host".into()),
            relay.port,
        );
        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::ExternalPortInUse
        );

        relay.stop(); // the pre-existing forward goes away, e.g. a VPS reboot

        // The same supervisor, never reconstructed, must leave the adopted
        // state and start its own child. The target is deliberately
        // unresolvable, so the attempt fails fast instead of needing real
        // infrastructure - reaching `SshUnavailable` proves it spawned.
        let took_over = wait_for_diagnostic(
            &supervisor,
            TunnelDiagnostic::SshUnavailable,
            Duration::from_secs(10),
        );
        supervisor.shutdown();

        assert!(
            took_over,
            "managed mode must take the forward over without an application restart"
        );
    }

    #[test]
    fn managed_mode_never_takes_over_a_port_another_process_still_holds() {
        let relay = ForeignListener::start(RELAY_HEALTHZ);
        let supervisor = TunnelSupervisor::managed(
            ManagedDestination::Alias("definitely-not-a-configured-host".into()),
            relay.port,
        );
        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::ExternalPortInUse
        );

        relay.reply(Reply::Whole(NOT_A_RELAY)); // still bound; no longer a usable relay

        assert!(wait_for_diagnostic(
            &supervisor,
            TunnelDiagnostic::LocalPortUnavailable,
            Duration::from_secs(5)
        ));
        thread::sleep(PORT_WATCH_INTERVAL + POLL_INTERVAL);
        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::LocalPortUnavailable,
            "an occupied port never becomes ours"
        );
        assert!(
            TcpStream::connect(("127.0.0.1", relay.port)).is_ok(),
            "the owning listener must be left alone"
        );

        supervisor.shutdown();
    }

    #[test]
    fn shutdown_while_monitoring_an_adopted_endpoint_is_prompt_and_leaves_it_running() {
        let relay = ForeignListener::start(RELAY_HEALTHZ);
        let supervisor = TunnelSupervisor::managed(
            ManagedDestination::Alias("definitely-not-a-configured-host".into()),
            relay.port,
        );
        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::ExternalPortInUse
        );

        assert_eq!(supervisor.shutdown(), Retirement::Confirmed);
        assert_eq!(supervisor.shutdown(), Retirement::Confirmed);
        assert_eq!(supervisor.status().diagnostic, TunnelDiagnostic::Down);
        assert!(
            probe_relay_healthz(relay.port),
            "shutdown must not touch the external endpoint"
        );
    }

    #[test]
    fn managed_mode_reports_ssh_unavailable_for_an_unreachable_target() {
        // A local port that is genuinely free, and a target ssh(1) itself
        // will refuse (bad alias). Exercises the failure/backoff path
        // without depending on real network access.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener); // release the port; ssh should fail to reach the alias, not the bind

        let supervisor = TunnelSupervisor::managed(
            ManagedDestination::Alias("definitely-not-a-configured-host".into()),
            port,
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_unavailable = false;
        while Instant::now() < deadline {
            if supervisor.status().diagnostic == TunnelDiagnostic::SshUnavailable {
                saw_unavailable = true;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        supervisor.shutdown();

        assert!(
            saw_unavailable,
            "expected SshUnavailable after ssh could not reach the alias"
        );
    }

    #[test]
    fn retirement_fences_startup_and_late_status() {
        gated_startup(false);
    }

    #[test]
    fn timeout_latches_even_after_the_original_worker_stops() {
        gated_startup(true);
    }

    #[test]
    fn live_worker_waits_for_commit_and_does_not_adopt_or_probe_an_occupied_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let (supervisor, commit) = TunnelSupervisor::prepare_live(
            ManagedDestination::Alias("test-alias".into()),
            listener.local_addr().unwrap().port(),
            Arc::default(),
        )
        .unwrap();
        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::Reconnecting
        );
        assert!(!supervisor.permits_gameplay());
        commit.send(()).unwrap();
        assert!(confirm_retirement(
            Instant::now() + Duration::from_secs(5),
            || Ok(supervisor.status().diagnostic == TunnelDiagnostic::LocalPortUnavailable)
        ));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(!supervisor.owns_forward());
        assert!(!supervisor.permits_gameplay());
        assert_eq!(supervisor.shutdown(), Retirement::Confirmed);
    }

    #[test]
    fn prepared_worker_retires_when_commit_is_dropped_or_stop_is_requested() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        for request_stop in [false, true] {
            let (supervisor, commit) = TunnelSupervisor::prepare_live(
                ManagedDestination::Alias("test-alias".into()),
                listener.local_addr().unwrap().port(),
                Arc::default(),
            )
            .unwrap();
            if request_stop {
                supervisor.request_stop();
                let _ = commit.send(());
            } else {
                drop(commit);
            }
            assert!(confirm_retirement(
                Instant::now() + Duration::from_secs(5),
                || Ok(matches!(
                    &*supervisor.worker.lock(),
                    Worker::Running(handle) if handle.is_finished()
                ))
            ));
            assert_eq!(
                supervisor.status().diagnostic,
                TunnelDiagnostic::Reconnecting
            );
            assert_eq!(supervisor.shutdown(), Retirement::Confirmed);
        }
    }

    #[test]
    fn gameplay_keeps_startup_compatibility_but_requires_live_after_selection() {
        let fault = Arc::new(AtomicBool::new(false));
        let startup = TunnelSupervisor::new(
            TunnelDiagnostic::ExternalPortInUse,
            Arc::clone(&fault),
            false,
        );
        let live = TunnelSupervisor::new(TunnelDiagnostic::Reconnecting, Arc::clone(&fault), true);
        assert!(startup.permits_gameplay());
        assert!(!startup.owns_forward());
        assert!(!live.permits_gameplay());
        live.control.publish(TunnelDiagnostic::Live);
        assert!(live.owns_forward());
        assert!(live.permits_gameplay());
        fault.store(true, Ordering::Release);
        assert!(!startup.permits_gameplay());
        assert!(!live.permits_gameplay());
    }

    #[test]
    fn retirement_interrupts_backoff_before_the_next_attempt() {
        let supervisor =
            TunnelSupervisor::new(TunnelDiagnostic::SshUnavailable, Arc::default(), false);
        let (entered, backing_off) = std::sync::mpsc::channel();
        let (retried, attempts) = std::sync::mpsc::channel();
        supervisor
            .start_worker(move |control| {
                entered.send(()).unwrap();
                control.pause(MAX_BACKOFF);
                if control.check_running().is_ok() {
                    retried.send(()).unwrap();
                }
                Ok(())
            })
            .unwrap();
        backing_off.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(supervisor.shutdown(), Retirement::Confirmed);
        assert_eq!(
            attempts.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        );
    }

    #[test]
    fn finished_panicked_worker_does_not_confirm_retirement() {
        let supervisor =
            TunnelSupervisor::new(TunnelDiagnostic::Reconnecting, Arc::default(), false);
        supervisor
            .start_worker(|_| panic!("injected worker panic"))
            .unwrap();
        assert!(confirm_retirement(
            Instant::now() + Duration::from_secs(5),
            || Ok(supervisor.control.fault.load(Ordering::Acquire))
        ));
        assert_eq!(supervisor.shutdown(), Retirement::Unconfirmed);
        assert!(matches!(
            *supervisor.worker.lock(),
            Worker::Unconfirmed {
                _thread: None,
                _evidence: None
            }
        ));
        assert_eq!(supervisor.shutdown(), Retirement::Unconfirmed);
        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::SshUnavailable
        );
    }

    #[test]
    fn completed_tree_without_stderr_completion_retains_attempt() {
        use std::sync::mpsc::channel;

        let timeout = Duration::from_secs(5);
        let supervisor =
            TunnelSupervisor::new(TunnelDiagnostic::Reconnecting, Arc::default(), false);
        let (reader_holds_pipe, held) = channel();
        let (release_reader, release) = channel();
        let (reader_dropped_pipe, closed) = channel();
        supervisor
            .start_worker(move |_| {
                let owner = RuntimeOwner::new().unwrap();
                let executable = std::env::current_exe().unwrap();
                let mut child = owner
                    .spawn(
                        executable.as_os_str(),
                        ["--list"].map(std::ffi::OsStr::new),
                        RuntimeStdout::Null,
                    )
                    .unwrap();
                assert!(
                    confirm_retirement(Instant::now() + timeout, || owner.tree_retired(&mut child))
                );
                let pipe = child.stderr.take().unwrap();
                let stderr = thread::spawn(move || {
                    reader_holds_pipe.send(()).unwrap();
                    let _ = release.recv_timeout(timeout);
                    drop(pipe);
                    reader_dropped_pipe.send(()).unwrap();
                });
                held.recv_timeout(timeout).unwrap();
                Attempt {
                    owner,
                    child,
                    stderr: Some(stderr),
                }
                .retire(Instant::now())
            })
            .unwrap();
        assert_eq!(supervisor.shutdown(), Retirement::Unconfirmed);
        assert!(supervisor.control.fault.load(Ordering::Acquire));
        assert!(matches!(
            *supervisor.worker.lock(),
            Worker::Unconfirmed {
                _thread: None,
                _evidence: Some(RetirementEvidence::Attempt { .. })
            }
        ));
        release_reader.send(()).unwrap();
        closed.recv_timeout(timeout).unwrap();
        assert_eq!(supervisor.shutdown(), Retirement::Unconfirmed);
    }

    fn gated_startup(force_timeout: bool) {
        use std::sync::mpsc::{channel, RecvTimeoutError};

        // Stand in for startup work before the platform's final cancellation
        // check. The timeout case cannot finish until the test opens the gate.
        let timeout = Duration::from_secs(5);
        let supervisor =
            TunnelSupervisor::new(TunnelDiagnostic::Reconnecting, Arc::default(), false);
        let (entered, startup) = channel();
        let (release, gate) = channel();
        let (launched, launches) = channel();
        supervisor
            .start_worker(move |control| {
                entered.send(()).unwrap();
                gate.recv_timeout(timeout).unwrap();
                if control.check_running().is_ok() {
                    launched.send(()).unwrap();
                }
                control.publish(TunnelDiagnostic::Live);
                Ok(())
            })
            .unwrap();
        startup.recv_timeout(timeout).unwrap();
        supervisor.request_stop();
        if force_timeout {
            assert_eq!(
                supervisor.shutdown_until(Instant::now()),
                Retirement::Unconfirmed
            );
            assert!(supervisor.control.fault.load(Ordering::Acquire));
        }
        release.send(()).unwrap();
        assert_eq!(
            launches.recv_timeout(timeout),
            Err(RecvTimeoutError::Disconnected)
        );
        if force_timeout {
            assert!(confirm_retirement(Instant::now() + timeout, || {
                Ok(matches!(
                    &*supervisor.worker.lock(),
                    Worker::Unconfirmed { _thread: Some(handle), .. } if handle.is_finished()
                ))
            }));
        }
        let (expected, diagnostic) = if force_timeout {
            (Retirement::Unconfirmed, TunnelDiagnostic::SshUnavailable)
        } else {
            (Retirement::Confirmed, TunnelDiagnostic::Down)
        };
        assert_eq!(supervisor.shutdown(), expected);
        assert_eq!(supervisor.shutdown(), expected);
        assert_eq!(supervisor.status().diagnostic, diagnostic);
    }

    #[test]
    fn managed_mode_rejects_an_empty_target_without_spawning() {
        let supervisor =
            TunnelSupervisor::managed(ManagedDestination::Alias("  ".into()), SSH_FORWARD_PORT);

        assert_eq!(
            supervisor.status().diagnostic,
            TunnelDiagnostic::SshUnavailable
        );
        assert!(matches!(*supervisor.worker.lock(), Worker::Absent));
    }

    #[test]
    fn shutdown_on_external_mode_leaves_the_external_diagnostic_untouched() {
        let supervisor = TunnelSupervisor::external();

        supervisor.shutdown();

        assert_eq!(supervisor.status().diagnostic, TunnelDiagnostic::External);
    }
}
