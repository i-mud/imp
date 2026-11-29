//! Runtime configuration for the desktop transport.
//!
//! The historical file remains `tunnel.json` for compatibility. External and
//! managed modes retain the existing SSH behaviour. Direct mode adds a WSS
//! state URL plus one pairing token owned by native application config.

use std::fmt;
use std::io::{ErrorKind, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use parking_lot::{Condvar, Mutex};
use serde::{de, Deserialize, Deserializer, Serialize};
use tempfile::NamedTempFile;
use url::Url;

use crate::managed_check::ManagedCheck;
use crate::tunnel::{self, Retirement, TunnelStatus, TunnelSupervisor, SSH_FORWARD_PORT};

const UNAVAILABLE_ERROR: &str =
    "Imp could not read tunnel.json. Restore a valid file or move it aside, then restart Imp.";
const CHANGED_ERROR: &str = "Connection settings changed on disk. Restart Imp before saving again.";
const GENERATIONS_EXHAUSTED: &str = "Restart Imp before changing connection settings.";
/// Page generations cross into JavaScript as numbers, so they stay exactly representable.
const MAX_GENERATION: u64 = (1 << 53) - 1;
const CONFLICTING_DESTINATIONS: &str = "Choose either a server login or an SSH alias, not both.";
const CODE_CONFLICT: &str = "A connection code cannot be combined with other connection fields.";
const CODE_INVALID: &str = "The connection code is not valid.";
const CODE_MAX_LEN: usize = 512;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TunnelMode {
    #[default]
    External,
    Local,
    Managed,
    Direct,
}

#[derive(Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", try_from = "DiskTunnelConfig")]
pub struct TunnelConfig {
    #[serde(default)]
    pub mode: TunnelMode,
    /// The legacy SSH target, used only when there is no structured destination.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ssh_target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_destination: Option<SshDestination>,
    /// Direct-WSS state endpoint. Required when `mode` is `direct`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub remote_url: String,
    /// One canonical 256-bit unpadded base64url pairing token. Required when
    /// `mode` is `direct`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pairing_token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiskTunnelConfig {
    #[serde(default)]
    mode: TunnelMode,
    #[serde(default, deserialize_with = "present")]
    ssh_target: Option<String>,
    #[serde(default, deserialize_with = "present")]
    ssh_destination: Option<SshDestination>,
    #[serde(default)]
    remote_url: String,
    #[serde(default)]
    pairing_token: String,
}

impl TryFrom<DiskTunnelConfig> for TunnelConfig {
    type Error = &'static str;

    fn try_from(disk: DiskTunnelConfig) -> Result<Self, Self::Error> {
        if disk.ssh_destination.is_some() {
            if disk.ssh_target.is_some() {
                return Err(CONFLICTING_DESTINATIONS);
            }
            if disk.mode != TunnelMode::Managed {
                return Err("A server login requires Managed SSH.");
            }
        }
        Ok(Self {
            mode: disk.mode,
            ssh_target: disk.ssh_target.unwrap_or_default(),
            ssh_destination: disk.ssh_destination,
            remote_url: disk.remote_url,
            pairing_token: disk.pairing_token,
        })
    }
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SshDestination {
    pub host: String,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl<'de> Deserialize<'de> for SshDestination {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(remote = "SshDestination", deny_unknown_fields)]
        struct Fields {
            host: String,
            username: String,
            #[serde(default, deserialize_with = "present")]
            port: Option<u16>,
        }

        struct Object;
        impl<'de> de::Visitor<'de> for Object {
            type Value = SshDestination;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an SSH destination object")
            }

            fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                Fields::deserialize(de::value::MapAccessDeserializer::new(map))
            }
        }

        deserializer.deserialize_map(Object)
    }
}

impl SshDestination {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !valid_ssh_host(&self.host) {
            return Err("Enter a DNS name, IPv4 address, or bare IPv6 address in Server.");
        }
        if !valid_ssh_name(&self.username, 64) {
            return Err("Username must start with a letter, digit, or underscore and use at most 64 ASCII letters, digits, underscores, dots, or hyphens.");
        }
        if self.port == Some(0) {
            return Err("Port must be from 1 to 65535, or omitted.");
        }
        Ok(())
    }
}

fn valid_ssh_name(name: &str, max_len: usize) -> bool {
    let name_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    name.len() <= max_len
        && name.bytes().next().is_some_and(name_byte)
        && name
            .bytes()
            .skip(1)
            .all(|b| name_byte(b) || matches!(b, b'.' | b'-'))
}

fn valid_ssh_host(host: &str) -> bool {
    if host.parse::<Ipv4Addr>().is_ok() || host.parse::<Ipv6Addr>().is_ok() {
        return true;
    }
    let dns = host.strip_suffix('.').unwrap_or(host);
    // Resolvers can interpret abbreviated, octal and hexadecimal names as IPv4.
    let numeric = dns.split('.').all(|label| {
        label.bytes().all(|b| b.is_ascii_digit())
            || label
                .strip_prefix("0x")
                .or_else(|| label.strip_prefix("0X"))
                .is_some_and(|tail| tail.bytes().all(|b| b.is_ascii_hexdigit()))
    });
    dns.len() <= 253
        && !numeric
        && dns.split('.').all(|label| {
            let label = label.as_bytes();
            label.len() <= 63
                && label.first().is_some_and(u8::is_ascii_alphanumeric)
                && label.last().is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagedDestination {
    Alias(String),
    Server(SshDestination),
}

impl ManagedDestination {
    pub(crate) fn from_check_input(value: serde_json::Value) -> Option<Self> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Input {
            #[serde(default, deserialize_with = "present")]
            ssh_target: Option<String>,
            #[serde(default, deserialize_with = "present")]
            ssh_destination: Option<SshDestination>,
        }

        if !value.is_object() {
            return None;
        }
        let input: Input = serde_json::from_value(value).ok()?;
        match (input.ssh_target, input.ssh_destination) {
            (None, Some(destination)) => {
                destination.validate().ok()?;
                Some(Self::Server(destination))
            }
            (Some(target), None) => {
                // This command permits a single SSH target, not URI or option syntax.
                let trimmed = target.trim();
                let host = match trimmed.split_once('@') {
                    Some((username, host)) if valid_ssh_name(username, 64) => host,
                    Some(_) => return None,
                    None => trimmed,
                };
                if !valid_ssh_name(host, 253) && host.parse::<Ipv6Addr>().is_err() {
                    return None;
                }
                Some(Self::Alias(if trimmed.len() == target.len() {
                    target
                } else {
                    trimmed.to_owned()
                }))
            }
            _ => None,
        }
    }
}

impl fmt::Debug for TunnelConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TunnelConfig")
            .field("mode", &self.mode)
            .field("ssh_target", &self.ssh_target)
            .field("ssh_destination", &self.ssh_destination)
            .field("remote_url", &self.remote_url)
            .field(
                "pairing_token",
                &if self.pairing_token.is_empty() {
                    ""
                } else {
                    "<redacted>"
                },
            )
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeConnectionMode {
    Local,
    Direct,
    Unconfigured,
    Unavailable,
}

/// The only transport configuration exposed to the renderer.
///
/// SSH target/process information never crosses this boundary. The plaintext
/// pairing token crosses only for Direct WSS because the WebView must send the
/// first authentication frame.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeConnectionConfig {
    pub mode: RuntimeConnectionMode,
    pub state_url: Option<String>,
    pub authentication_token: Option<String>,
}

/// One renderer page's boot tuple: the running transport plus the page
/// generation that must accompany any settings change from that page.
#[derive(Serialize)]
pub struct PageConnection {
    #[serde(flatten)]
    pub config: RuntimeConnectionConfig,
    pub generation: u64,
    #[serde(rename = "managedGameplay")]
    pub managed_gameplay: bool,
    #[serde(rename = "routeIssue", skip_serializing_if = "Option::is_none")]
    pub route_issue: Option<RouteIssue>,
}

/// Native connection settings safe to show in the settings UI.
///
/// The persisted Direct-WSS pairing token is deliberately projected to a
/// boolean. Reading settings must never return the existing plaintext token
/// merely to populate a form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionSettings {
    pub mode: TunnelMode,
    pub ssh_target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_destination: Option<SshDestination>,
    pub remote_url: String,
    pub has_pairing_token: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionSettingsStatus {
    pub running: Option<ConnectionSettings>,
    pub saved: Option<ConnectionSettings>,
    pub pending_restart: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_issue: Option<RouteIssue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteIssue {
    GameplayRetirementUnconfirmed,
    ManagedPortOccupied,
    ReplacementUnavailable,
}

/// The result of one save-and-connect request. Refusals are part of the result
/// so that the renderer can tell them apart from an interrupted IPC reply.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SaveOutcome {
    /// Saved and now running; the requesting page may no longer change settings.
    Activated { settings: ConnectionSettingsStatus },
    /// Saved; equivalent to the running route, which keeps running.
    Unchanged { settings: ConnectionSettingsStatus },
    /// Saved; the previous route keeps running until Imp restarts.
    RestartRequired { settings: ConnectionSettingsStatus },
    /// Saved, but the previous consumer has been revoked and must not resume.
    SavedNotActivated {
        settings: ConnectionSettingsStatus,
        error: RouteIssue,
    },
    /// A newer page owns settings changes; nothing was written.
    Stale,
    /// Nothing was written or activated.
    Refused { error: String },
}

/// One requested settings update.
///
/// `pairing_token: None` means "preserve the existing Direct token" and is
/// valid only for the same saved Direct endpoint. A supplied string is always
/// validated as a replacement; an empty string is not a preserve sentinel.
///
/// `connection_code` is a Direct-only alternative to `remote_url` plus
/// `pairing_token`; it must be the only connection field supplied. Wire
/// decoding rejects the code beside any manual field key, even null or empty.
#[derive(Clone, Deserialize)]
#[serde(try_from = "RawUpdate")]
pub struct ConnectionSettingsUpdate {
    pub mode: TunnelMode,
    pub ssh_target: String,
    pub ssh_destination: Option<SshDestination>,
    pub remote_url: String,
    pub pairing_token: Option<String>,
    pub connection_code: Option<String>,
}

/// Wire shape that records which keys were present. Unknown keys are ignored,
/// so no error here can echo a secret-bearing value.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUpdate {
    mode: TunnelMode,
    #[serde(default, deserialize_with = "present")]
    ssh_target: Option<String>,
    #[serde(default, deserialize_with = "present")]
    ssh_destination: Option<Option<SshDestination>>,
    #[serde(default, deserialize_with = "present")]
    remote_url: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pairing_token: Option<Option<String>>,
    #[serde(default, deserialize_with = "present_code")]
    connection_code: Option<String>,
}

fn present_code<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d)
        .map(Some)
        .map_err(|_| de::Error::custom(CODE_INVALID))
}

impl TryFrom<RawUpdate> for ConnectionSettingsUpdate {
    type Error = &'static str;

    fn try_from(raw: RawUpdate) -> Result<Self, Self::Error> {
        if raw.connection_code.is_some()
            && (raw.ssh_target.is_some()
                || raw.ssh_destination.is_some()
                || raw.remote_url.is_some()
                || raw.pairing_token.is_some())
        {
            return Err(CODE_CONFLICT);
        }
        Ok(Self {
            mode: raw.mode,
            ssh_target: raw.ssh_target.unwrap_or_default(),
            ssh_destination: raw.ssh_destination.flatten(),
            remote_url: raw.remote_url.unwrap_or_default(),
            pairing_token: raw.pairing_token.flatten(),
            connection_code: raw.connection_code,
        })
    }
}

impl fmt::Debug for ConnectionSettingsUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let secret = |present: bool| if present { "<redacted>" } else { "" };
        f.debug_struct("ConnectionSettingsUpdate")
            .field("mode", &self.mode)
            .field("pairing_token", &secret(self.pairing_token.is_some()))
            .field("connection_code", &secret(self.connection_code.is_some()))
            .finish()
    }
}

type PersistConfig = fn(&Path, &TunnelConfig, bool) -> Result<(), String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadedConfig {
    Configured(TunnelConfig),
    Unconfigured,
    Unavailable,
}

impl LoadedConfig {
    fn configured(&self) -> Option<&TunnelConfig> {
        match self {
            Self::Configured(config) => Some(config),
            Self::Unconfigured | Self::Unavailable => None,
        }
    }

    pub fn runtime_connection_config(&self) -> RuntimeConnectionConfig {
        let mode = match self {
            Self::Configured(config) => return config.runtime_connection_config(),
            Self::Unconfigured => RuntimeConnectionMode::Unconfigured,
            Self::Unavailable => RuntimeConnectionMode::Unavailable,
        };
        RuntimeConnectionConfig {
            mode,
            state_url: None,
            authentication_token: None,
        }
    }
}

/// Owns the persisted desktop transport configuration and the running route.
///
/// Page boots wait for the save reservation to settle. Acquire the store
/// lock before admission, never across disk I/O or process operations.
pub struct ConnectionConfigStore {
    path: PathBuf,
    state: Mutex<StoreState>,
    settled: Condvar,
    gameplay_fault: Arc<AtomicBool>,
    forward_port: u16,
    persist: PersistConfig,
    #[cfg(test)]
    before_activation: Option<Box<dyn Fn() + Send + Sync>>,
}

