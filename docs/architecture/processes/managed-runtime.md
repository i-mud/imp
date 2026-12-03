# Managed runtime lifecycle

## Why this is a process card

The runtime has independent process owners on both producer and consumer hosts.
Imp may own a same-host node, an optional authenticated gateway, a Managed
SSH gameplay forward, and a separate diagnostic child. The MUD client
remains operator-owned.

Those lifecycles must stay separate. A MUD-client adapter always talks to the
Imp node on its own host; remote access is node-to-UI transport rather than
client-adapter transport.

## Ownership

| Resource                                    | Owner                           | Lifecycle                                                          |
| ------------------------------------------- | ------------------------------- | ------------------------------------------------------------------ |
| TinyFugue session                           | operator                        | started and stopped interactively                                  |
| TinyFugue capture/select/action definitions | TinyFugue startup config        | fixed named `/def`; repeated loads replace                         |
| TinyFugue per-dispatch action helper        | TinyFugue `/quote`              | reader loss or one line ends it; guarded macro replaces it         |
| TinyFugue feed-readiness watcher            | TinyFugue `/quote`              | one reload-safe job; bounded 1s reads; exits on stdout reader loss |
| TinyFugue spool/feed                        | `imp-feed.service`              | one locked process, `Restart=on-failure`                           |
| Mudlet profile/session                      | operator / Mudlet               | normal Mudlet profile lifecycle                                    |
| Mudlet Lua adapter + helper                 | Mudlet profile / spawned helper | package loads per profile; helper follows package lifecycle        |
| VPS Imp node                                | `imp-relay.service`             | `systemd --user`, `Restart=on-failure`                             |
| desktop same-host Imp node                  | desktop `NodeSupervisor`        | supervised in every desktop connection mode                        |
| VPS authenticated gateway                   | `imp-gateway.service`           | loopback user service; state/action only                           |
| desktop authenticated gateway               | desktop `GatewaySupervisor`     | active only when producer-side WSS is enabled                      |
| Managed SSH consumer forward on `8789`      | desktop `TunnelSupervisor`      | at most one owned child per Imp process                            |
| One-shot Managed SSH check or server setup  | native `ManagedCheck` slot      | one owned foreground SSH child per admitted operation              |
| healthy pre-existing relay on `8789`        | whoever started it              | Managed mode may adopt and monitor it; never owns or signals it    |
| WebSocket reconnect and HUD state           | `RelayStateSource` / HUD model  | transport-independent freshness presentation                       |

The released Linux bundle packages one self-contained frozen `imp-server`
multicall runtime. Its stable `imp-*` aliases select relay, gateway, feed,
feed-watch, action-consumer, direct-wss, direct-edge, and public-verify roles;
installed operation needs neither host Python nor a virtualenv. Source/developer
`uv` commands are a separate execution path.

The installed-bundle `imp-direct-wss` command provisions the VPS gateway under
the same target user's `systemd --user` manager; it does not itself configure DNS
or the reverse proxy. The installer selects server `ssh`, `direct`, or `none`.
Fresh interactive installs ask; fresh scripted installs require an explicit
mode. No-option upgrades and `none` preserve credentials and connection state;
`none` does not persist a transport transition or disable Direct.
Explicit SSH may stop/disable the gateway but retains its digest.
After a durable SSH edge commit, installer cleanup retains the disabled
gateway/edge state. A failed commit child is reconciled through credential-free
helper inspection: exact owned files, the original target UID/hostname, no
pending transaction, and an exact disabled/inactive service with no PID.
Interruption still exits nonzero; without this proof, connection restoration
applies. The credential is never changed.

All installer runs for a user serialize on an exclusive `flock` of
`~/.local/state/imp-install.lock`, taken before the footprint is inspected and
held until the installer and every child holding its descriptor exit; a caller
may pass an already-locked descriptor as fd 8. `deploy/host-readiness.sh` owns
the footprint, path checks, and fresh verdict. The locked verdict is
authoritative; the read-only observer is advisory. Fresh-only setup validates
every destination before provisioning, refuses absent-looking but
indeterminate state, and skips gateway and `direct-edge` work. Its rollback
keeps private recovery evidence outside the installation footprint until
startup bytes, unit absence, directory cleanup, and footprint all verify.
Standard-mode reports distinguish restored state from deliberately retained
Direct handoff or committed SSH state. A report failure never undoes a
completed installation; a visible report alone does not prove that its
directory entry was durably published.