struct StoreState {
    running: LoadedConfig,
    // Until the first successful save, running also describes the saved file.
    next: Option<TunnelConfig>,
    // The newest page generation that may change settings. Page boots and
    // activations advance it, so a superseded page, or a replayed request from
    // a page whose route was replaced, can neither save nor activate.
    generation: u64,
    transitioning: bool,
    tunnel: Arc<TunnelSupervisor>,
    issue: Option<RouteIssue>,
}

impl StoreState {
    fn saved(&self) -> Option<&TunnelConfig> {
        self.next.as_ref().or_else(|| self.running.configured())
    }
}

struct Transition<'a>(&'a ConnectionConfigStore);

impl Drop for Transition<'_> {
    fn drop(&mut self) {
        self.0.state.lock().transitioning = false;
        self.0.settled.notify_all();
    }
}

fn next_generation(generation: u64) -> Option<u64> {
    generation
        .checked_add(1)
        .filter(|next| *next <= MAX_GENERATION)
}

impl ConnectionConfigStore {
    pub fn new(path: PathBuf, running: LoadedConfig) -> Self {
        Self {
            path,
            state: Mutex::new(StoreState {
                running,
                next: None,
                generation: 0,
                transitioning: false,
                tunnel: TunnelSupervisor::inactive(),
                issue: None,
            }),
            settled: Condvar::new(),
            gameplay_fault: Arc::default(),
            forward_port: SSH_FORWARD_PORT,
            persist: persist_config,
            #[cfg(test)]
            before_activation: None,
        }
    }

    pub(crate) fn with_tunnel(
        mut self,
        tunnel: Arc<TunnelSupervisor>,
        gameplay_fault: Arc<AtomicBool>,
    ) -> Self {
        self.state.get_mut().tunnel = tunnel;
        self.gameplay_fault = gameplay_fault;
        self
    }

    fn settled_state(&self) -> parking_lot::MutexGuard<'_, StoreState> {
        let mut state = self.state.lock();
        while state.transitioning {
            self.settled.wait(&mut state);
        }
        state
    }

    fn route_issue(&self, state: &StoreState) -> Option<RouteIssue> {
        if self.gameplay_fault.load(Ordering::Acquire) {
            Some(RouteIssue::GameplayRetirementUnconfirmed)
        } else {
            state.issue
        }
    }

    fn summary(&self, state: &StoreState) -> ConnectionSettingsStatus {
        let issue = self.route_issue(state);
        let running = if issue.is_some() {
            &LoadedConfig::Unconfigured
        } else {
            &state.running
        };
        let mut settings = summarize(running, state.saved());
        settings.route_issue = issue;
        settings
    }

    pub(crate) fn selected_tunnel(&self) -> Arc<TunnelSupervisor> {
        Arc::clone(&self.state.lock().tunnel)
    }

    pub(crate) fn tunnel_status(&self, generation: Option<u64>) -> Option<TunnelStatus> {
        let state = self.state.lock();
        (generation.is_none_or(|generation| generation == state.generation)
            && self.route_issue(&state).is_none())
        .then(|| state.tunnel.status())
    }

    pub(crate) fn managed_gameplay_ready(&self, generation: u64) -> bool {
        let state = self.state.lock();
        generation == state.generation
            && self.route_issue(&state).is_none()
            && state
                .running
                .configured()
                .is_some_and(|config| config.mode == TunnelMode::Managed)
            && state.tunnel.permits_gameplay()
    }

    /// Registers a new renderer page. Only the returned generation can change
    /// settings from now on; earlier pages become read-only.
    pub fn boot(&self) -> Result<PageConnection, String> {
        let mut state = self.settled_state();
        state.generation = next_generation(state.generation).ok_or(GENERATIONS_EXHAUSTED)?;
        let route_issue = self.route_issue(&state);
        let running = if route_issue.is_some() {
            &LoadedConfig::Unavailable
        } else {
            &state.running
        };
        Ok(PageConnection {
            config: running.runtime_connection_config(),
            generation: state.generation,
            managed_gameplay: running
                .configured()
                .is_some_and(|config| config.mode == TunnelMode::Managed),
            route_issue,
        })
    }

    pub fn settings(&self) -> Result<ConnectionSettingsStatus, String> {
        loop {
            let (running, saved) = {
                let state = self.settled_state();
                (state.running.clone(), state.saved().cloned())
            };
            let matches_disk = check_saved(&self.path, &running, saved.as_ref());
            let state = self.settled_state();
            if state.running == running && state.saved() == saved.as_ref() {
                matches_disk?;
                return Ok(self.summary(&state));
            }
        }
    }

    /// Persists one exact candidate. A live cutover revokes the requesting
    /// generation before touching its Managed owner; boot waits for settlement.
    pub fn apply(
        &self,
        check: &Arc<ManagedCheck>,
        generation: u64,
        update: ConnectionSettingsUpdate,
        connect: bool,
    ) -> Result<SaveOutcome, String> {
        self.apply_with(
            check,
            generation,
            update,
            connect,
            TunnelSupervisor::prepare_live,
        )
    }

    pub(crate) fn apply_with(
        &self,
        check: &Arc<ManagedCheck>,
        generation: u64,
        update: ConnectionSettingsUpdate,
        connect: bool,
        prepare: impl FnOnce(ManagedDestination, u16, Arc<AtomicBool>) -> std::io::Result<PreparedRoute>,
    ) -> Result<SaveOutcome, String> {
        let (reservation, running, saved, old, next) = {
            let mut state = self.state.lock();
            if generation != state.generation {
                return Ok(SaveOutcome::Stale);
            }
            if state.transitioning {
                return Ok(SaveOutcome::Refused {
                    error: "save_in_progress".into(),
                });
            }
            let reservation = match check.reserve_save() {
                Ok(reservation) => reservation,
                Err(error) => {
                    return Ok(SaveOutcome::Refused {
                        error: error.into(),
                    })
                }
            };
            state.transitioning = true;
            (
                reservation,
                state.running.clone(),
                state.saved().cloned(),
                Arc::clone(&state.tunnel),
                next_generation(generation),
            )
        };
        let _transition = Transition(self);
        check_saved(&self.path, &running, saved.as_ref())?;
        let updated = saved
            .as_ref()
            .unwrap_or(&TunnelConfig::default())
            .updated(update)?;
        let previous = running.configured();
        let managed_before = previous.is_some_and(|config| config.mode == TunnelMode::Managed);
        let unchanged = previous.is_some_and(|config| config.same_route(&updated));
        let activate = next.filter(|_| connect && !unchanged);
        let destination = if activate.is_some() && updated.mode == TunnelMode::Managed {
            let destination = updated.managed_destination()?;
            if !tunnel::forward_port_free(self.forward_port)
                && !(managed_before && old.owns_forward())
            {
                return Ok(SaveOutcome::Refused {
                    error: "managed_port_occupied".into(),
                });
            }
            Some(destination)
        } else {
            None
        };

        (self.persist)(&self.path, &updated, saved.is_none())?;
        {
            let mut state = self.state.lock();
            state.next = Some(updated.clone());
            #[cfg(test)]
            if let Some(before_activation) = &self.before_activation {
                before_activation();
            }
            let Some(next) = activate.filter(|_| reservation.allows_activation()) else {
                let settings = self.summary(&state);
                // Classify the reply using the same fault snapshot as its settings.
                // The worker can latch its fault while admission is being decided.
                if let Some(error @ RouteIssue::GameplayRetirementUnconfirmed) =
                    settings.route_issue
                {
                    if let Some(next) = next {
                        state.generation = next;
                    }
                    return Ok(SaveOutcome::SavedNotActivated { settings, error });
                }
                return Ok(if unchanged && settings.route_issue.is_none() {
                    SaveOutcome::Unchanged { settings }
                } else {
                    SaveOutcome::RestartRequired { settings }
                });
            };
            state.generation = next;
            // A lost reply or unwind after this point must never boot the old route.
            state.running = LoadedConfig::Unconfigured;
            state.issue = Some(RouteIssue::ReplacementUnavailable);
        }

        if managed_before {
            let started = std::time::Instant::now();
            let retirement = old.shutdown();
            eprintln!(
                "imp: managed route retirement outcome={retirement:?} elapsed_us={}",
                started.elapsed().as_micros()
            );
            if retirement == Retirement::Unconfirmed {
                return Ok(self.activation_failed(RouteIssue::GameplayRetirementUnconfirmed));
            }
        }
        let (replacement, launch) = if let Some(destination) = destination {
            if !tunnel::forward_port_free(self.forward_port) {
                return Ok(self.activation_failed(RouteIssue::ManagedPortOccupied));
            }
            match prepare(
                destination,
                self.forward_port,
                Arc::clone(&self.gameplay_fault),
            ) {
                Ok((replacement, launch)) => (replacement, Some(launch)),
                Err(error) => {
                    eprintln!("imp: could not prepare managed SSH replacement: {error}");
                    return Ok(self.activation_failed(RouteIssue::ReplacementUnavailable));
                }
            }
        } else {
            (
                match updated.mode {
                    TunnelMode::External => TunnelSupervisor::external(),
                    TunnelMode::Direct => TunnelSupervisor::direct(),
                    _ => TunnelSupervisor::inactive(),
                },
                None,
            )
        };

        let mut state = self.state.lock();
        let committed = reservation.commit_if_open(|| {
            // Install before admitting launch; shutdown snapshots this slot
            // only after admission and the store have both been released.
            state.tunnel = replacement;
            if launch.is_some_and(|launch| launch.send(()).is_err()) {
                return false;
            }
            state.running = LoadedConfig::Configured(updated);
            state.issue = None;
            true
        });
        if committed == Some(true) {
            Ok(SaveOutcome::Activated {
                settings: self.summary(&state),
            })
        } else {
            let error = self
                .route_issue(&state)
                .unwrap_or(RouteIssue::ReplacementUnavailable);
            state.issue = Some(error);
            Ok(SaveOutcome::SavedNotActivated {
                settings: self.summary(&state),
                error,
            })
        }
    }

    fn activation_failed(&self, error: RouteIssue) -> SaveOutcome {
        let mut state = self.state.lock();
        state.issue = Some(error);
        SaveOutcome::SavedNotActivated {
            settings: self.summary(&state),
            error,
        }
    }
}

type PreparedRoute = (Arc<TunnelSupervisor>, std::sync::mpsc::Sender<()>);

fn check_saved(
    path: &Path,
    running: &LoadedConfig,
    saved: Option<&TunnelConfig>,
) -> Result<(), String> {
    if *running == LoadedConfig::Unavailable {
        return Err(UNAVAILABLE_ERROR.into());
    }
    match load(path) {
        LoadedConfig::Unavailable => Err(UNAVAILABLE_ERROR.into()),
        disk if disk.configured() == saved => Ok(()),
        _ => Err(CHANGED_ERROR.into()),
    }
}

fn summarize(running: &LoadedConfig, saved: Option<&TunnelConfig>) -> ConnectionSettingsStatus {
    let running = running.configured();
    ConnectionSettingsStatus {
        running: running.map(TunnelConfig::connection_settings),
        saved: saved.map(TunnelConfig::connection_settings),
        pending_restart: match (running, saved) {
            (Some(running), Some(saved)) => !running.same_route(saved),
            (None, None) => false,
            _ => true,
        },
        route_issue: None,
    }
}

impl TunnelConfig {
    pub fn managed_destination(&self) -> Result<ManagedDestination, &'static str> {
        if self.mode != TunnelMode::Managed {
            return Err("A server login or SSH alias requires Managed SSH.");
        }
        self.validate_managed_destination()?;
        Ok(match &self.ssh_destination {
            Some(destination) => ManagedDestination::Server(destination.clone()),
            None => ManagedDestination::Alias(self.ssh_target.trim().to_owned()),
        })
    }

    fn validate_managed_destination(&self) -> Result<(), &'static str> {
        match &self.ssh_destination {
            Some(_) if !self.ssh_target.is_empty() => Err(CONFLICTING_DESTINATIONS),
            Some(destination) => destination.validate(),
            None if self.ssh_target.trim().is_empty() => {
                Err("managed mode requires a non-empty sshTarget")
            }
            None => Ok(()),
        }
    }

    pub fn runtime_connection_config(&self) -> RuntimeConnectionConfig {
        match self.mode {
            TunnelMode::Local => RuntimeConnectionConfig {
                mode: RuntimeConnectionMode::Local,
                state_url: None,
                authentication_token: None,
            },
            TunnelMode::External | TunnelMode::Managed => RuntimeConnectionConfig {
                mode: RuntimeConnectionMode::Local,
                state_url: Some(format!("ws://127.0.0.1:{SSH_FORWARD_PORT}/state")),
                authentication_token: None,
            },
            TunnelMode::Direct => RuntimeConnectionConfig {
                mode: RuntimeConnectionMode::Direct,
                state_url: Some(self.remote_url.clone()),
                authentication_token: Some(self.pairing_token.clone()),
            },
        }
    }

    pub fn connection_settings(&self) -> ConnectionSettings {
        match self.mode {
            TunnelMode::External => ConnectionSettings {
                mode: TunnelMode::External,
                ssh_target: String::new(),
                ssh_destination: None,
                remote_url: String::new(),
                has_pairing_token: false,
            },
            TunnelMode::Local => ConnectionSettings {
                mode: TunnelMode::Local,
                ssh_target: String::new(),
                ssh_destination: None,
                remote_url: String::new(),
                has_pairing_token: false,
            },
            TunnelMode::Managed => ConnectionSettings {
                mode: TunnelMode::Managed,
                ssh_target: self.ssh_target.clone(),
                ssh_destination: self.ssh_destination.clone(),
                remote_url: String::new(),
                has_pairing_token: false,
            },
            TunnelMode::Direct => ConnectionSettings {
                mode: TunnelMode::Direct,
                ssh_target: String::new(),
                ssh_destination: None,
                remote_url: self.remote_url.clone(),
                has_pairing_token: !self.pairing_token.is_empty(),
            },
        }
    }

    fn same_route(&self, other: &Self) -> bool {
        if self.mode != other.mode {
            return false;
        }
        match self.mode {
            TunnelMode::External | TunnelMode::Local => true,
            // Keep the exact server input: trusted OpenSSH configuration can use it.
            TunnelMode::Managed => match (&self.ssh_destination, &other.ssh_destination) {
                (Some(left), Some(right)) => left == right,
                (None, None) => self.ssh_target.trim() == other.ssh_target.trim(),
                _ => false,
            },
            TunnelMode::Direct => {
                self.pairing_token == other.pairing_token
                    && (self.remote_url == other.remote_url
                        || Url::parse(&other.remote_url).is_ok_and(|url| {
                            same_direct_endpoint(&self.remote_url, &other.remote_url, &url)
                        }))
            }
        }
    }

    fn updated(&self, update: ConnectionSettingsUpdate) -> Result<Self, &'static str> {
        if update.ssh_destination.is_some() && !update.ssh_target.is_empty() {
            return Err(CONFLICTING_DESTINATIONS);
        }
        if let Some(code) = update.connection_code.as_deref() {
            if update.mode != TunnelMode::Direct
                || code.is_empty()
                || !update.remote_url.is_empty()
                || update.pairing_token.is_some()
                || !update.ssh_target.is_empty()
                || update.ssh_destination.is_some()
            {
                return Err(CODE_CONFLICT);
            }
            let (remote_url, pairing_token) = decode_connection_code(code)?;
            let candidate = TunnelConfig {
                mode: TunnelMode::Direct,
                ssh_target: String::new(),
                ssh_destination: None,
                remote_url,
                pairing_token,
            };
            validate(&candidate)?;
            return Ok(candidate);
        }
        let candidate = match update.mode {
            TunnelMode::External => TunnelConfig::default(),
            TunnelMode::Local => TunnelConfig {
                mode: TunnelMode::Local,
                ssh_target: String::new(),
                ssh_destination: None,
                remote_url: String::new(),
                pairing_token: String::new(),
            },
            TunnelMode::Managed => TunnelConfig {
                mode: TunnelMode::Managed,
                ssh_target: update.ssh_target.trim().to_owned(),
                ssh_destination: update.ssh_destination,
                remote_url: String::new(),
                pairing_token: String::new(),
            },
            TunnelMode::Direct => {
                let token = match update.pairing_token.as_deref() {
                    Some(token) => token,
                    None if self.mode == TunnelMode::Direct && !self.pairing_token.is_empty() => {
                        &self.pairing_token
                    }
                    None => return Err("direct pairing token is required"),
                };

                let url = validate_direct_url(&update.remote_url)?;
                validate_direct_token(token)?;
                if update.pairing_token.is_none()
                    && !same_direct_endpoint(&self.remote_url, &update.remote_url, &url)
                {
                    return Err("direct pairing token is required when changing the remote URL");
                }

                return Ok(TunnelConfig {
                    mode: TunnelMode::Direct,
                    ssh_target: String::new(),
                    ssh_destination: None,
                    remote_url: update.remote_url,
                    pairing_token: update
                        .pairing_token
                        .unwrap_or_else(|| self.pairing_token.clone()),
                });
            }
        };

        validate(&candidate)?;
        Ok(candidate)
    }
}

fn validate(config: &TunnelConfig) -> Result<(), &'static str> {
    match config.mode {
        TunnelMode::External | TunnelMode::Local => Ok(()),
        TunnelMode::Managed => config.validate_managed_destination(),
        TunnelMode::Direct => {
            validate_direct_url(&config.remote_url)?;
            validate_direct_token(&config.pairing_token)
        }
    }
}

fn validate_direct_url(value: &str) -> Result<Url, &'static str> {
    let url = Url::parse(value).map_err(|_| "direct remote URL is invalid")?;

    if url.scheme() != "wss" {
        return Err("direct remote URL must use wss");
    }
    if url.host_str().is_none() {
        return Err("direct remote URL must include a host");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("direct remote URL must not contain credentials");
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("direct remote URL must not contain query or fragment data");
    }
    if url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        != Some("state")
    {
        return Err("direct remote URL must end at /state");
    }

    Ok(url)
}

/// Decodes `imp1.<base64url endpoint>.<base64url token>` without repair.
/// Returns the exact endpoint and token. Errors never echo the input.
fn decode_connection_code(raw: &str) -> Result<(String, String), &'static str> {
    if raw.len() > CODE_MAX_LEN || !raw.is_ascii() {
        return Err(CODE_INVALID);
    }
    let code = raw.trim_matches([' ', '\t', '\r', '\n']);
    let mut parts = code.split('.');
    let (Some("imp1"), Some(endpoint), Some(token), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(CODE_INVALID);
    };
    // The engine rejects padding and non-zero trailing bits, so decoding is canonical.
    let mut endpoint_bytes = [0u8; 384];
    let endpoint_len = (endpoint.len() <= 364)
        .then(|| {
            URL_SAFE_NO_PAD
                .decode_slice(endpoint, &mut endpoint_bytes)
                .ok()
        })
        .flatten()
        .ok_or(CODE_INVALID)?;
    let endpoint = std::str::from_utf8(&endpoint_bytes[..endpoint_len])
        .ok()
        .filter(|endpoint| canonical_code_endpoint(endpoint))
        .ok_or(CODE_INVALID)?;
    let mut token_bytes = [0u8; 48];
    if token.len() != 43 || URL_SAFE_NO_PAD.decode_slice(token, &mut token_bytes).ok() != Some(32) {
        return Err(CODE_INVALID);
    }
    Ok((endpoint.to_owned(), token.to_owned()))
}

/// Exact lowercase `wss://HOST[:PORT]/state` with a DNS name or dotted IPv4 host.
fn canonical_code_endpoint(endpoint: &str) -> bool {
    let Some(authority) = endpoint
        .strip_prefix("wss://")
        .and_then(|rest| rest.strip_suffix("/state"))
    else {
        return false;
    };
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    port.is_none_or(|port| {
        !port.starts_with('0')
            && port.len() <= 5
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok()
    }) && (canonical_ipv4(host) || canonical_dns_name(host))
}

fn canonical_ipv4(host: &str) -> bool {
    // std rejects leading zeros, shorthand and non-decimal octets.
    host.parse::<Ipv4Addr>().is_ok()
}

fn canonical_dns_name(host: &str) -> bool {
    let alnum = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let final_label = host.rsplit('.').next().unwrap_or_default();
    host.len() <= 253
        && final_label.starts_with(|c: char| c.is_ascii_lowercase())
        && host.split('.').all(|label| {
            let bytes = label.as_bytes();
            (1..=63).contains(&bytes.len())
                && !label.starts_with("xn--")
                && bytes.first().is_some_and(alnum)
                && bytes.last().is_some_and(alnum)
                && bytes.iter().all(|b| alnum(b) || *b == b'-')
        })
}

fn validate_direct_token(token: &str) -> Result<(), &'static str> {
    let decoded = URL_SAFE_NO_PAD
        .decode(token.as_bytes())
        .map_err(|_| "direct pairing token is invalid")?;

    if decoded.len() != 32 || URL_SAFE_NO_PAD.encode(&decoded) != token {
        return Err("direct pairing token must be canonical 256-bit base64url");
    }

    Ok(())
}

fn same_direct_endpoint(saved: &str, requested: &str, requested_url: &Url) -> bool {
    // Outside simple ASCII spellings, do not assume native and WebView URL normalization agree.
    let simple_ascii = |value: &str| {
        value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b":/.-_[]".contains(&byte))
    };
    saved == requested
        || (simple_ascii(saved)
            && simple_ascii(requested)
            && Url::parse(saved).is_ok_and(|saved_url| &saved_url == requested_url))
}

fn persist_config(path: &Path, config: &TunnelConfig, create: bool) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "connection settings path has no parent directory".to_owned())?;

    std::fs::create_dir_all(parent)
        .map_err(|error| format!("failed to create connection settings directory: {error}"))?;

    let mut staged = NamedTempFile::new_in(parent)
        .map_err(|error| format!("failed to stage connection settings: {error}"))?;

    #[cfg(unix)]
    staged
        .as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("failed to secure staged connection settings: {error}"))?;

    let mut payload = serde_json::to_vec_pretty(config)
        .map_err(|error| format!("failed to serialize connection settings: {error}"))?;
    payload.push(b'\n');

    staged
        .write_all(&payload)
        .map_err(|error| format!("failed to write staged connection settings: {error}"))?;
    staged
        .flush()
        .map_err(|error| format!("failed to flush staged connection settings: {error}"))?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| format!("failed to sync staged connection settings: {error}"))?;

    // Publish atomically after syncing. A first save must not clobber a file
    // that appeared after the absence check (including another Imp instance).
    if create {
        staged.persist_noclobber(path).map_err(|error| {
            if error.error.kind() == ErrorKind::AlreadyExists {
                CHANGED_ERROR.to_owned()
            } else {
                format!("failed to create connection settings: {}", error.error)
            }
        })?;
    } else {
        staged
            .persist(path)
            .map_err(|error| format!("failed to replace connection settings: {}", error.error))?;
    }

    Ok(())
}

/// Reads only. Only a genuinely absent path can enter first-time setup.
pub fn load(path: &Path) -> LoadedConfig {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(metadata)
            if metadata.file_type().is_symlink()
                && std::fs::metadata(path).is_ok_and(|target| target.is_file()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound && has_existing_directory(path) => {
            return LoadedConfig::Unconfigured;
        }
        _ => return LoadedConfig::Unavailable,
    }

    // serde's derived struct deserializer also accepts positional arrays.
    let Ok(text) = std::fs::read_to_string(path) else {
        return LoadedConfig::Unavailable;
    };
    if text.trim_start().starts_with('{') {
        if let Ok(config) = serde_json::from_str(&text) {
            if validate(&config).is_ok() {
                return LoadedConfig::Configured(config);
            }
        }
    }
    LoadedConfig::Unavailable
}