Fresh automatic Direct installation delegates the root-managed public edge to
`imp_relay.direct_edge` (frozen role `direct-edge`): Debian/Ubuntu system-apt Caddy, direct DNS matching assigned
global IPs or explicitly authorized `--behind-nat` (one global IPv4 A, no AAAA),
dedicated exact-owned config/unit/marker, and a pending enabled/active rollback
record. Operator edges are never adopted. NAT config disables HTTP ACME challenges
but retains TLS-ALPN-01 through the operator's public TCP 443 forward.
Before offering NAT automatically, a read-only Python preflight must successfully
inspect interfaces and establish a nonlocal single global IPv4 A with no AAAA.
A valid empty/private-only interface result may qualify; failed or malformed
inspection never does. The installer requires explicit TCP 443 forwarding
confirmation and reruns authoritative NAT DNS validation before proceeding.
Explicit `--behind-nat` remains independent of interface discovery.
Trusted HTTPS 404 readiness precedes the installer's direct inherited-terminal
`imp-direct-wss setup --public-url ...` invocation; NAT adds `--verify-via-loopback`,
which dials only `127.0.0.1:443` while preserving the public TLS/SNI/Host identity.
Only that command generates or hands off a token (or, in a supporting bundle, a
connection code embedding it). Schema-3 owned state uses a
full `{http.request.orig_uri}` CEL allowlist: literal `/state`, `/action`, or
`/healthz`, optionally followed by literal `?` query, never a normalized `.path`.
The gateway independently rejects noncanonical targets and queries; no
authentication bypass was observed. Explicit Direct upgrades may migrate eligible
legacy policy even when the incoming gateway is disabled and inactive. Existing
credentials do not implicitly provision, rotate, or enable Direct. No-option
and `none` only attempt implicit migration when the original gateway was enabled
or active; `--no-start` uses this incoming snapshot without changing existing
user-service behavior. With both flags false, formerly Direct, now SSH upgrades
leave the retained legacy edge unqueried and unchanged, requiring no root/sudo
for it. Direct-to-`none` is preservation, not a disabling transition, and uses
the same predicate. The helper still accepts only exact version-1 direct/version-2
NAT config/unit/marker state, refusing pending transactions, wrong UID, or drift. Migration
preserves connection/topology/hostname, credentials, certificate data, and
service state; existing journal snapshots and commit/rollback restore the old
files/state on handled failure before edge commit, retaining the journal if restoration is incomplete.
When a missing `gateway.env` selects fresh setup, explicit Direct enable may
reuse exact committed schema-1/schema-2 state only for the same UID, hostname
and topology with intact masks and an exact loaded disabled/inactive unit with
PID 0 and no unrelated public listener. The legacy-version enable journal
recognizes only the precise stopped baseline and exact old/current templates.
It remains pending across policy validation, activation and the existing
new-token handoff; successful commit publishes schema 3. Installer enable
journals include a per-invocation transaction ID, checked before sudo and again
under the root lock by guarded commit/rollback. Guarded commit requires a
matching pending journal; absence is a failure. Guarded rollback remains a no-op
when the journal is absent. Automatic cleanup cannot act on an older or replaced
transaction. Rollback resets only the owned unit's failed state before proving
strict quiescence and restoring legacy policy and marker bytes. Existing journals are not permission
to resume setup, and no credential is reconstructed. Deliberate manual recovery
without an ID and ordinary policy-only migration retain their existing behavior.
An existing credential is preserved with an explicit not-verified continuation,
never treated as a newly authenticated handoff. Failed provisioning restores the
public listener and ordinary runtime/user-service state when no new credential
remains. If provisioning started and a new credential is present, possible
handoff conservatively retains the local identity/runtime for recovery while
restoring/closing its owned public-edge transaction. A replaced journal is left
untouched and reported for manual recovery. INT/TERM/HUP enter nonzero installer cleanup;
errexit and diagnostic-write failures cannot abort independent restoration
attempts after terminal loss. Restoration remains best-effort if service or
filesystem operations themselves fail.
The edge's durable pre-package journal precedes generated-file publication and
rolls interrupted preparation or failed masking back to absent, retaining
pre-existing masks; after package work begins protective masks remain.
Journal staging uses unique same-directory files; handled termination is deferred
through atomic publication, staging cleanup, and directory sync.
Package installation itself is not rolled back. This is not generic crash or
power-loss atomicity.

A pre-existing listener on the desktop node port `8787` is never adopted,
regardless of whether it looks like an Imp relay. The desktop node supervisor
either owns the child itself or reports the port unavailable.

Live VPS reboot verification confirmed that user lingering (`Linger=yes`) keeps
the VPS user units available without a root-owned service or administrative SSH
session: `imp-feed` and `imp-relay` returned before interactive login.
TinyFugue intentionally did not auto-start. The feed `Wants=` the relay but
does not `Require=` it: its publisher reconnect loop owns a relay outage.

Feed restart discards old raw spools under the producer lock, preserves the
normalized checkpoint, and atomically publishes a private `feed-ready` marker
with a new 32-hex incarnation. One TF-owned `imp-feed-watch` quote job observes
it once per second; reloads preserve live counters and do not add watchers.
Closing the quote pipe ends the helper. The packaged `feed-watch` role is
exposed through the stable `~/.local/bin/imp-feed-watch` CLI.

Readiness is not selection authority: the live TF hook reasserts the actual
foreground context or null selection. Only that selection can restore matching
checkpoint values via `select`; they remain stale until fresh authoritative
GMCP. An already-running TF with the old hook needs a one-time
`/load ~/.config/imp/capture.tf` after installation, before restart acceptance;
the new hook does not require a MUD reconnect to recover cached identity.