fn has_existing_directory(path: &Path) -> bool {
    // A dangling parent link can also make the leaf return NotFound.
    for parent in path
        .ancestors()
        .skip(1)
        .filter(|path| !path.as_os_str().is_empty())
    {
        match std::fs::symlink_metadata(parent) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return std::fs::metadata(parent).is_ok_and(|target| target.is_dir());
            }
            Ok(metadata) => return metadata.is_dir(),
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(_) => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managed_check::{CheckResult, ExitReadiness, RetirementEvidence, ShutdownOutcome};

    const VALID_TOKEN: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    impl ConnectionConfigStore {
        /// The persistence every request shares, from a new page that does not connect.
        fn save(
            &self,
            update: ConnectionSettingsUpdate,
        ) -> Result<ConnectionSettingsStatus, String> {
            let generation = self.boot()?.generation;
            match self.apply(&Arc::default(), generation, update, false)? {
                SaveOutcome::Unchanged { settings } | SaveOutcome::RestartRequired { settings } => {
                    Ok(settings)
                }
                SaveOutcome::Refused { error } => Err(error),
                outcome => panic!("unexpected save-only outcome: {outcome:?}"),
            }
        }
    }

    #[test]
    fn missing_file_stays_absent_until_explicit_save_and_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing-parent/tunnel.json");
        let loaded = load(&path);

        assert_inactive(&loaded, RuntimeConnectionMode::Unconfigured, "unconfigured");
        assert!(!path.parent().unwrap().exists());
        let store = ConnectionConfigStore::new(path.clone(), loaded);
        let status = store.settings().unwrap();
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!({ "running": null, "saved": null, "pendingRestart": false })
        );
        assert!(!path.parent().unwrap().exists());
        assert_eq!(
            store
                .save(direct_update("wss://imp.example/state", None))
                .unwrap_err(),
            "direct pairing token is required"
        );
        assert!(!path.parent().unwrap().exists());

        let status = store.save(local_update()).unwrap();
        assert!(status.running.is_none());
        assert_eq!(status.saved.unwrap().mode, TunnelMode::Local);
        assert!(status.pending_restart);
        assert_inactive(
            &store.state.lock().running,
            RuntimeConnectionMode::Unconfigured,
            "unconfigured",
        );

        let restarted = ConnectionConfigStore::new(path.clone(), load(&path));
        let status = restarted.settings().unwrap();
        assert!(!status.pending_restart);
        assert_eq!(status.running, status.saved);
        assert_eq!(status.running.unwrap().mode, TunnelMode::Local);
    }

    #[test]
    fn unavailable_file_is_preserved_and_stays_unavailable_until_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        for original in [
            b"{not json pairing-token".as_slice(),
            b"[]",
            b"[\"external\"]",
            b"null",
            b"{\"mode\":\"unknown\"}",
            b"\xff",
        ] {
            std::fs::write(&path, original).unwrap();
            let loaded = load(&path);
            assert_inactive(&loaded, RuntimeConnectionMode::Unavailable, "unavailable");
            let store = ConnectionConfigStore::new(path.clone(), loaded);
            assert_eq!(store.settings().unwrap_err(), UNAVAILABLE_ERROR);
            assert_eq!(store.save(local_update()).unwrap_err(), UNAVAILABLE_ERROR);
            assert_eq!(std::fs::read(&path).unwrap(), original);

            std::fs::remove_file(&path).unwrap();
            assert_eq!(store.save(local_update()).unwrap_err(), UNAVAILABLE_ERROR);
            assert!(!path.exists());
        }
    }

    #[test]
    fn directory_at_config_path_is_not_absence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        std::fs::create_dir(&path).unwrap();
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        assert_eq!(store.settings().unwrap_err(), UNAVAILABLE_ERROR);
        assert_eq!(store.save(local_update()).unwrap_err(), UNAVAILABLE_ERROR);
        assert!(path.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn dangling_link_is_not_absence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let target = dir.path().join("missing.json");
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        assert_eq!(store.settings().unwrap_err(), UNAVAILABLE_ERROR);
        assert_eq!(store.save(local_update()).unwrap_err(), UNAVAILABLE_ERROR);
        assert_eq!(std::fs::read_link(path).unwrap(), target);
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn dangling_parent_link_is_not_absence() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("config");
        let target = dir.path().join("missing");
        std::os::unix::fs::symlink(&target, &parent).unwrap();
        let path = parent.join("nested/tunnel.json");
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        assert_eq!(store.save(local_update()).unwrap_err(), UNAVAILABLE_ERROR);
        assert_eq!(std::fs::read_link(parent).unwrap(), target);
        assert!(!target.exists());
    }

    #[test]
    fn existing_external_and_legacy_omitted_mode_keep_the_forward() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        for text in [r#"{"mode":"external"}"#, "{}"] {
            std::fs::write(&path, text).unwrap();
            let loaded = load(&path);
            let config = loaded.configured().unwrap();
            assert_eq!(config.mode, TunnelMode::External);
            let runtime = loaded.runtime_connection_config();
            assert_eq!(runtime.mode, RuntimeConnectionMode::Local);
            assert_eq!(
                runtime.state_url,
                Some(format!("ws://127.0.0.1:{SSH_FORWARD_PORT}/state"))
            );
            assert!(runtime.authentication_token.is_none());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }

    fn assert_inactive(loaded: &LoadedConfig, mode: RuntimeConnectionMode, wire_mode: &str) {
        assert!(loaded.configured().is_none());
        let runtime = loaded.runtime_connection_config();
        assert_eq!(runtime.mode, mode);
        assert_eq!(
            serde_json::to_value(runtime).unwrap(),
            serde_json::json!({ "mode": wire_mode, "stateUrl": null, "authenticationToken": null })
        );
    }

    fn local_update() -> ConnectionSettingsUpdate {
        ConnectionSettingsUpdate {
            mode: TunnelMode::Local,
            ssh_target: String::new(),
            ssh_destination: None,
            remote_url: String::new(),
            pairing_token: None,
            connection_code: None,
        }
    }

    #[test]
    fn local_mode_round_trips_and_uses_the_local_runtime_projection() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");
        std::fs::write(&path, r#"{"mode":"local"}"#).unwrap();

        let LoadedConfig::Configured(config) = load(&path) else {
            panic!("expected configured Local mode");
        };

        assert_eq!(
            config,
            TunnelConfig {
                mode: TunnelMode::Local,
                ssh_target: String::new(),
                ssh_destination: None,
                remote_url: String::new(),
                pairing_token: String::new(),
            }
        );

        let runtime = config.runtime_connection_config();
        assert_eq!(runtime.mode, RuntimeConnectionMode::Local);
        assert!(runtime.state_url.is_none());
        assert!(runtime.authentication_token.is_none());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn local_update_clears_remote_transport_material() {
        let existing = TunnelConfig {
            mode: TunnelMode::Direct,
            ssh_target: "ignored".into(),
            ssh_destination: None,
            remote_url: "wss://imp.example/state".into(),
            pairing_token: VALID_TOKEN.into(),
        };

        let updated = existing
            .updated(ConnectionSettingsUpdate {
                mode: TunnelMode::Local,
                ssh_target: "ignored".into(),
                ssh_destination: None,
                remote_url: "wss://ignored.example/state".into(),
                pairing_token: Some(VALID_TOKEN.into()),
                connection_code: None,
            })
            .unwrap();

        assert_eq!(
            updated,
            TunnelConfig {
                mode: TunnelMode::Local,
                ssh_target: String::new(),
                ssh_destination: None,
                remote_url: String::new(),
                pairing_token: String::new(),
            }
        );
    }

    #[test]
    fn managed_mode_round_trips() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");
        std::fs::write(&path, r#"{"mode":"managed","sshTarget":"avatar"}"#).unwrap();

        let LoadedConfig::Configured(config) = load(&path) else {
            panic!("expected configured Managed SSH mode");
        };

        assert_eq!(
            config,
            TunnelConfig {
                mode: TunnelMode::Managed,
                ssh_target: "avatar".into(),
                ssh_destination: None,
                remote_url: String::new(),
                pairing_token: String::new(),
            }
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn valid_direct_mode_round_trips_and_builds_runtime_config() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");
        std::fs::write(
            &path,
            format!(
                r#"{{"mode":"direct","remoteUrl":"wss://imp.example/state","pairingToken":"{VALID_TOKEN}"}}"#
            ),
        )
        .unwrap();

        let LoadedConfig::Configured(config) = load(&path) else {
            panic!("expected configured Direct WSS mode");
        };

        assert_eq!(config.mode, TunnelMode::Direct);
        assert_eq!(config.remote_url, "wss://imp.example/state");
        assert_eq!(config.pairing_token, VALID_TOKEN);

        let runtime = config.runtime_connection_config();
        assert_eq!(runtime.mode, RuntimeConnectionMode::Direct);
        assert_eq!(
            runtime.state_url.as_deref(),
            Some("wss://imp.example/state")
        );
        assert_eq!(runtime.authentication_token.as_deref(), Some(VALID_TOKEN));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn direct_mode_accepts_reverse_proxy_path_prefix() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");
        std::fs::write(
            &path,
            format!(
                r#"{{"mode":"direct","remoteUrl":"wss://imp.example/imp/state","pairingToken":"{VALID_TOKEN}"}}"#
            ),
        )
        .unwrap();

        let LoadedConfig::Configured(config) = load(&path) else {
            panic!("expected configured Direct WSS mode");
        };

        assert_eq!(config.mode, TunnelMode::Direct);
        assert_eq!(config.remote_url, "wss://imp.example/imp/state");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn direct_mode_rejects_insecure_ws() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");
        std::fs::write(
            &path,
            format!(
                r#"{{"mode":"direct","remoteUrl":"ws://imp.example/state","pairingToken":"{VALID_TOKEN}"}}"#
            ),
        )
        .unwrap();

        assert_eq!(load(&path), LoadedConfig::Unavailable);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn direct_mode_rejects_privileged_or_ambiguous_url_shapes() {
        let dir = tempdir();

        for remote_url in [
            "wss://imp.example/ingest",
            "wss://user@imp.example/state",
            "wss://imp.example/state?token=nope",
            "wss://imp.example/state#fragment",
        ] {
            let path = dir.join("tunnel.json");
            std::fs::write(
                &path,
                format!(
                    r#"{{"mode":"direct","remoteUrl":"{remote_url}","pairingToken":"{VALID_TOKEN}"}}"#
                ),
            )
            .unwrap();

            assert_eq!(load(&path), LoadedConfig::Unavailable);
        }

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn direct_mode_rejects_noncanonical_token() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");
        std::fs::write(
            &path,
            r#"{"mode":"direct","remoteUrl":"wss://imp.example/state","pairingToken":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB"}"#,
        )
        .unwrap();

        assert_eq!(load(&path), LoadedConfig::Unavailable);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn managed_runtime_config_exposes_forward_without_ssh_or_auth_material() {
        let config = TunnelConfig {
            mode: TunnelMode::Managed,
            ssh_target: "avatar".into(),
            ssh_destination: None,
            remote_url: String::new(),
            pairing_token: String::new(),
        };

        let runtime = config.runtime_connection_config();
        let json = serde_json::to_value(runtime).unwrap();

        assert_eq!(json["mode"], "local");
        assert_eq!(
            json["stateUrl"],
            format!("ws://127.0.0.1:{SSH_FORWARD_PORT}/state")
        );
        assert_eq!(json["authenticationToken"], serde_json::Value::Null);
        assert!(!json.to_string().contains("avatar"));
    }

    #[test]
    fn debug_output_redacts_pairing_token() {
        let config = TunnelConfig {
            mode: TunnelMode::Direct,
            ssh_target: String::new(),
            ssh_destination: None,
            remote_url: "wss://imp.example/state".into(),
            pairing_token: VALID_TOKEN.into(),
        };

        let debug = format!("{config:?}");

        assert!(!debug.contains(VALID_TOKEN));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn managed_mode_rejects_empty_target_on_load() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");
        std::fs::write(&path, r#"{"mode":"managed","sshTarget":"   "}"#).unwrap();

        assert_eq!(load(&path), LoadedConfig::Unavailable);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn settings_projection_never_exposes_plaintext_pairing_token() {
        let config = TunnelConfig {
            mode: TunnelMode::Direct,
            ssh_target: String::new(),
            ssh_destination: None,
            remote_url: "wss://imp.example/state".into(),
            pairing_token: VALID_TOKEN.into(),
        };

        let settings = config.connection_settings();
        let json = serde_json::to_value(settings).unwrap();
        let serialized = json.to_string();

        assert_eq!(json["mode"], "direct");
        assert_eq!(json["remoteUrl"], "wss://imp.example/state");
        assert_eq!(json["hasPairingToken"], true);
        assert!(json.get("pairingToken").is_none());
        assert!(!serialized.contains(VALID_TOKEN));
    }

    #[test]
    fn external_update_clears_transport_specific_fields() {
        let existing = TunnelConfig {
            mode: TunnelMode::Direct,
            ssh_target: "should-not-survive".into(),
            ssh_destination: None,
            remote_url: "wss://imp.example/state".into(),
            pairing_token: VALID_TOKEN.into(),
        };

        let updated = existing
            .updated(ConnectionSettingsUpdate {
                mode: TunnelMode::External,
                ssh_target: "ignored".into(),
                ssh_destination: None,
                remote_url: "wss://ignored.example/state".into(),
                pairing_token: Some(VALID_TOKEN.into()),
                connection_code: None,
            })
            .unwrap();

        assert_eq!(updated, TunnelConfig::default());
    }

    #[test]
    fn managed_update_requires_and_trims_target_and_clears_direct_fields() {
        let existing = TunnelConfig {
            mode: TunnelMode::Direct,
            ssh_target: String::new(),
            ssh_destination: None,
            remote_url: "wss://imp.example/state".into(),
            pairing_token: VALID_TOKEN.into(),
        };

        let empty = existing.updated(ConnectionSettingsUpdate {
            mode: TunnelMode::Managed,
            ssh_target: "   ".into(),
            ssh_destination: None,
            remote_url: String::new(),
            pairing_token: None,
            connection_code: None,
        });
        assert_eq!(
            empty.unwrap_err(),
            "managed mode requires a non-empty sshTarget"
        );

        let updated = existing
            .updated(ConnectionSettingsUpdate {
                mode: TunnelMode::Managed,
                ssh_target: "  avatar  ".into(),
                ssh_destination: None,
                remote_url: "wss://ignored.example/state".into(),
                pairing_token: Some(VALID_TOKEN.into()),
                connection_code: None,
            })
            .unwrap();

        assert_eq!(
            updated,
            TunnelConfig {
                mode: TunnelMode::Managed,
                ssh_target: "avatar".into(),
                ssh_destination: None,
                remote_url: String::new(),
                pairing_token: String::new(),
            }
        );
    }

    #[test]
    fn direct_update_requires_valid_token_when_switching_from_non_direct_mode() {
        for mode in [TunnelMode::External, TunnelMode::Local, TunnelMode::Managed] {
            let existing = TunnelConfig {
                mode,
                ssh_target: "avatar".into(),
                ..TunnelConfig::default()
            };
            for (token, error) in [
                (None, "direct pairing token is required"),
                (Some("!"), "direct pairing token is invalid"),
                (
                    Some(""),
                    "direct pairing token must be canonical 256-bit base64url",
                ),
            ] {
                let result = existing.updated(direct_update("wss://imp.example/state", token));
                assert_eq!(result.unwrap_err(), error, "{mode:?}");
            }

            let updated = existing
                .updated(direct_update("wss://imp.example/state", Some(VALID_TOKEN)))
                .unwrap();
            assert_eq!(updated.mode, TunnelMode::Direct);
            assert_eq!(updated.pairing_token, VALID_TOKEN);
            assert!(updated.ssh_target.is_empty());
        }
    }

    #[test]
    fn direct_update_retains_token_for_the_same_validated_endpoint() {
        for (saved, requested) in [
            (
                "wss://imp.example/state",
                "WSS://IMP.example:443/cache/../state",
            ),
            (
                "wss://imp.example:8443/imp/state",
                "wss://IMP.example:8443/imp/./state",
            ),
            ("wss://127.1/state", "wss://127.0.0.1/state"),
            (
                "wss://[2001:0DB8::1]/state",
                "wss://[2001:db8::1]:443/state",
            ),
            ("wss://bücher.example/state", "wss://bücher.example/state"),
            (
                "wss://imp.example/%69mp/state",
                "wss://imp.example/%69mp/state",
            ),
        ] {
            let existing = direct_config(saved, VALID_TOKEN);
            let updated = existing.updated(direct_update(requested, None)).unwrap();
            assert_eq!(updated, direct_config(requested, VALID_TOKEN));
        }
    }

    fn direct_config(remote_url: &str, pairing_token: &str) -> TunnelConfig {
        TunnelConfig {
            mode: TunnelMode::Direct,
            ssh_target: String::new(),
            ssh_destination: None,
            remote_url: remote_url.into(),
            pairing_token: pairing_token.into(),
        }
    }

    fn direct_update(remote_url: &str, pairing_token: Option<&str>) -> ConnectionSettingsUpdate {
        ConnectionSettingsUpdate {
            mode: TunnelMode::Direct,
            ssh_target: String::new(),
            ssh_destination: None,
            remote_url: remote_url.into(),
            pairing_token: pairing_token.map(str::to_owned),
            connection_code: None,
        }
    }

    fn failing_persist(_path: &Path, _config: &TunnelConfig, _create: bool) -> Result<(), String> {
        Err("simulated persistence failure".into())
    }

    #[test]
    fn store_save_persists_canonical_managed_config() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");

        let existing = TunnelConfig {
            mode: TunnelMode::Direct,
            ssh_target: String::new(),
            ssh_destination: None,
            remote_url: "wss://imp.example/state".into(),
            pairing_token: VALID_TOKEN.into(),
        };
        persist_config(&path, &existing, true).unwrap();

        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        let settings = store
            .save(ConnectionSettingsUpdate {
                mode: TunnelMode::Managed,
                ssh_target: "  avatar  ".into(),
                ssh_destination: None,
                remote_url: "wss://ignored.example/state".into(),
                pairing_token: Some(VALID_TOKEN.into()),
                connection_code: None,
            })
            .unwrap();
        assert_eq!(settings.running.unwrap().mode, TunnelMode::Direct);
        assert!(settings.pending_restart);
        let settings = settings.saved.unwrap();

        assert_eq!(settings.mode, TunnelMode::Managed);
        assert_eq!(settings.ssh_target, "avatar");
        assert!(settings.remote_url.is_empty());
        assert!(!settings.has_pairing_token);

        let persisted: TunnelConfig =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();

        assert_eq!(
            persisted,
            TunnelConfig {
                mode: TunnelMode::Managed,
                ssh_target: "avatar".into(),
                ssh_destination: None,
                remote_url: String::new(),
                pairing_token: String::new(),
            }
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn store_save_persists_canonical_external_config() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");

        let existing = TunnelConfig {
            mode: TunnelMode::Managed,
            ssh_target: "avatar".into(),
            ssh_destination: None,
            remote_url: String::new(),
            pairing_token: String::new(),
        };
        persist_config(&path, &existing, true).unwrap();

        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        store
            .save(ConnectionSettingsUpdate {
                mode: TunnelMode::External,
                ssh_target: "ignored".into(),
                ssh_destination: None,
                remote_url: "wss://ignored.example/state".into(),
                pairing_token: Some(VALID_TOKEN.into()),
                connection_code: None,
            })
            .unwrap();

        let persisted: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let object = persisted.as_object().unwrap();

        assert_eq!(object.len(), 1);
        assert_eq!(object["mode"], "external");
        assert!(!object.contains_key("sshTarget"));
        assert!(!object.contains_key("remoteUrl"));
        assert!(!object.contains_key("pairingToken"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn store_save_persists_direct_without_ssh_target() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");

        let existing = TunnelConfig::default();
        persist_config(&path, &existing, true).unwrap();

        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        store
            .save(ConnectionSettingsUpdate {
                mode: TunnelMode::Direct,
                ssh_target: "ignored".into(),
                ssh_destination: None,
                remote_url: "wss://imp.example/state".into(),
                pairing_token: Some(VALID_TOKEN.into()),
                connection_code: None,
            })
            .unwrap();

        let persisted: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let object = persisted.as_object().unwrap();

        assert_eq!(object["mode"], "direct");
        assert_eq!(object["remoteUrl"], "wss://imp.example/state");
        assert_eq!(object["pairingToken"], VALID_TOKEN);
        assert!(!object.contains_key("sshTarget"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn store_retains_direct_token_without_returning_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let existing = direct_config("wss://imp.example/state", VALID_TOKEN);
        persist_config(&path, &existing, true).unwrap();
        let store = ConnectionConfigStore::new(path.clone(), load(&path));

        for url in [
            "wss://imp.example/state",
            "wss://IMP.example:443/proxy/../state",
        ] {
            let settings = store.save(direct_update(url, None)).unwrap();
            assert_eq!(settings.saved.as_ref().unwrap().remote_url, url);
            assert!(settings.saved.as_ref().unwrap().has_pairing_token);
            assert!(!settings.pending_restart);
            assert_eq!(store.settings().unwrap(), settings);
            let json = serde_json::to_value(settings).unwrap();
            assert!(json["running"].get("pairingToken").is_none());
            assert!(json["saved"].get("pairingToken").is_none());
            assert!(!json.to_string().contains(VALID_TOKEN));
            assert_eq!(
                load(&path),
                LoadedConfig::Configured(direct_config(url, VALID_TOKEN)),
            );
        }
    }

    #[test]
    fn store_rejects_implicit_transfers_and_invalid_updates_without_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let existing = direct_config("wss://xn--bcher-kva.example/imp/state", VALID_TOKEN);
        persist_config(&path, &existing, true).unwrap();
        let before = std::fs::read(&path).unwrap();
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        let changed = "direct pairing token is required when changing the remote URL";

        for (url, token, error) in [
            ("wss://other.example/imp/state", None, changed),
            ("wss://xn--bcher-kva.example:8443/imp/state", None, changed),
            ("wss://xn--bcher-kva.example/other/state", None, changed),
            ("wss://bücher.example/imp/state", None, changed),
            ("wss://xn--bcher-kva.example/%2e/imp/state", None, changed),
            ("wss://xn--bcher-kva.example\\imp/state", None, changed),
            ("not a URL", None, "direct remote URL is invalid"),
            (
                "ws://other.example/state",
                Some(VALID_TOKEN),
                "direct remote URL must use wss",
            ),
            (
                "wss://user@other.example/state",
                None,
                "direct remote URL must not contain credentials",
            ),
            (
                "wss://other.example/state?foo=bar",
                None,
                "direct remote URL must not contain query or fragment data",
            ),
            (
                "wss://other.example/ingest",
                None,
                "direct remote URL must end at /state",
            ),
            (
                "wss://other.example/state",
                Some("!"),
                "direct pairing token is invalid",
            ),
            (
                "wss://other.example/state",
                Some(""),
                "direct pairing token must be canonical 256-bit base64url",
            ),
        ] {
            assert_eq!(
                store.save(direct_update(url, token)).unwrap_err(),
                error,
                "{url}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert!(store.state.lock().next.is_none());
        }
    }

    #[test]
    fn store_binds_retention_to_the_last_saved_endpoint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let original = "wss://old.example/state";
        let new = "wss://new.example/state";
        let existing = direct_config(original, VALID_TOKEN);
        persist_config(&path, &existing, true).unwrap();
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        let stale = store.settings().unwrap().saved.unwrap();

        let replacement = URL_SAFE_NO_PAD.encode([1; 32]);
        store.save(direct_update(new, Some(&replacement))).unwrap();
        assert_eq!(
            load(&path),
            LoadedConfig::Configured(direct_config(new, &replacement)),
        );
        let before = std::fs::read(&path).unwrap();

        assert_eq!(
            store
                .save(direct_update(&stale.remote_url, None))
                .unwrap_err(),
            "direct pairing token is required when changing the remote URL"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(
            load(&path),
            LoadedConfig::Configured(direct_config(new, &replacement)),
        );

        store.save(direct_update(new, None)).unwrap();
        assert_eq!(
            load(&path),
            LoadedConfig::Configured(direct_config(new, &replacement)),
        );

        store.save(direct_update(new, Some(VALID_TOKEN))).unwrap();
        assert_eq!(
            load(&path),
            LoadedConfig::Configured(direct_config(new, VALID_TOKEN)),
        );
    }

    #[test]
    fn store_persistence_failure_keeps_previous_file_and_memory() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");

        let existing = direct_config("wss://old.example/state", VALID_TOKEN);
        persist_config(&path, &existing, true).unwrap();

        let before = std::fs::read_to_string(&path).unwrap();
        let mut store = ConnectionConfigStore::new(path.clone(), load(&path));
        store.persist = failing_persist;
        let status = store.settings().unwrap();
        let replacement = URL_SAFE_NO_PAD.encode([1; 32]);
        let error = store
            .save(direct_update("wss://new.example/state", Some(&replacement)))
            .unwrap_err();

        assert_eq!(error, "simulated persistence failure");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert_eq!(store.settings().unwrap(), status);
        assert!(store.state.lock().next.is_none());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pending_restart_detects_token_only_and_endpoint_only_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let original = "wss://imp.example/state";
        let existing = direct_config(original, VALID_TOKEN);
        persist_config(&path, &existing, true).unwrap();
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        let token = URL_SAFE_NO_PAD.encode([1; 32]);

        let status = store.save(direct_update(original, Some(&token))).unwrap();
        assert_eq!(status.running, status.saved);
        assert!(status.pending_restart);
        let json = serde_json::to_string(&status).unwrap();
        assert!(!json.contains(VALID_TOKEN));
        assert!(!json.contains(&token));
        assert!(!json.contains("pairingToken"));

        let status = store
            .save(direct_update(
                "wss://imp.example/prefix/state",
                Some(VALID_TOKEN),
            ))
            .unwrap();
        assert!(status.pending_restart);
        assert_eq!(status.running.unwrap().remote_url, original);

        let status = store
            .save(direct_update(original, Some(VALID_TOKEN)))
            .unwrap();
        assert!(!status.pending_restart);
    }

    #[test]
    fn store_never_replaces_an_unexpected_file_before_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        let original = r#"{"mode":"external"}"#;
        std::fs::write(&path, original).unwrap();
        assert_eq!(store.save(local_update()).unwrap_err(), CHANGED_ERROR);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        std::fs::write(&path, "{unreadable").unwrap();
        assert_eq!(store.settings().unwrap_err(), UNAVAILABLE_ERROR);
        assert_eq!(store.save(local_update()).unwrap_err(), UNAVAILABLE_ERROR);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{unreadable");

        let changed = r#"{"mode":"managed","sshTarget":"avatar"}"#;
        std::fs::write(&path, changed).unwrap();
        assert_eq!(store.settings().unwrap_err(), CHANGED_ERROR);
        assert_eq!(store.save(local_update()).unwrap_err(), CHANGED_ERROR);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
    }

    #[test]
    fn first_persist_preserves_a_file_created_after_the_absence_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let mut store = ConnectionConfigStore::new(path.clone(), load(&path));
        store.persist = |path, config, create| {
            std::fs::write(path, r#"{"mode":"external"}"#).unwrap();
            persist_config(path, config, create)
        };
        assert_eq!(store.save(local_update()).unwrap_err(), CHANGED_ERROR);
        assert!(store.state.lock().next.is_none());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"{"mode":"external"}"#,
        );
    }

    fn mode_update(mode: TunnelMode) -> ConnectionSettingsUpdate {
        ConnectionSettingsUpdate {
            mode,
            ssh_target: if mode == TunnelMode::Managed {
                "avatar".into()
            } else {
                String::new()
            },
            ..local_update()
        }
    }

    fn connect(
        store: &ConnectionConfigStore,
        page: u64,
        update: ConnectionSettingsUpdate,
    ) -> SaveOutcome {
        store.apply(&Arc::default(), page, update, true).unwrap()
    }

    /// A new page's runtime tuple, without its generation, and that generation.
    fn page(store: &ConnectionConfigStore) -> (serde_json::Value, u64) {
        let page = store.boot().unwrap();
        (serde_json::to_value(&page.config).unwrap(), page.generation)
    }

    fn activated(outcome: SaveOutcome) -> ConnectionSettingsStatus {
        let SaveOutcome::Activated { settings } = outcome else {
            panic!("expected activation, got {outcome:?}");
        };
        assert!(!settings.pending_restart);
        assert_eq!(settings.running, settings.saved);
        settings
    }

    #[test]
    fn connect_activates_exactly_the_saved_unowned_route_and_retires_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        let (runtime, first) = page(&store);
        assert_eq!(runtime["mode"], "unconfigured");

        activated(connect(&store, first, local_update()));
        assert_eq!(
            load(&path),
            LoadedConfig::Configured(mode_update_config(TunnelMode::Local))
        );
        // The activating page, and any replay of its request, can no longer change settings.
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(
            connect(&store, first, mode_update(TunnelMode::External)),
            SaveOutcome::Stale
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let (runtime, local) = page(&store);
        assert_eq!(
            runtime,
            serde_json::json!({"mode": "local", "stateUrl": null, "authenticationToken": null})
        );

        activated(connect(&store, local, mode_update(TunnelMode::External)));
        let (runtime, external) = page(&store);
        assert_eq!(
            runtime["stateUrl"],
            format!("ws://127.0.0.1:{SSH_FORWARD_PORT}/state")
        );

        let a = "wss://a.example/state";
        activated(connect(
            &store,
            external,
            direct_update(a, Some(VALID_TOKEN)),
        ));
        let (runtime, direct) = page(&store);
        assert_eq!(
            runtime,
            serde_json::json!({"mode": "direct", "stateUrl": a, "authenticationToken": VALID_TOKEN})
        );

        // An equivalent save keeps the route and the page; it never reaches activation.
        let outcome = store
            .apply(&Arc::default(), direct, direct_update(a, None), true)
            .unwrap();
        assert!(
            matches!(outcome, SaveOutcome::Unchanged { settings } if !settings.pending_restart)
        );

        let b = "wss://b.example/imp/state";
        let replacement = URL_SAFE_NO_PAD.encode([1; 32]);
        let outcome = store
            .apply(
                &Arc::default(),
                direct,
                direct_update(b, Some(&replacement)),
                true,
            )
            .unwrap();
        activated(outcome);
        // The committed route is the exact validated configuration that was persisted.
        assert_eq!(
            store.state.lock().running,
            LoadedConfig::Configured(direct_config(b, &replacement))
        );
        assert_eq!(
            load(&path),
            LoadedConfig::Configured(direct_config(b, &replacement))
        );
        let (runtime, endpoint) = page(&store);
        assert_eq!(runtime["stateUrl"], b);
        assert_eq!(runtime["authenticationToken"], replacement.as_str());

        // A replacement token for the same endpoint is a different route.
        let rotated = URL_SAFE_NO_PAD.encode([2; 32]);
        let settings = activated(connect(&store, endpoint, direct_update(b, Some(&rotated))));
        assert!(!serde_json::to_string(&settings).unwrap().contains(&rotated));
        let (runtime, token) = page(&store);
        assert_eq!(runtime["authenticationToken"], rotated.as_str());

        activated(connect(&store, token, local_update()));
        let (runtime, _) = page(&store);
        assert_eq!(runtime["mode"], "local");
        let runtime = runtime.to_string();
        for secret in [VALID_TOKEN, replacement.as_str(), rotated.as_str()] {
            assert!(!runtime.contains(secret));
        }
    }

    fn mode_update_config(mode: TunnelMode) -> TunnelConfig {
        TunnelConfig::default().updated(mode_update(mode)).unwrap()
    }

    #[test]
    fn managed_pairings_publish_exactly_once_and_equivalent_saves_keep_the_supervisor() {
        use std::sync::mpsc;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let check = Arc::new(ManagedCheck::default());
        let mut store = ConnectionConfigStore::new(path.clone(), load(&path))
            .with_tunnel(TunnelSupervisor::inactive(), check.gameplay_fault_flag());
        store.forward_port = 0;
        let to_managed = |alias: &str| {
            let generation = store.boot().unwrap().generation;
            let (launch, admitted) = mpsc::channel();
            let replacement = TunnelSupervisor::inactive();
            let old = store.selected_tunnel();
            let update = ConnectionSettingsUpdate {
                ssh_target: alias.into(),
                ..mode_update(TunnelMode::Managed)
            };
            let outcome = store
                .apply_with(&check, generation, update.clone(), true, |dest, _, _| {
                    assert_eq!(dest, ManagedDestination::Alias(alias.into()));
                    assert!(!store.managed_gameplay_ready(generation));
                    assert_eq!(load(&path).configured().unwrap().ssh_target, alias);
                    Ok((Arc::clone(&replacement), launch))
                })
                .unwrap();
            activated(outcome);
            admitted
                .try_recv()
                .expect("published replacement not admitted");
            assert!(Arc::ptr_eq(&replacement, &store.selected_tunnel()));
            assert!(!Arc::ptr_eq(&old, &replacement));
            let generation = store.boot().unwrap().generation;
            let outcome = store
                .apply_with(&check, generation, update, true, |_, _, _| {
                    panic!("equivalent route constructed a supervisor")
                })
                .unwrap();
            assert!(matches!(outcome, SaveOutcome::Unchanged { .. }));
            assert_eq!(store.state.lock().generation, generation);
            assert!(Arc::ptr_eq(&replacement, &store.selected_tunnel()));
        };
        to_managed("first");
        to_managed("second");
        for update in [
            local_update(),
            direct_update("wss://target.example/state", Some(VALID_TOKEN)),
            mode_update(TunnelMode::External),
        ] {
            let generation = store.boot().unwrap().generation;
            activated(store.apply(&check, generation, update, true).unwrap());
            to_managed("avatar");
        }
    }

    #[test]
    fn occupied_port_refuses_without_writes_and_failed_prepare_leaves_no_running_route() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut store = ConnectionConfigStore::new(path.clone(), load(&path));
        store.forward_port = listener.local_addr().unwrap().port();
        let generation = store.boot().unwrap().generation;
        assert_eq!(
            connect(&store, generation, mode_update(TunnelMode::Managed)),
            SaveOutcome::Refused {
                error: "managed_port_occupied".into()
            }
        );
        assert!(!path.exists());
        assert_eq!(store.state.lock().generation, generation);
        drop(listener);
        store.forward_port = 0;
        let outcome = store
            .apply_with(
                &Arc::default(),
                generation,
                mode_update(TunnelMode::Managed),
                true,
                |_, _, _| Err(std::io::ErrorKind::PermissionDenied.into()),
            )
            .unwrap();
        assert!(
            matches!(outcome, SaveOutcome::SavedNotActivated { error: RouteIssue::ReplacementUnavailable, settings }
            if settings.running.is_none() && settings.saved.is_some())
        );
        assert_eq!(
            store.boot().unwrap().route_issue,
            Some(RouteIssue::ReplacementUnavailable)
        );
        assert_ne!(load(&path), LoadedConfig::Unconfigured);
        assert_eq!(
            connect(&store, generation, local_update()),
            SaveOutcome::Stale
        );
    }

    #[test]
    fn refused_or_exhausted_activation_keeps_the_running_route() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        persist_config(&path, &mode_update_config(TunnelMode::Local), true).unwrap();
        let mut store = ConnectionConfigStore::new(path.clone(), load(&path));

        let (_, page_generation) = page(&store);
        let bytes = std::fs::read(&path).unwrap();
        let error = store
            .apply(
                &Arc::default(),
                page_generation,
                direct_update("ws://a.example/state", Some(VALID_TOKEN)),
                true,
            )
            .unwrap_err();
        assert_eq!(error, "direct remote URL must use wss");
        store.persist = failing_persist;
        let error = store
            .apply(
                &Arc::default(),
                page_generation,
                mode_update(TunnelMode::External),
                true,
            )
            .unwrap_err();
        assert_eq!(error, "simulated persistence failure");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::write(&path, r#"{"mode":"direct-unknown"}"#).unwrap();
        store.persist = persist_config;
        let error = store
            .apply(
                &Arc::default(),
                page_generation,
                mode_update(TunnelMode::External),
                true,
            )
            .unwrap_err();
        assert_eq!(error, UNAVAILABLE_ERROR);
        persist_config(&path, &mode_update_config(TunnelMode::Local), false).unwrap();
        // Refusals neither switch the route nor retire the page that asked.
        assert_eq!(store.state.lock().generation, page_generation);
        activated(connect(
            &store,
            page_generation,
            mode_update(TunnelMode::External),
        ));

        store.state.lock().generation = MAX_GENERATION;
        assert_eq!(store.boot().err().as_deref(), Some(GENERATIONS_EXHAUSTED));
        let outcome = connect(&store, MAX_GENERATION, local_update());
        assert!(matches!(outcome, SaveOutcome::RestartRequired { .. }));
        assert_eq!(store.state.lock().generation, MAX_GENERATION);
    }

    #[test]
    fn superseded_pages_are_stale_even_when_admission_would_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        persist_config(&path, &mode_update_config(TunnelMode::Local), true).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        let (_, stale) = page(&store);
        let (_, current) = page(&store);
        let assert_refused = |check: &Arc<ManagedCheck>, error: &str| {
            let save = |generation| {
                store
                    .apply(check, generation, mode_update(TunnelMode::External), true)
                    .unwrap()
            };
            assert_eq!(save(stale), SaveOutcome::Stale);
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            assert_eq!(
                save(current),
                SaveOutcome::Refused {
                    error: error.into()
                }
            );
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        };

        let check = Arc::new(ManagedCheck::default());
        let alias = || serde_json::json!({"sshTarget": "synthetic-alias"});
        assert_eq!(
            check.run_with(1, alias(), |_, _, _| {
                assert_refused(
                    &check,
                    "Wait for the connection check to finish, then try saving again.",
                );
                check.cancel(1);
                assert_refused(
                    &check,
                    "Wait for the connection check to finish, then try saving again.",
                );
                Ok(CheckResult::Live)
            }),
            CheckResult::Cancelled
        );
        assert_eq!(
            check.run_with(2, alias(), |_, _, _| Err(RetirementEvidence::WorkerLost)),
            CheckResult::RetirementUnconfirmed
        );
        assert_refused(&check, "retirement_unconfirmed");
        let settings = store.settings().unwrap();
        assert_eq!(settings.running.unwrap().mode, TunnelMode::Local);
        assert!(settings.route_issue.is_none());
        assert_eq!(store.state.lock().generation, current);

        let gameplay = Arc::new(ManagedCheck::default());
        gameplay
            .gameplay_fault_flag()
            .store(true, Ordering::Release);
        assert_refused(&gameplay, "gameplay_retirement_unconfirmed");

        let closing = Arc::new(ManagedCheck::default());
        assert_eq!(
            closing.begin_shutdown(),
            ExitReadiness::Ready(ShutdownOutcome::Retired)
        );
        assert_refused(
            &closing,
            "Imp is closing. Reopen it before saving connection settings.",
        );
    }

    static GATED_PERSIST: std::sync::Mutex<
        Option<(
            std::sync::mpsc::SyncSender<()>,
            std::sync::mpsc::Receiver<()>,
        )>,
    > = std::sync::Mutex::new(None);

    fn gated_persist(path: &Path, config: &TunnelConfig, create: bool) -> Result<(), String> {
        let (entered, release) = GATED_PERSIST.lock().unwrap().take().unwrap();
        entered.send(()).unwrap();
        release.recv().unwrap();
        persist_config(path, config, create)
    }

    #[test]
    fn persisted_save_orders_shutdown_and_gameplay_faults_before_cutover() {
        use std::sync::mpsc;

        #[derive(Clone, Copy, Debug)]
        enum Boundary {
            Activate,
            Shutdown,
            FaultDuringPersist,
            FaultAtAdmissionDecision,
        }
        use Boundary::*;
        for boundary in [
            Activate,
            Shutdown,
            FaultDuringPersist,
            FaultAtAdmissionDecision,
        ] {
            let faulted = matches!(boundary, FaultDuringPersist | FaultAtAdmissionDecision);
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("tunnel.json");
            let running = if faulted {
                TunnelMode::Managed
            } else {
                TunnelMode::Local
            };
            persist_config(&path, &mode_update_config(running), true).unwrap();
            let previous_bytes = std::fs::read(&path).unwrap();
            let check = Arc::new(ManagedCheck::default());
            let fault = check.gameplay_fault_flag();
            let old = TunnelSupervisor::inactive();
            let mut store = ConnectionConfigStore::new(path.clone(), load(&path))
                .with_tunnel(Arc::clone(&old), Arc::clone(&fault));
            if matches!(boundary, FaultAtAdmissionDecision) {
                let fault = Arc::clone(&fault);
                store.before_activation =
                    Some(Box::new(move || fault.store(true, Ordering::Release)));
            }
            store.persist = gated_persist;
            let (entered, persisting) = mpsc::sync_channel(0);
            let (release, released) = mpsc::sync_channel(0);
            *GATED_PERSIST.lock().unwrap() = Some((entered, released));
            let (_, page_generation) = page(&store);

            let (outcome, (runtime, generation)) = std::thread::scope(|scope| {
                let saving = scope.spawn(|| {
                    store
                        .apply(
                            &check,
                            page_generation,
                            mode_update(TunnelMode::External),
                            true,
                        )
                        .unwrap()
                });
                persisting.recv().unwrap();
                assert!(store.state.try_lock().is_some());
                assert_eq!(std::fs::read(&path).unwrap(), previous_bytes);
                match boundary {
                    Shutdown => assert_eq!(check.begin_shutdown(), ExitReadiness::NeedsWait),
                    FaultDuringPersist => fault.store(true, Ordering::Release),
                    _ => {}
                }
                let booting = scope.spawn(|| page(&store));
                release.send(()).unwrap();
                (saving.join().unwrap(), booting.join().unwrap())
            });

            let saved = b"{\n  \"mode\": \"external\"\n}\n";
            assert_eq!(std::fs::read(&path).unwrap(), saved);
            if faulted {
                assert!(
                    matches!(
                        outcome,
                        SaveOutcome::SavedNotActivated {
                            settings,
                            error: RouteIssue::GameplayRetirementUnconfirmed,
                        } if settings.pending_restart
                            && settings.running.is_none()
                            && settings.saved.as_ref().is_some_and(|saved| saved.mode == TunnelMode::External)
                            && settings.route_issue == Some(RouteIssue::GameplayRetirementUnconfirmed)
                    ),
                    "{boundary:?}"
                );
                assert_eq!(generation, page_generation + 2);
                assert_eq!(runtime["mode"], "unavailable");
                assert!(runtime["stateUrl"].is_null() && runtime["authenticationToken"].is_null());
                assert!(!store.managed_gameplay_ready(generation));
                assert!(store.tunnel_status(Some(generation)).is_none());
                assert!(Arc::ptr_eq(&store.selected_tunnel(), &old));
                assert_eq!(
                    store
                        .apply(&check, page_generation, local_update(), true)
                        .unwrap(),
                    SaveOutcome::Stale
                );
                assert_eq!(
                    store
                        .apply(&check, generation, local_update(), true)
                        .unwrap(),
                    SaveOutcome::Refused {
                        error: "gameplay_retirement_unconfirmed".into()
                    }
                );
                assert_eq!(
                    check.run_with(1, serde_json::json!({"sshTarget": "fixture"}), |_, _, _| {
                        panic!("faulted admission ran a diagnostic")
                    }),
                    CheckResult::GameplayRetirementUnconfirmed
                );
                assert_eq!(std::fs::read(&path).unwrap(), saved);
            } else if matches!(boundary, Shutdown) {
                assert!(matches!(
                    outcome,
                    SaveOutcome::RestartRequired { settings }
                        if settings.pending_restart
                            && settings.route_issue.is_none()
                            && settings.running.as_ref().is_some_and(|running| running.mode == TunnelMode::Local)
                ));
                assert!(Arc::ptr_eq(&store.selected_tunnel(), &old));
                assert!(runtime["stateUrl"].is_null());
                assert_eq!(generation, page_generation + 1);
            } else {
                activated(outcome);
                assert_eq!(
                    runtime["stateUrl"],
                    format!("ws://127.0.0.1:{SSH_FORWARD_PORT}/state")
                );
                assert_eq!(generation, page_generation + 2);
            }
            assert_eq!(check.shutdown(), ShutdownOutcome::Retired);
        }
    }

    #[test]
    fn shutdown_during_replacement_preparation_never_admits_its_worker() {
        use std::sync::mpsc;
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let check = Arc::new(ManagedCheck::default());
        let mut store = ConnectionConfigStore::new(path.clone(), load(&path))
            .with_tunnel(TunnelSupervisor::inactive(), check.gameplay_fault_flag());
        store.forward_port = 0;
        let old = store.selected_tunnel();
        let generation = store.boot().unwrap().generation;
        let (entered, preparing) = mpsc::channel();
        let (release, prepared) = mpsc::channel();
        let (launch, worker) = mpsc::channel();
        std::thread::scope(|scope| {
            let saving = scope.spawn(|| {
                store
                    .apply_with(
                        &check,
                        generation,
                        mode_update(TunnelMode::Managed),
                        true,
                        move |_, _, _| {
                            entered.send(()).unwrap();
                            prepared.recv_timeout(Duration::from_secs(5)).unwrap();
                            Ok((TunnelSupervisor::inactive(), launch))
                        },
                    )
                    .unwrap()
            });
            preparing.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(Arc::ptr_eq(&store.selected_tunnel(), &old));
            assert!(!store.managed_gameplay_ready(generation));
            assert!(store.tunnel_status(Some(generation)).is_none());
            assert_eq!(
                store
                    .apply(&check, generation, local_update(), true)
                    .unwrap(),
                SaveOutcome::Stale
            );
            assert_eq!(check.begin_shutdown(), ExitReadiness::NeedsWait);
            let boot = scope.spawn(|| store.boot().unwrap());
            release.send(()).unwrap();
            assert!(matches!(
                saving.join().unwrap(),
                SaveOutcome::SavedNotActivated {
                    error: RouteIssue::ReplacementUnavailable,
                    ..
                }
            ));
            assert_eq!(worker.try_recv(), Err(mpsc::TryRecvError::Disconnected));
            assert_eq!(
                boot.join().unwrap().route_issue,
                Some(RouteIssue::ReplacementUnavailable)
            );
        });
        assert_eq!(
            load(&path),
            LoadedConfig::Configured(mode_update_config(TunnelMode::Managed))
        );
        assert!(Arc::ptr_eq(&store.selected_tunnel(), &old));
    }

    #[test]
    fn gameplay_fault_boots_without_state_url_or_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let config = mode_update_config(TunnelMode::Managed);
        persist_config(&path, &config, true).unwrap();
        let check = Arc::new(ManagedCheck::default());
        let fault = check.gameplay_fault_flag();
        let bytes = std::fs::read(&path).unwrap();
        let store = ConnectionConfigStore::new(path.clone(), LoadedConfig::Configured(config))
            .with_tunnel(TunnelSupervisor::inactive(), Arc::clone(&fault));
        let old = store.boot().unwrap().generation;
        fault.store(true, Ordering::Release);
        assert_eq!(
            store.apply(&check, old, local_update(), true).unwrap(),
            SaveOutcome::Refused {
                error: "gameplay_retirement_unconfirmed".into()
            }
        );
        assert_eq!(store.state.lock().generation, old);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(!store.managed_gameplay_ready(old));
        let replacement = store.boot().unwrap();
        assert_eq!(
            replacement.route_issue,
            Some(RouteIssue::GameplayRetirementUnconfirmed)
        );
        assert_eq!(replacement.config.mode, RuntimeConnectionMode::Unavailable);
        assert!(
            replacement.config.state_url.is_none()
                && replacement.config.authentication_token.is_none()
        );
        let settings = store.settings().unwrap();
        assert!(settings.running.is_none() && settings.saved.is_some() && settings.pending_restart);
    }

    #[test]
    fn persist_config_atomically_replaces_an_existing_file() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");

        let old = TunnelConfig {
            mode: TunnelMode::Managed,
            ssh_target: "old".into(),
            ssh_destination: None,
            remote_url: String::new(),
            pairing_token: String::new(),
        };
        persist_config(&path, &old, true).unwrap();

        let replacement = TunnelConfig {
            mode: TunnelMode::Managed,
            ssh_target: "new".into(),
            ssh_destination: None,
            remote_url: String::new(),
            pairing_token: String::new(),
        };
        persist_config(&path, &replacement, false).unwrap();

        let persisted: TunnelConfig =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();

        assert_eq!(persisted, replacement);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn persisted_connection_settings_are_owner_only() {
        let dir = tempdir();
        let path = dir.join("tunnel.json");

        let config = TunnelConfig {
            mode: TunnelMode::Direct,
            ssh_target: String::new(),
            ssh_destination: None,
            remote_url: "wss://imp.example/state".into(),
            pairing_token: VALID_TOKEN.into(),
        };
        persist_config(&path, &config, true).unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        std::fs::remove_dir_all(&dir).ok();
    }

    const STRUCTURED_MANAGED: &str = include_str!("../tests/fixtures/structured-managed.json");

    fn server() -> SshDestination {
        SshDestination {
            host: "mud.example.com".into(),
            username: "muduser".into(),
            port: Some(2222),
        }
    }

    fn server_update(destination: SshDestination) -> ConnectionSettingsUpdate {
        ConnectionSettingsUpdate {
            mode: TunnelMode::Managed,
            ssh_target: String::new(),
            ssh_destination: Some(destination),
            remote_url: String::new(),
            pairing_token: None,
            connection_code: None,
        }
    }

    #[test]
    fn structured_destination_validation() {
        for host in [
            "mud",
            "MD-01.example.",
            "xn--bcher-kva.example",
            "192.0.2.10",
            "2001:db8::1",
            "::ffff:192.0.2.10",
        ] {
            let destination = SshDestination {
                host: host.into(),
                ..server()
            };
            assert_eq!(destination.validate(), Ok(()), "{host}");
        }
        for host in [
            "",
            ".",
            "x..example",
            "x..",
            "-x.example",
            "x-.example",
            "x_y.example",
            "bücher.example",
            " user",
            "ssh://example.com",
            "user@example.com",
            "example.com:22",
            "example.com\n",
            "example.com\0",
            "example;command",
            "$(command)",
            "[2001:db8::1]",
            "[2001:db8::1]:22",
            "fe80::1%eth0",
            "::ffff:192.000.2.10",
            "127.1",
            "127.000.0.1",
            "127.0.0.1.",
            "127.0.0.256",
            "2130706433",
            "017700000001",
            "0X7f000001.",
            "0x7f.0.0.1",
            "0x",
        ] {
            let destination = SshDestination {
                host: host.into(),
                ..server()
            };
            assert!(
                destination.validate().unwrap_err().contains("Server"),
                "{host}"
            );
        }
        let label = "a".repeat(63);
        let max_name = format!("{label}.{label}.{label}.{}.", "a".repeat(61));
        assert!(valid_ssh_host(&max_name));
        assert!(!valid_ssh_host(&format!(
            "{label}.{label}.{label}.{}",
            "a".repeat(62)
        )));
        assert!(!valid_ssh_host(&format!("a{label}.example")));

        for username in ["_user.0-1", "7", &"a".repeat(64)] {
            let destination = SshDestination {
                username: username.into(),
                ..server()
            };
            assert_eq!(destination.validate(), Ok(()), "{username}");
        }
        for username in [
            "",
            "-user",
            ".user",
            "user@host",
            "user name",
            "user\t",
            "úsér",
            &"a".repeat(65),
        ] {
            let destination = SshDestination {
                username: username.into(),
                ..server()
            };
            assert!(
                destination.validate().unwrap_err().contains("Username"),
                "{username:?}"
            );
        }
        for port in [None, Some(1), Some(u16::MAX)] {
            assert_eq!(SshDestination { port, ..server() }.validate(), Ok(()));
        }
        assert!(SshDestination {
            port: Some(0),
            ..server()
        }
        .validate()
        .unwrap_err()
        .contains("Port"));
    }

    #[test]
    fn disk_rejects_ambiguous_or_invalid_managed_destinations_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        for text in [
            r#"{"mode":"managed","sshTarget":"avatar","sshDestination":{"host":"example.com","username":"user"}}"#,
            r#"{"mode":"managed","sshTarget":"","sshDestination":{"host":"example.com","username":"user"}}"#,
            r#"{"mode":"managed","sshTarget":null,"sshDestination":{"host":"example.com","username":"user"}}"#,
            r#"{"mode":"managed","sshTarget":"avatar","sshDestination":null}"#,
            r#"{"mode":"managed","sshDestination":null}"#,
            r#"{"mode":"managed","sshDestination":["example.com","user",22]}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com"}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com","host":"other.example","username":"user"}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com","username":"user","port":null}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com","username":"user","port":"22"}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com","username":"user","port":22.0}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com","username":"user","port":0}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com","username":"user","port":-1}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com","username":"user","port":65536}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"127.1","username":"user"}}"#,
            r#"{"mode":"managed","sshDestination":{"host":"example.com","username":"-user"}}"#,
        ] {
            std::fs::write(&path, text).unwrap();
            let loaded = load(&path);
            assert_eq!(loaded, LoadedConfig::Unavailable, "{text}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }

    #[test]
    fn structured_managed_round_trips_canonical_downgrade_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let legacy = r#"{"mode":"managed","sshTarget":"avatar"}"#;
        std::fs::write(&path, legacy).unwrap();
        let running = load(&path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), legacy);
        assert_eq!(
            running.configured().unwrap().managed_destination(),
            Ok(ManagedDestination::Alias("avatar".into()))
        );
        let store = ConnectionConfigStore::new(path.clone(), running);
        let update = serde_json::from_str(STRUCTURED_MANAGED).unwrap();
        let status = store.save(update).unwrap();
        assert!(status.pending_restart);
        assert_eq!(status.running.unwrap().ssh_target, "avatar");
        let projected = serde_json::to_value(status.saved.unwrap()).unwrap();
        assert_eq!(
            projected,
            serde_json::json!({
                "mode": "managed",
                "sshTarget": "",
                "sshDestination": { "host": "mud.example.com", "username": "muduser", "port": 2222 },
                "remoteUrl": "",
                "hasPairingToken": false,
            })
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), STRUCTURED_MANAGED);
        let reloaded = load(&path);
        assert_eq!(
            reloaded.configured().unwrap().managed_destination(),
            Ok(ManagedDestination::Server(server()))
        );
        assert_eq!(
            serde_json::to_value(reloaded.runtime_connection_config()).unwrap(),
            serde_json::json!({
                "mode": "local",
                "stateUrl": format!("ws://127.0.0.1:{SSH_FORWARD_PORT}/state"),
                "authenticationToken": null,
            })
        );
    }

    #[test]
    fn structured_managed_restart_compares_each_field_and_distinguishes_omitted_port() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let default_port = SshDestination {
            port: None,
            ..server()
        };
        let initial = ConnectionConfigStore::new(path.clone(), LoadedConfig::Unconfigured);
        initial.save(server_update(default_port.clone())).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert!(saved["sshDestination"].get("port").is_none());
        let running = load(&path);
        assert_eq!(
            running.configured().unwrap().managed_destination(),
            Ok(ManagedDestination::Server(default_port.clone()))
        );
        let store = ConnectionConfigStore::new(path.clone(), running);
        for destination in [
            SshDestination {
                host: "other.example".into(),
                ..default_port.clone()
            },
            SshDestination {
                username: "other".into(),
                ..default_port.clone()
            },
            SshDestination {
                port: Some(22),
                ..default_port.clone()
            },
        ] {
            let status = store.save(server_update(destination.clone())).unwrap();
            assert!(status.pending_restart);
            assert_eq!(
                status.running.unwrap().ssh_destination.as_ref(),
                Some(&default_port)
            );
            assert_eq!(status.saved.unwrap().ssh_destination, Some(destination));
        }
        let alias: ConnectionSettingsUpdate =
            serde_json::from_str(r#"{"mode":"managed","sshTarget":"mud.example.com"}"#).unwrap();
        assert!(store.save(alias).unwrap().pending_restart);
        assert!(
            !store
                .save(server_update(default_port))
                .unwrap()
                .pending_restart
        );
        for mode in [TunnelMode::Local, TunnelMode::External] {
            store.save(server_update(server())).unwrap();
            let status = store
                .save(ConnectionSettingsUpdate {
                    mode,
                    ..server_update(server())
                })
                .unwrap();
            assert!(status.pending_restart);
            assert!(status.saved.unwrap().ssh_destination.is_none());
            let persisted: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!(persisted.get("sshDestination").is_none());
            assert!(persisted.get("sshTarget").is_none());
        }
    }

    #[test]
    fn structured_save_rejections_and_failed_persistence_preserve_direct_binding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let direct = direct_config("wss://imp.example/state", VALID_TOKEN);
        persist_config(&path, &direct, true).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut store = ConnectionConfigStore::new(path.clone(), load(&path));
        let before = store.settings().unwrap();

        for target in ["avatar", " "] {
            let update = ConnectionSettingsUpdate {
                ssh_target: target.into(),
                ..server_update(server())
            };
            assert_eq!(store.save(update).unwrap_err(), CONFLICTING_DESTINATIONS);
        }
        let invalid = SshDestination {
            host: " bad".into(),
            ..server()
        };
        assert!(store.save(server_update(invalid)).is_err());
        store.persist = failing_persist;
        assert_eq!(
            store.save(server_update(server())).unwrap_err(),
            "simulated persistence failure"
        );
        assert_eq!(store.settings().unwrap(), before);
        assert_eq!(std::fs::read(&path).unwrap(), original);

        store.persist = persist_config;
        assert!(store
            .save(direct_update("wss://other.example/state", None))
            .is_err());
        assert!(
            !store
                .save(direct_update("wss://imp.example/state", None))
                .unwrap()
                .pending_restart
        );
        assert!(store.save(server_update(server())).unwrap().pending_restart);
        assert!(store
            .save(direct_update("wss://imp.example/state", None))
            .is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), STRUCTURED_MANAGED);

        let mut update = direct_update("wss://imp.example/state", Some(VALID_TOKEN));
        update.ssh_destination = Some(server());
        let status = store.save(update).unwrap();
        assert!(!status.pending_restart);
        assert!(status.saved.unwrap().ssh_destination.is_none());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    const CODE_FIXTURE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/direct-connection-codes.json"
    );

    fn code_update(code: &str) -> ConnectionSettingsUpdate {
        ConnectionSettingsUpdate {
            connection_code: Some(code.into()),
            ..direct_update("", None)
        }
    }

    fn code_fixture() -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(CODE_FIXTURE).unwrap()).unwrap()
    }

    fn first_valid_vector(field: &str) -> String {
        code_fixture()["valid"][0][field].as_str().unwrap().into()
    }

    #[test]
    fn shared_connection_code_vectors() {
        let fixture = code_fixture();
        let valid = fixture["valid"].as_array().unwrap();
        let invalid = fixture["invalid"].as_array().unwrap();
        assert!(!valid.is_empty() && !invalid.is_empty());
        for vector in valid {
            let name = vector["name"].as_str().unwrap();
            let code = vector["code"].as_str().unwrap();
            let updated = TunnelConfig::default()
                .updated(code_update(code))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(
                updated,
                direct_config(
                    vector["endpoint"].as_str().unwrap(),
                    vector["token"].as_str().unwrap()
                ),
                "{name}"
            );
        }
        for vector in invalid {
            let name = vector["name"].as_str().unwrap();
            let code = vector["code"].as_str().unwrap();
            let error = TunnelConfig::default()
                .updated(code_update(code))
                .expect_err(name);
            assert_eq!(error, CODE_INVALID, "{name}");
        }
    }

    #[test]
    fn connection_code_conflicts_reject_before_decoding() {
        let code = first_valid_vector("code");
        let mut cases = Vec::new();
        for mode in [TunnelMode::External, TunnelMode::Local, TunnelMode::Managed] {
            cases.push(ConnectionSettingsUpdate {
                mode,
                ..code_update(&code)
            });
        }
        for edit in [
            |u: &mut ConnectionSettingsUpdate| u.remote_url = "wss://imp.example/state".into(),
            |u: &mut ConnectionSettingsUpdate| u.pairing_token = Some(VALID_TOKEN.into()),
            |u: &mut ConnectionSettingsUpdate| u.ssh_target = "avatar".into(),
            |u: &mut ConnectionSettingsUpdate| u.ssh_destination = Some(server()),
            |u: &mut ConnectionSettingsUpdate| u.connection_code = Some(String::new()),
        ] {
            let mut update = code_update(&code);
            edit(&mut update);
            cases.push(update);
        }
        for update in cases {
            assert!(
                matches!(
                    TunnelConfig::default().updated(update.clone()),
                    Err(CODE_CONFLICT | CONFLICTING_DESTINATIONS)
                ),
                "{update:?}"
            );
        }
    }

    #[test]
    fn connection_code_debug_and_errors_never_reveal_secrets() {
        let code = first_valid_vector("code");
        let token = first_valid_vector("token");
        let update = code_update(&code);
        let mut manual = direct_update("wss://imp.example/state", Some(VALID_TOKEN));
        manual.connection_code = Some(code.clone());
        for debug in [format!("{update:?}"), format!("{manual:?}")] {
            assert!(!debug.contains(&code) && !debug.contains(&token));
            assert!(!debug.contains(VALID_TOKEN));
            assert!(debug.contains("<redacted>"));
        }
        let error = TunnelConfig::default()
            .updated(code_update(&format!("{code}x")))
            .unwrap_err();
        assert!(!error.contains(&token) && !error.contains("imp1"));
    }

    #[test]
    fn connection_code_save_replaces_atomically_and_failures_preserve_prior_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let prior = direct_config("wss://old.example/state", VALID_TOKEN);
        persist_config(&path, &prior, true).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut store = ConnectionConfigStore::new(path.clone(), load(&path));
        let code = first_valid_vector("code");

        assert_eq!(
            store.save(code_update(&format!("{code}."))).unwrap_err(),
            CODE_INVALID
        );
        let mut mixed = code_update(&code);
        mixed.pairing_token = Some(VALID_TOKEN.into());
        assert_eq!(store.save(mixed).unwrap_err(), CODE_CONFLICT);
        store.persist = failing_persist;
        assert_eq!(
            store.save(code_update(&code)).unwrap_err(),
            "simulated persistence failure"
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(
            store.settings().unwrap().saved.unwrap().remote_url,
            "wss://old.example/state"
        );

        store.persist = persist_config;
        assert!(store.save(code_update(&code)).unwrap().pending_restart);
        let persisted: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let object = persisted.as_object().unwrap();
        assert_eq!(object.len(), 3);
        assert_eq!(object["mode"], "direct");
        assert_eq!(object["remoteUrl"], first_valid_vector("endpoint"));
        assert_eq!(object["pairingToken"], first_valid_vector("token"));
    }

    #[test]
    fn connection_code_wire_presence_is_strict() {
        let code = first_valid_vector("code");
        let parse = |extra: &str| {
            serde_json::from_str::<ConnectionSettingsUpdate>(&format!(
                r#"{{"mode":"direct","connectionCode":"{code}"{extra}}}"#
            ))
        };
        let update = parse("").unwrap();
        assert_eq!(update.connection_code.as_deref(), Some(code.as_str()));
        assert!(update.remote_url.is_empty() && update.pairing_token.is_none());

        for extra in [
            r#","remoteUrl":"""#,
            r#","remoteUrl":"wss://imp.example/state""#,
            r#","pairingToken":null"#,
            r#","pairingToken":"""#,
            r#","sshTarget":"""#,
            r#","sshDestination":null"#,
        ] {
            let error = parse(extra).err().unwrap().to_string();
            assert!(error.contains(CODE_CONFLICT), "{extra}: {error}");
            assert!(!error.contains(&code), "{extra}");
        }
        for wire in [
            r#"{"mode":"direct","connectionCode":null}"#,
            r#"{"mode":"direct","connectionCode":5}"#,
            r#"{"mode":"direct","connectionCode":["imp1.secret"]}"#,
            r#"{"mode":"direct","connectionCode":{"k":"imp1.secret"}}"#,
        ] {
            let error = serde_json::from_str::<ConnectionSettingsUpdate>(wire)
                .err()
                .unwrap()
                .to_string();
            assert!(error.contains(CODE_INVALID), "{wire}: {error}");
            assert!(!error.contains("secret"), "{wire}");
        }

        let manual: ConnectionSettingsUpdate = serde_json::from_str(
            r#"{"mode":"direct","remoteUrl":"wss://imp.example/state","pairingToken":null}"#,
        )
        .unwrap();
        assert!(manual.pairing_token.is_none() && manual.connection_code.is_none());
        let existing = direct_config("wss://imp.example/state", VALID_TOKEN);
        assert_eq!(existing.updated(manual).unwrap(), existing);
    }

    #[test]
    fn connection_code_rotates_token_and_covers_first_save_and_mode_switch() {
        let token = first_valid_vector("token");
        let endpoint = first_valid_vector("endpoint");
        let rotated = TunnelConfig::default()
            .updated(code_update(&first_valid_vector("code")))
            .unwrap();
        let existing = direct_config(&endpoint, VALID_TOKEN);
        let updated = existing
            .updated(code_update(&first_valid_vector("code")))
            .unwrap();
        assert_eq!(updated, direct_config(&endpoint, &token));
        assert_eq!(updated, rotated);
        assert!(!existing.same_route(&updated));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel.json");
        let store = ConnectionConfigStore::new(path.clone(), load(&path));
        assert!(
            store
                .save(code_update(&first_valid_vector("code")))
                .unwrap()
                .pending_restart
        );
        let LoadedConfig::Configured(saved) = load(&path) else {
            panic!("expected the first save to create a Direct config");
        };
        assert_eq!(saved, direct_config(&endpoint, &token));

        let local = dir.path().join("local.json");
        std::fs::write(&local, r#"{"mode":"local"}"#).unwrap();
        let store = ConnectionConfigStore::new(local.clone(), load(&local));
        store
            .save(code_update(&first_valid_vector("code")))
            .unwrap();
        assert_eq!(
            load(&local),
            LoadedConfig::Configured(direct_config(&endpoint, &token))
        );
    }

    fn tempdir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "imp-tunnel-config-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