The hook also owns the current action-consumer quote ID: reselection replaces
only its previous live quote, including when readiness reasserts the same
context. Context equality alone cannot retire a duplicate helper. Feed SIGINT
and SIGTERM wake its stop event, cancel pending delivery, clear the context
marker, and close the publisher; polling and reconnect backoff do not defer
shutdown.

## TinyFugue identity bootstrap

The normalized checkpoint lives under `$XDG_RUNTIME_DIR` and does not survive
reboot. Without a matching checkpoint, the feed waits for character identity
from `Char.Status.character_name`.

Imp does not infer the local character from `Room.Players` or `Char.Group.List`
and sends no GMCP requests of its own.

## Runtime paths

### Desktop-local adapters

```text
MUD
  -> Mudlet or local TinyFugue
  -> client-specific adapter
  -> shared GMCP normalization/publisher
  -> desktop-owned Imp node on 127.0.0.1:8787
  -> RelayStateSource / separate one-shot ActionSink
```

The local node remains present even when the HUD itself is using Managed SSH,
External SSH, or Direct WSS to consume another node.

### TinyFugue on a VPS

```text
interactive TinyFugue
  -> fixed-path IMP2 fwrite hooks
  -> ~/.local/state/imp/spool (symlink)
  -> private $XDG_RUNTIME_DIR/imp/spool
  -> imp-feed (strict parse -> shared normalize -> selected publish)
  -> VPS Imp node on 127.0.0.1:8787
  -> either:
       desktop 127.0.0.1:8789 -> SSH -> VPS 127.0.0.1:8787
       or authenticated gateway on VPS 127.0.0.1:8788
          -> TLS reverse proxy -> WSS
  -> RelayStateSource / separate one-shot ActionSink
```

The TinyFugue reverse action hop reaches one helper whose context exactly
matches the selection. TinyFugue owns that asynchronous, world-pinned child.
It emits at most one line and exits; the fenced `/imp_send` macro starts the
next helper only when the context still matches.

The TinyFugue-facing spool is deliberately a drained regular file, not a FIFO.
TinyFugue's `fwrite()` performs a blocking open/write/close and has no
non-blocking mode: no reader or a full FIFO froze the interactive client. A
regular file returns immediately. The feed rotates fully drained generations
rather than truncating an inode TinyFugue may already have open.

Normal operation persists no raw diagnostic capture. An explicit
`--diagnostic-capture` option writes private, size-rotated files outside the
repository.

## Desktop tunnel boundary

The desktop node and desktop consumer transport are deliberately independent.

`NodeSupervisor` owns the bundled same-host Imp node on `127.0.0.1:8787`.
It never adopts a pre-existing listener, even one with a valid Imp `/healthz`
response. If another process owns the port, Imp reports the local node
unavailable and waits without replacing or signalling that process.

`TunnelSupervisor` owns only Managed SSH consumer transport. It invokes the
platform `ssh` client directly by argv and forwards:

```text
127.0.0.1:8789 -> SSH -> remote 127.0.0.1:8787
```

OpenSSH continues to own agent, `IdentityFile`, `ProxyJump`, `known_hosts`, and
host verification. An existing SSH target remains an opaque legacy string with
the historical options. A structured destination passes the validated host,
username (`-l`), and optional port (`-p`) as separate argv values. Username and
explicit port override configuration; an omitted port inherits it (normally
22). The host selects trusted OpenSSH configuration, not necessarily the final
network address: `HostName`, `Match`, identities and proxies can still apply.
Structured mode passes `StrictHostKeyChecking=yes`, `UpdateHostKeys=no`,
`VerifyHostKeyDNS=no` and `NoHostAuthenticationForLocalhost=no` to the target
client. The user's `CheckHostIP` policy still applies. These options neither
change the legacy command nor constrain independently launched proxy or jump
clients.

The desktop-owned client adds `-S none` and `-o ForkAfterAuthentication=no`.
OpenSSH's documented `none` control path disables both creation and reuse of
shared masters; the separate fork override prevents authentication-triggered
backgrounding. `ControlMaster=no` alone would still reuse an existing socket.
These command-line overrides do not edit SSH configuration, contact an existing
control socket, or stop an external master. See
[`ssh(1)`](https://man.openbsd.org/ssh.1#S) and
[`ssh_config(5)`](https://man.openbsd.org/ssh_config.5#ForkAfterAuthentication).

Unix support requires the proxy/jump client itself to stay foreground as well.
OpenSSH does not propagate the destination's `-S`/`-o` options to its generated
ProxyJump client. For each jump alias, put these before broader SSH defaults:

```sshconfig
Host my-jump
    ControlPath none
    ForkAfterAuthentication no
```

ProxyCommand programs must likewise avoid persistent multiplexing, background
forks, or independent sessions. An authenticated stock OpenSSH probe with
persistent jump-host defaults left a detached jump master after owner death,
even though the target client and forward were removed. This is an observed
limit, not hypothetical. The approved contract requires foreground proxy
configuration; Imp does not rewrite SSH configuration or construct proxy
commands to enforce it. Independently persistent nested clients are outside
the supported Unix runtime contract, not claimed contained.

At application startup, Managed mode classifies the `8789` consumer port as a
usable Imp relay, unrelated listener, or free port. A usable relay is adopted and
monitored without ownership. If it disappears and the port becomes free, the
same supervisor starts its own SSH child. An unrelated listener is left alone
and reported unavailable. Feed states `down`, `stale`, and `live` are all valid
relay health states and do not themselves trigger takeover.

Both forms of Managed SSH retain startup adoption. A live-selected Managed
supervisor instead waits for a free port and does not adopt a listener.
Neither the health probe nor a reachable port while the child is alive proves
which process accepted a state or action stream or which SSH destination it
reaches. A free-port probe is not a reservation, and Windows can share a
listener address. Structured settings do not change those limits.

External mode also consumes `127.0.0.1:8789`, but Imp owns no SSH process in
that mode. Local mode consumes the desktop node directly on `8787`. Direct WSS
uses neither consumer loopback port for the HUD connection.

The [Slice 29.3a forwarding experiment](../../audits/guided-ssh-forward.md)
does not provide a selectable consumer or change these rules. See the
[Guided SSH roadmap](../../roadmap.md#slice-29---connection-onboarding) for
subsequent negative gameplay evidence.

The Managed SSH dialog can explicitly check unsaved login details without
reading or writing saved settings. The check owns one foreground OpenSSH
child and uses its stdin/stdout for fixed `-W 127.0.0.1:8787` forwarding and
one read-only `/state` WebSocket. Neither Imp nor the directly launched
target client opens a listener for the diagnostic. The check does not probe
or adopt a port, issue a remote command, retry, or start gameplay consumers.
The target client uses strict verification in both login forms and disables
shared masters and authentication-triggered backgrounding.
On Windows, the check uses only the Windows system OpenSSH client under
`%SystemRoot%\System32\OpenSSH\ssh.exe`, reporting SSH unavailable if absent.
The gameplay supervisor's executable lookup is unchanged.

Each proxy or jump process used by the check must run with verified,
noninteractive foreground operation and no extra forwards or listeners.
The operator must configure this: the target client's overrides do not
propagate to nested processes, and Imp does not enforce their policy.
This diagnostic precondition does not change Managed gameplay configuration.

The check has five seconds for SSH and the state exchange, then a separate
one-second retirement budget. Cancellation requests cleanup; it is not
proof that the child and its owned processes exited. If native code cannot
confirm retirement during startup or teardown, it refuses further checks,
connection saves and live activations until Imp restarts. This fault takes
precedence over cancellation. It does not stop the running gameplay route,
and a late result cannot update a newer draft. A reloaded HUD page restores
the fault, and waits for a check started by the page it replaced, through
`managed_check_state`; no page can clear the fault.
Isolation from `8789` means a successful check says nothing about whether
the Managed gameplay forward can bind or which endpoint state and actions
will reach after activation.

`forwarding_unavailable` requires a forwarding refusal attributable to the
owned OpenSSH client. A missing relay doesn't necessarily produce that
evidence: if sshd confirms the channel but closes it before any relay bytes
arrive, `connection_failed` is the truthful result. Neither is a successful
connection check.

### Guided server setup (candidate)

`server_setup_capability` exposes whether the Windows build has a binding,
its version, source and archive SHA-256. `probe_managed_server` and
`install_managed_server` use the same native admission, request ordering,
cancellation and retirement rules as the existing Managed check. Check,
probe, install and connection saves exclude one another; the running
gameplay route remains independent. The probe and install own a foreground
SSH client, not the remote services or gameplay tunnel. On Windows the
target is pinned to system OpenSSH. See the
[trust boundary](../boundaries/trust-boundary.md#managed-ssh-server-setup-candidate).

The probe observes the shared installation lock without creating it.
After consent, remote admission and `install.sh --fresh-only` recheck
readiness under the same lock, held via an inherited file description.
The runner is given its own session with redirected I/O and keeps the lock
through outcome publication. The foreground SSH session stays open while
waiting for it; the server's user manager may otherwise stop after the last
session. **Stop waiting**, timeout or link loss is not remote cancellation
or evidence of rollback. Reconciliation is a new read-only probe, not a
retry. Runner survival across disconnect, session cleanup or reboot is not
guaranteed. The installer does not enable lingering.

The setup UI keeps nine evidence stages distinct:

1. **SSH sign-in and server command:** a validated response proves the fixed
   command answered.
2. **Fresh installation admitted:** the host admitted a specific attempt
   under the lock.
3. **Installation transaction completed:** this does not depend on the
   report having been published successfully.
4. **Matching installed runtime verified:** immediate post-install checks
   include the version, `runtime-check`, readiness and no Direct setup.
5. **TinyFugue capture line:** inserted, already present, needs review, or
   unknown. A missing or unconfirmed report cannot say what changed.
6. **User services active and relay healthy:** both user units are active
   and the local loopback health probe answered. This is separate from
   runtime verification.
7. **Check connection from this PC:** the existing Managed check received
   Imp state protocol over SSH, even if the feed is down or stale.
8. **Save and connect:** the player explicitly applies the gameplay route.
9. **Intended character’s live vitals:** confirmed by the player during
   play, not inferred from setup, connectivity or a retained snapshot.

The runner validates and confirms report durability separately from
outcome publication and the flush of restored filesystems before
classifying a rollback as safe to retry.

A probe reports current installation, service and health observations beside
the recorded attempt, not in place of it. A matching historical archive and
version don't attest to the current installed bytes; only the immediate,
coherent install result can report current verification. A held shared lock
doesn't establish the state of a particular attempt. Missing or invalid
outcomes stay unresolved; all attempts are scanned for unresolved blockers,
even when another attempt reported no changes. The operator
[reviews retained evidence](../../../deploy/README.md#guided-setup-recovery)
before creating any `resolved` marker. Later runs don't delete that evidence.

**Continue** returns to the existing Managed check, which can establish
relay reachability from the PC, but doesn't change settings. Only an explicit
**Save and connect** can activate a different gameplay route. Neither the
probe's local relay health nor its Direct configuration observation proves
gateway reachability. The player checks that capture loads before login and
that the intended character's vitals visibly update; live vitals do not
prove load order.

Gameplay runtime diagnostics preserve the same UI boundary. Local mode reads
`NodeSupervisor` diagnostics; Managed/External loopback consumption uses tunnel
diagnostics; Direct WSS uses its socket lifecycle. Components still receive only
the existing connection/freshness presentation.

Native consumer configuration remains in the historical application-config
`tunnel.json`. If the file is absent, startup leaves it absent and the
desktop's state and action consumers are disabled. If an existing file is
unreadable or invalid, startup also disables the consumers, reports settings
unavailable rather than first use, and does not overwrite the file. A valid
legacy configuration without `mode` is still External, not unconfigured.
The local node and Mudlet package provisioning remain independent of the
consumer choice.

`ConnectionConfigStore` exposes renderer-safe summaries of the running
selection and the saved settings: mode, SSH target or structured destination,
Direct URL, and whether a Direct token exists. Reads through the settings API
never return the token or a digest. The native store compares the saved
configuration with the running selection, including the actual credential,
and exposes only the pending flag. A token-only replacement on the same
endpoint is therefore a different route even when the summaries look alike.

Writes are canonical by mode. Local and External clear unrelated transport
material; Managed persists either the legacy `sshTarget` string or the
structured `sshDestination` object with `host`, `username`, and optional `port`,
never both. A mixed form on disk, or both populated in the settings IPC, is
invalid. A legacy target is not parsed or migrated to structured fields.
Direct requires the strict `wss:` endpoint plus a canonical 256-bit pairing
token. Switching away from Direct removes the stored Direct URL and credential.
When the saved mode is Direct and a token exists, the connection dialog
requires an inline confirmation before submitting a mode-away save. Cancel
preserves the saved configuration and pending edits without submitting; Close
and Escape never confirm. Changing the destination mode or SSH login details,
or a failed save, requires fresh confirmation. Returning to Direct requires the URL and token;
if the token is unavailable, deliberate server-side rotation obtains a new one.
This renderer warning does not change native validation or canonical deletion.

Omitting the token in a Direct save retains the stored token only for the same
validated WSS state URL, including the host, effective port, and full path.
Identical URL strings match. Different spellings may match by parsed URL
equality only when both use ASCII letters or digits and `:/.-_[]` (for example,
host case differences or an explicit `:443`). Otherwise the spelling must
match exactly. No DNS or redirects are used to decide identity, and the
configured URL is stored as supplied. A different endpoint needs an explicit
token. A supplied token is always validated as a replacement; saving on the
desktop does not rotate the server credential.

Configuration persistence stages a complete replacement before replacing
`tunnel.json`; failed validation or persistence leaves the previous
configuration intact. An invalid or unreadable configuration is not writable
through the manager. Dismissing first-use setup writes only a HUD preference,
not connection settings.

Native setup selects the startup route and constructs its supervisors.
`ConnectionConfigStore` owns the running selection and the selected tunnel
supervisor. A page receives its consumer configuration only through the
native boot tuple. A superseded generation is `stale` before save admission
and cannot write anything. A current page reserves the transition and save
admission; a check in progress, a retirement fault or shutdown can refuse
admission. Other saves are refused and page boots wait for settlement.

Save and connect validates and persists one exact candidate and activates
that same candidate, including when switching into, out of, or between
Managed SSH routes. For a changed route into Managed, a bind probe on `8789`
preflights the candidate before writing. An occupied port is refused unless
the outgoing Managed supervisor reports its own forward live. Cutover
revokes the old generation and running selection before stopping anything.
Only the outgoing Managed supervisor is retired, and retirement must be
confirmed before proceeding. External forwards, adopted listeners, the
local node and the producer-side gateway are left alone. A Managed
replacement rechecks the port after cutover and prepares a worker behind a
launch gate; the gate admits no SSH process until the final commit.

The store lock precedes the check/save admission lock when both are needed;
neither is held for disk I/O, port probes, retirement or worker preparation.
The final commit installs the replacement supervisor, releases its gate and
publishes the running selection before a page can boot on it. Shutdown
closes admission before signalling the selected supervisor. It waits for
the check or save only until the common six-second deadline; the Managed
join has at most the time remaining, capped at four seconds. An already
admitted process create can race the stop within its native containment.

A pre-cutover refusal does not write. Equivalent routes save as `unchanged`
without replacing the page or supervisor; a save without live activation,
including when exit wins before cutover, can leave the candidate
`restart_required` while the old route remains selected. Once the old route
is revoked, failure leaves the candidate saved but not activated, never
resuming the old route. A gameplay retirement fault observed at the
post-save activation decision also makes the save non-resumable. An offline
replacement that activated stays selected; it does not fall back. See the
[route and failure matrices](connection-lifecycle.md#live-route-replacement).

## Native desktop lifetime ownership

The node and gateway share the desktop's `RuntimeOwner` and keep their
bundled sidecar resolution and argv. Each Managed SSH attempt owns a
separate native process tree; the one-shot Managed check has separate
ownership. Managed SSH keeps the same foreground/nonpersistent policy when
saving and connecting live.

The spawn API accepts executable, argv, and stdout policy rather than silently
discarding `std::process::Command` settings. Runtime children inherit cwd and
environment and are hidden on Windows. Supervisors use null stdin and piped
stderr; node and gateway stdout remains piped for diagnostics. Gameplay
Managed SSH sends stdout, including synchronous `LocalCommand` output, to the
null device. The one-shot check pipes all three streams for protocol exchange
and bounded native error classification.

### Windows

Each owner holds the sole non-inheritable handle to an unnamed Job Object
with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. `CreateProcessW` uses
`PROC_THREAD_ATTRIBUTE_JOB_LIST` to assign membership before the child can run;
there is no spawn-then-assign or suspended-but-unassigned interval.
Only the child's standard-input/output/error handles are inherited.
Normal descendants inherit the job; breakaway is not enabled. External
services and processes created through independent brokers are not claimed.

A Managed attempt terminates only its job and checks for zero active
processes and a signaled direct-child handle before retrying. An adopted
listener does not enter the job. Abrupt desktop termination closes all its
job handles in the kernel without Rust destructors or Tauri callbacks.
An incompatible enclosing job, failed container setup, or failed process
creation returns an error rather than launching outside ownership.
Windows 10 or newer is required by the atomic job-list creation attribute.

Executable lookup follows Rust 1.98.1
[`Command`](https://doc.rust-lang.org/1.98.1/std/process/struct.Command.html#platform-specific-behavior)
before process creation, rather than `CreateProcessW`'s implicit search.
Bare names search the application,
system, Windows, then inherited PATH directories; cwd is not added implicitly.
Explicit paths keep Rust's extension and path-conversion rules. The resolved
image is passed as non-null `lpApplicationName` without changing Job List
assignment, handle inheritance, creation flags, or stdio.

### Linux and macOS source builds

Each owned tree has a small guardian running the current executable before
Tauri initialization. The desktop alone holds the write end of its lifetime
pipe. Kernel EOF after desktop death causes the guardian to kill the child's
private process group and reap it; a group alone would not provide that
parent-death trigger. The guardian has a separate session. Linux enables
subreaper reaping of in-group descendants and gives the direct runtime child
`PR_SET_PDEATHSIG(SIGKILL)` with a parent recheck before exec. That signal is
not inherited by grandchildren. macOS uses group signalling and waits for the
group to disappear; its init process, not a Linux-style subreaper, reaps orphans.
Both preserve the runtime's raw exit status/signals through the control socket.

This is narrower than Windows Job containment: a descendant that deliberately
changes process group/session can escape. A stopped or failed guardian also
cannot provide the same kernel-enforced tree guarantee. Neither source-build
target has desktop release acceptance; see the current evidence and limits in
[`../../status.md`](../../status.md).

Tauri dev/Cargo wrappers and the frontend dev server are not runtime-owned.
Only explicit native runtime spawns enter containment; WebView processes
remain platform-owned.

### Managed worker retirement

During startup, readiness, and retry, the worker retains the attempt's
original handles. It waits for the Unix guardian's checked exit record
or the Windows job and child evidence, then for SSH stderr draining to
finish, with a one-second cleanup budget. A failed cleanup stops retries;
the worker's result retains the original handles.

Stopping the supervisor wakes its waits and fences later work. A native
spawn already admitted when cancellation arrives can still finish. The
supervisor confirms retirement only after the worker returns and releases
the attempt. The four-second outer deadline covers an in-flight loopback
port watch or interruptible startup plus attempt cleanup. Unconfirmed
retirement latches even after a late worker exit. The supervisor retains the
thread or ownership evidence when available; a panicked worker may have
already unwound its handles, which is not proof of retirement. A retired
supervisor is not reusable. A live replacement waits for an available
forwarding port and cannot adopt an observed conflicting listener. See
[live route replacement](connection-lifecycle.md#live-route-replacement).

## Failure boundaries

| Failure                                        | Recovery / visible result                                                                |
| ---------------------------------------------- | ---------------------------------------------------------------------------------------- |
| desktop-owned node exits or becomes unhealthy  | `NodeSupervisor` terminates only its owned child and retries with bounded backoff        |
| desktop node port `8787` already occupied      | report local node unavailable; never adopt, replace, bind over, or kill the owner        |
| VPS relay process exits                        | systemd restarts it; publishers reconnect; remote HUD clients reconnect                  |
| gateway process exits                          | its owning supervisor/systemd restarts it; node/feed continue independently              |
| feed process exits                             | lock releases with the process; systemd starts one replacement                           |
| normalized TinyFugue checkpoint lost at reboot | feed waits for `Char.Status.character_name` before publishing character state            |
| TinyFugue absent                               | VPS services stay healthy; node reports feed down/stale                                  |
| spool target replaced                          | next TinyFugue hook call reopens the stable path                                         |
| Managed SSH child exits / network drops        | supervisor retries with capped backoff; HUD reconnects                                   |
| healthy Imp relay already owns `8789`          | Managed mode adopts and monitors it; spawns no child                                     |
| adopted `8789` relay disappears                | Managed mode starts its own SSH child once the port is free                              |
| unrelated process owns `8789`                  | report transport unavailable; spawn, bind, and kill nothing                              |
| Mudlet helper exits                            | that profile stops producing/consuming until its adapter lifecycle starts a helper again |
| TinyFugue closes action pipe reader            | idle helper writes nothing, closes its WebSocket, and exits                              |
| Imp closes                                     | stop owned node, gateway and SSH trees; report unconfirmed SSH retirement                |

## Source and checks

- `integrations/tinyfugue/src/imp_tf/feed.py` - per-world feed orchestration
- `integrations/tinyfugue/src/imp_tf/spool.py` - private spool and producer lock
- `integrations/tinyfugue/src/imp_tf/action_consumer.py` - context-bound
  fixed-macro delivery
- `integrations/tinyfugue/src/imp_tf/diagnostics.py` - opt-in bounded capture
- `integrations/tinyfugue/imp.tf` - idempotent fixed-path hooks
- `integrations/tinyfugue/src/imp_tf/feed_watch.py` - bounded readiness/reader-loss watch
- `services/relay/src/imp_relay/server_runtime.py` - frozen roles and stable aliases
- `deploy/systemd/` - VPS user units
- `apps/desktop/src-tauri/src/tunnel.rs` - SSH child ownership and adopted-endpoint watch
- `apps/desktop/src-tauri/src/managed_check.rs` and `managed_check/` - explicit
  check ownership, cancellation, SSH stdio and native state classification
- `apps/desktop/src-tauri/src/node.rs` and `gateway.rs` - sidecar supervision
- `apps/desktop/src-tauri/src/runtime.rs` and `runtime/` - platform lifetime ownership
- `apps/desktop/src-tauri/src/tunnel_config.rs` - native connection validation,
  canonical persistence, runtime projection, and renderer-safe settings store
- `apps/desktop/src/lib/tunnel.ts` - transport-independent diagnostic polling
  plus native connection-settings command wrappers
- `apps/desktop/src/components/ConnectionDialog.svelte` - native transport
  management UI

Relevant regression checks live in `integrations/tinyfugue/tests/test_spool.py`,
`test_feed.py`, `test_action_consumer.py`, `test_diagnostics.py`,
`apps/desktop/src-tauri/src/tunnel.rs`,
`apps/desktop/src-tauri/src/tunnel_config.rs`, and
`apps/desktop/test/tunnel.test.ts`.

Native subprocess regressions live in
`apps/desktop/src-tauri/tests/runtime_ownership.rs` and
`apps/desktop/src-tauri/tests/windows_executable_resolution.rs`, enabled by the
`runtime-acceptance` feature in Windows CI. Windows/Linux observers register
retained process identities before remaining metadata validation or handshakes;
other Unix observers register connected self-exit channels before response
validation. Partial setup failures retain their original error during cleanup.
Real window-close/hard-termination acceptance uses
`scripts/test-native-ownership.ps1`; its isolated config/build procedure is in
[`../../development.md`](../../development.md).

## Verification

### Slice 11 authenticated WSS live verification — 2026-09-27

Live operator verification covered both desktop transport modes:

- The public TLS edge exposed only port 443 through Caddy. The relay remained
  bound to `127.0.0.1:8787` and the authenticated gateway remained bound to
  `127.0.0.1:8788`.
- A publicly trusted TLS certificate was used for the Direct WSS endpoint.
  `/healthz` succeeded through the public edge, while `/ingest` and
  `/action-consumer` returned `404`.
- With no Windows listener on local port 8787, an invalid pairing token was
  rejected with WebSocket close code `1008`. A valid token received
  `hello`, retained `snapshot`, and `status` frames through Direct WSS.
- The Windows Tauri application loaded current character state through Direct
  WSS, received live state changes, and successfully sent an outbound action.
- Stopping the gateway and starting it again caused the running desktop to
  disconnect and recover automatically. State and outbound actions worked
  again without restarting the application.
- Restoring the previous managed-SSH desktop configuration re-established the
  local SSH forward and restored live state and outbound actions without any
  relay or feed reconfiguration.
- The relay, feed, and gateway user services were left enabled for boot.

Status: verified for the established service/tunnel lifecycle, including
adopted-endpoint takeover - a Windows-native run adopted a manual SSH forward
exposing the remote Imp relay and, when that forward was terminated, took
the forward over with its own supervised child without a restart. That run
performed no VPS reboot and did not confirm the child's parent PID.

The context/action path is also live-verified. The connectionless TinyFugue
procedure in `integrations/tinyfugue/README.md` exercised exact-current
delivery, context fences, helper replacement/loss, relay restart, and prompt
shutdown on the pinned TinyFugue build. Separate native UI acceptance sent a
real `look` action through the relay and TinyFugue path to the MUD. The precise
scope of that evidence remains recorded in `docs/status.md`.

### Slice 16 desktop-local node transport verification — 2026-10-02

Windows-native acceptance verified the desktop-local node as a producer-neutral
transport boundary:

- The desktop-owned same-host node remained on `127.0.0.1:8787` regardless of
  whether the HUD consumed Local, Managed SSH, or Direct WSS transport.
- A pre-existing listener on the local-node port is refused rather than adopted,
  so an old SSH forward cannot masquerade as the adapter's same-host node.
- Managed and External SSH consume through the separate loopback endpoint
  `127.0.0.1:8789`, forwarding to remote relay port `8787`.
- With producer-side WSS enabled, the same desktop also owned an authenticated
  gateway on `127.0.0.1:8788`.
- The packaged node and gateway used the same frozen `imp-node`
  executable/runtime and returned their distinct expected `/healthz` shapes.
- The gateway rejected a wrong pairing token with WebSocket close code `1008`,
  authenticated before relay access, preserved exact protocol-v2 state/context,
  and routed trusted actions through the relay broker.
- Local TinyFugue and local Mudlet both produced state and completed trusted
  action delivery through the desktop-owned node.
- A reverse OpenSSH tunnel to the VPS carried Mudlet-backed state and a real
  trusted `look` action from a remote client through the local node.
- For public-WSS acceptance, the established VPS Caddy TLS edge was temporarily
  connected by reverse SSH to the Windows desktop-owned gateway. `/healthz`
  succeeded publicly, `/ingest` remained `404`, Mudlet-backed state arrived over
  WSS, and a real `look` action traversed the full path to the MUD.
- The temporary tunnel was removed afterwards and the normal VPS
  `imp-gateway.service` was restored on loopback `8788` and verified healthy.
- Final simultaneous acceptance left Mudlet attached to the local node while
  the HUD ran in Managed mode. Windows showed `imp-node.exe` listening on
  `8787` and the Imp-owned `ssh.exe` listening on `8789` with
  `-L 127.0.0.1:8789:127.0.0.1:8787`. The two health endpoints exposed
  different retained sequence numbers, and the remote TinyFugue trusted-action
  path still delivered `look`.

This evidence verifies that MUD-client adapters remain attached to a same-host
node while SSH and authenticated WSS remain independent node-to-UI transport
choices.

The deterministic gate and the live evidence prove different things, and neither
substitutes for the other. The gate proves unit-level invariants: a restarted
feed restores matching checkpoint values only after live TF reselection, through
`select` as stale, and fresh authoritative GMCP alone restores liveness. The
relay retains snapshots and advances its sequence only on changed state
(`integrations/tinyfugue/tests/test_feed.py`,
`services/relay/tests/test_server.py`, `tests/e2e/relay_roundtrip.py`). It
cannot observe a real VPS reboot, actual `systemd` lingering, real
OpenSSH/network recovery, the VPS loopback listener, or the post-reboot
AVATAR/TinyFugue identity bootstrap; those are the `Real VPS/systemd behavior`,
`Actual OpenSSH child`, `Relay bind`, `Identity bootstrap`, and
`TinyFugue GMCP login hook` rows of the live-evidence table in `docs/status.md`.

Live activation between Local, External and Direct (Slice 29.5b) is
verified by native store and admission tests, the authenticated Direct
fixture and installed candidate acceptance, not by the live evidence above.
See [Slice 29 status](../../status.md#slice-29---connection-onboarding).
