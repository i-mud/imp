# Roadmap

Tracks completed implementation slices, the active slice, and provisional
work queued behind it.

- What exists today, and the evidence behind it, lives in
  [`status.md`](status.md). If a claim appears in both files, `status.md` wins.
- The active slice may record remaining scope while implementation is underway.
- Candidate work remains provisional. Live evidence that exposes a more urgent
  defect can reorder it; a roadmap entry is not a commitment to build it next.

No dates. Planned work describes intent rather than behavior; implemented
claims belong in `status.md` and the relevant architecture documents.

## Progress

| Work                                                                        | Status      | Historical marker                             |
| --------------------------------------------------------------------------- | ----------- | --------------------------------------------- |
| Slice 1 - Bootstrap baseline                                                | ✅ Complete | `bootstrap-baseline`                          |
| Slice 2 - Real GMCP end to end                                              | ✅ Complete | `real-gmcp-e2e`                               |
| Post-Slice 2 - Managed runtime implementation                               | ✅ Complete | `managed-runtime`                             |
| Slice 3 - CI baseline                                                       | ✅ Complete | `ci-baseline`                                 |
| Slice 4 - Managed runtime verification                                      | ✅ Complete | `managed-runtime-e2e`                         |
| Slice 5 - HUD UI refinement                                                 | ✅ Complete | `hud-ui-refinement`                           |
| Slice 6 - Alerts and window polish                                          | ✅ Complete | `alerts-window-polish`                        |
| Slice 7 - Trusted outbound actions                                          | ✅ Complete | `trusted-outbound-actions`                    |
| Slice 8 - Configurable action UI                                            | ✅ Complete | `configurable-action-ui`                      |
| Slice 9 - Managed tunnel takeover                                           | ✅ Complete | `managed-tunnel-takeover`                     |
| Post-Slice 9 - Desktop polish and runtime hardening                         | ✅ Complete | `desktop-polish`; later work untagged         |
| Slice 10 - Configurable notification triggers                               | ✅ Complete | `configurable-notification-triggers`          |
| Slice 11 - Authenticated WSS transport                                      | ✅ Complete | `authenticated-wss-transport`                 |
| Slice 12 - Native connection settings                                       | ✅ Complete | `native-connection-settings`                  |
| Slice 13 - First release readiness                                          | ✅ Complete | `first-release-readiness`                     |
| Slice 14 - Imp rename                                                       | ✅ Complete | `imp-rename`                                  |
| Slice 15 - Server installation / bootstrap                                  | ✅ Complete | `server-install-bootstrap`                    |
| Post-Slice 15 - Public release and release automation                       | ✅ Complete | `v0.1.0`; later work untagged                 |
| Slice 16 - Mudlet and local client integration                              | ✅ Complete | Untagged; slug below                          |
| Slice 17 - Input boundary correctness                                       | Complete    | `input-boundary-correctness`                  |
| Slice 18 - Freshness correctness                                            | Complete    | `freshness-correctness`                       |
| Slice 19 - Subscriber isolation                                             | Complete    | `subscriber-isolation`                        |
| Slice 20 - Diagnostic hardening                                             | Complete    | `diagnostic-hardening`                        |
| Slice 21 - Native runtime ownership                                         | Complete    | `native-runtime-ownership`                    |
| Slice 22 - Client-neutral UI and docs polish                                | Complete    | `client-neutral-ui-docs`                      |
| Slice 23 - ActionBroker timeout validation                                  | Complete    | `actionbroker-timeout-validation`             |
| Slice 24 - Direct WSS provisioning and onboarding                           | Complete    | No slice marker; accepted in `v0.3.2`         |
| Slice 25 - Connection-oriented server installation                          | Complete    | No slice marker; accepted in `v0.4.1`         |
| Slice 26 - Installation reliability and onboarding                          | Complete    | No slice marker; accepted in `v0.4.6`         |
| Slice 27 - HUD layout and usability polish                                  | Complete    | No slice marker; final acceptance in `v0.5.3` |
| [Slice 28 - External Alpha Readiness](#slice-28---external-alpha-readiness) | In progress | No slice marker                               |
| [Slice 29 - Connection onboarding](#slice-29---connection-onboarding)       | In progress | No slice marker                               |

Slice numbers and milestone tags are development-history markers. They have no
relationship to release versions. Release versions are derived independently
from Conventional Commits as documented in [`releases.md`](releases.md).

The Slices 17–23 remediation program is complete; see the separate
[remediation closure](audits/2026-10-05-remediation-closure.md) for landed
PR identities, verification, and retained limitations. Slice 24 is complete
with non-blocking follow-ups. Slice 25 is complete: its implementation shipped
in `v0.4.0` and was accepted on published artifacts, with a DNS preflight fix in
`v0.4.1`, plus retained follow-ups. Slice 26 is complete: published `v0.4.6`
was accepted with TinyFugue 5.2.4. Slice 27 is complete with three separate
installed Windows acceptance passes on published `v0.5.1`, `v0.5.2`, and
`v0.5.3`. Slices 28 and 29 have separate open evidence gates. By owner decision,
all independent recruitment is paused pending Slice 29.8.

## ✅ Slice 1 - Bootstrap baseline

Milestone tag: `bootstrap-baseline`. Complete.

Slice 1 established the first complete Imp architecture, then still named
TinyScry, around a deliberately narrow protocol and loopback-only relay.

Delivered:

- protocol version 1 with bounded types, fail-closed decoding, and a shared
  fixture corpus;
- the loopback relay with `/state`, `/ingest`, `/healthz`, retained state, and
  producer freshness tracking;
- the first Svelte HUD with mock and relay state sources;
- the TinyFugue-side adapter, normalizer, publisher, bridge, replay tooling, and
  deterministic fixtures;
- stale/down/reconnecting presentation so retained values were never presented
  as live; and
- the first fixture-driven producer -> relay -> HUD end-to-end path.

The native Tauri shell existed and compiled, but real GMCP capture and native
runtime behavior were intentionally still unverified. Those became the next
slice rather than being guessed from fixtures.

## ✅ Slice 2 - Real GMCP end to end

Milestone tag: `real-gmcp-e2e`. Complete.

Slice 2 replaced fixture assumptions with observed MUD behavior and proved the
desktop path on native Windows.

Delivered and verified:

- real TinyFugue GMCP capture from the target MUD;
- checked conversion into a redacted reproducible fixture;
- observed-only normalization for the GMCP packages actually seen in live play;
- safe rejection of malformed inventory material rather than speculative
  parsing;
- live identity, vitals, target acquisition, target damage, and target clearing;
- the manual SSH-forward path from the VPS relay to the Windows desktop; and
- native Tauri launch, always-on-top behavior, dragging, resizing,
  transparency, WebView updates, and transport lifecycle presentation.

This slice also fixed the bridge event-loop starvation defect that prevented a
producer from recovering after relay restart.

## ✅ Post-Slice 2 - Managed runtime implementation

Milestone tag: `managed-runtime`. Complete.

After Slice 2 proved the real GMCP path, Imp gained the production-shaped
runtime needed to stop relying on a manually maintained SSH forward.

This unnumbered implementation milestone added:

- managed SSH mode in the Tauri backend using the system OpenSSH executable
  directly by argv;
- explicit child ownership, supervision, bounded retry, and clean shutdown;
- External SSH remaining available as a supported mode;
- the private TinyFugue spool and feed runtime;
- per-user systemd units for the VPS relay and feed; and
- deployment and runtime documentation for the new process boundaries.

The implementation deliberately stopped short of claiming production runtime
acceptance. Live managed-child recovery, user-systemd behavior, reboot safety,
and post-reboot identity bootstrap were left for Slice 4.

## ✅ Slice 3 - CI baseline

Milestone tag: `ci-baseline`. Complete.

Slice 3 established the deterministic GitHub Actions baseline around the
repository's canonical `npm run check` gate.

CI verifies the protocol, frontend, relay, TinyFugue integration, fixtures, and
loopback end-to-end behavior without pretending to replace evidence that needs
a native platform, real VPS processes, interactive TinyFugue, or a real MUD
session.

Native Rust checks and operator-controlled live verification therefore remained
separate responsibilities. The next numbered slice returned to the managed
runtime and verified that production-shaped path end to end.

## ✅ Slice 4 - Managed runtime verification

Milestone tag: `managed-runtime-e2e`. Complete.

Slice 4 turned the managed runtime from an implemented design into a
production-shaped, live-verified path and fixed the defects that acceptance
exposed.

The work included:

- making native Tauri builds default to the real relay source rather than the
  browser mock source;
- live managed-SSH supervision and recovery on Windows;
- VPS user-systemd lifecycle and reboot verification;
- private runtime spool/checkpoint behavior without stale-state replay;
- TinyFugue startup integration and verified GMCP identity bootstrap;
- requiring the operator TinyFugue build to provide the `GMCP_LOGIN`
  capability used by the login flow;
- hardening target lifecycle across combat transitions and feed restarts; and
- changing the observational TinyFugue GMCP capture hook to priority 2 with
  fall-through so it runs ahead of ordinary priority-1 handlers without
  consuming their event.

The live work also exposed raw ANSI/control-byte GMCP material that Imp still
rejects rather than silently sanitizing.

## ✅ Slice 5 - HUD UI refinement

Milestone tag: `hud-ui-refinement`. Complete.

Slice 5 turned the initial functional HUD into the compact/expanded native
desktop surface used by later features. It refined layout, sizing, interaction,
and native-window behavior while keeping freshness and retained-state semantics
owned by the existing state model rather than presentation code.

The resulting HUD was exercised in browser/mock development and on the native
Windows Tauri runtime before alerts and outbound controls were layered onto it.

## ✅ Slice 6 - Alerts and window polish

Milestone tag: `alerts-window-polish`. Complete.

Slice 6 added the first desktop-local alert behavior and closed several native
window rough edges.

Delivered:

- low-health alert evaluation;
- independently configurable bundled sound and native-notification effects;
- validated persisted alert preferences and Settings presentation;
- native sizing refinements; and
- a non-maximizable HUD so an accidental maximize could no longer create a
  transparent full-screen input surface.

These alerts remained presentation-only behavior. They did not cross the
outbound command boundary.

## ✅ Slice 7 - Trusted outbound actions

Milestone tag: `trusted-outbound-actions`. Complete.

Slice 7 introduced outbound commands as a protocol-level capability rather than
letting UI code write arbitrary material toward TinyFugue.

It was a protocol-v2 cutover adding:

- exact `(session, foreground, connection)` context on selected state;
- per-world normalization and session-aware ephemeral checkpoints;
- endpoint-specific relay Origin policy;
- a one-consumer, one-in-flight action broker with no retry or replay;
- a strict private context marker and fixed TinyFugue macro boundary; and
- a separate desktop `ActionSink` abstraction with a network-free mock.

The connectionless acceptance procedure verified generation fences, helper
replacement, context pinning, reader loss, relay recovery, and no replay.
`forwarded` deliberately means only that the fixed TinyFugue bridge accepted
and flushed the command; it does not claim MUD execution.

## ✅ Slice 8 - Configurable action UI

Milestone tag: `configurable-action-ui`. Complete.

Slice 8 put the trusted action path behind user-defined desktop controls.

Delivered:

- validated, ordered persisted action definitions;
- create/edit/delete management in the desktop UI;
- compact and expanded action surfaces;
- bounded definition counts and preserved command text;
- exact-context `ActionSink` invocation; and
- result wording that does not overstate `forwarded`.

Live acceptance sent an approved `look` through the real desktop -> relay ->
TinyFugue -> MUD path exactly once. Removing the matching consumer rejected the
action without execution, restoring it replayed nothing, and a new action then
executed once.

## ✅ Slice 9 - Managed tunnel takeover

Milestone tag: `managed-tunnel-takeover`. Complete.

Slice 9 made managed SSH coexist correctly with an already-running relay
forward.

Managed mode now:

- recognizes and adopts an existing healthy Imp relay endpoint;
- monitors that endpoint without owning or signalling it;
- waits when the port belongs to something else;
- takes over by spawning its own supervised SSH child once an adopted endpoint
  disappears and the port becomes free; and
- preserves the established shutdown and ownership rules.

Windows-native acceptance started with a manual SSH forward, observed Imp adopt
it without conflict, terminated that forward, and verified that the same
running desktop took over the tunnel without an application restart.

## ✅ Post-Slice 9 - Desktop polish and runtime hardening

The `desktop-polish` milestone tag marks the initial polish pass. Later
lifecycle and tray hardening in this unnumbered interval was not separately
tagged.

A set of focused unnumbered improvements followed Slice 9 before notification
work began.

The initial polish pass added Dark, Light, and System themes; Lucide icon
controls; improved compact and expanded presentation; runtime action-strip
measurement; tighter Settings sizing; and keyboard, focus, and accessibility
cleanup.

Follow-up live work then hardened behavior outside that visual milestone:

- TinyFugue connection generations became `CONNECT`-owned rather than being
  reset again by `GMCP_LOGIN`;
- character/world switching stopped starting duplicate action consumers or
  temporarily selecting stale connection generations;
- the native HUD reinforced its always-on-top lifecycle and disabled
  inapplicable Windows minimize/system-menu behavior;
- a tray icon added temporary alert muting and clean quit; and
- the desktop began restoring its previous screen position while preserving
  frontend-owned dynamic sizing.

Freshness remained represented by the status model rather than by fading or
otherwise making retained HUD data ambiguous.

## ✅ Slice 10 - Configurable notification triggers

Slug: `configurable-notification-triggers`. Complete.

Slice 10 generalizes the original low-health rule into persisted configurable
vital and received-text alerts. It includes transient selected-context text
delivery, configurable sound/notification effects, quick enable/disable
controls, and compact/expanded Bell surfaces.

Text alerts support two intentionally bounded modes:

- Contains: literal substring matching, including literal `*`.
- Wildcard: whole-line matching where only `*` is special and means zero or
  more characters.

Case sensitivity is independent of match mode. Existing text definitions
without an explicit match mode migrate to Contains. Unknown modes are rejected.

Wildcard matching remains data-only and bounded. Slice 10 introduces no shell,
`eval`, command synthesis, regular-expression engine, captures, retained text,
or automatic text-triggered outbound actions.

More advanced pattern matching and capture semantics remain future work and
should receive their own design before any reaction/automation feature crosses
the outbound trust boundary.

Implemented behavior and final verification evidence live in
[`status.md`](status.md) and
[`architecture/objects/desktop-alerts.md`](architecture/objects/desktop-alerts.md).

## ✅ Slice 11 - Authenticated WSS transport

Slug: `authenticated-wss-transport`. Complete.

Slice 11 made SSH optional for desktop-to-VPS transport without exposing the
existing relay or its privileged TinyFugue-facing endpoints.

Implemented behavior follows
[`0010-authenticated-remote-gateway.md`](architecture/decisions/0010-authenticated-remote-gateway.md):

- the relay remains permanently loopback-only and unauthenticated;
- a separate loopback `imp-gateway` exposes only state and action;
- pairing-token authentication completes before the gateway contacts the relay;
- Direct desktop mode requires `wss:` while external/manual and managed SSH
  remain supported;
- the gateway stores only the SHA-256 digest of the 256-bit pairing token;
- the plaintext token is native desktop configuration rather than URL,
  WebView-storage, build-time, or log material;
- the gateway retains no state/text and performs no action retry or replay.

Deterministic acceptance passed. Windows-native live acceptance over a
publicly trusted TLS endpoint verified Direct WSS state, live state updates,
outbound action delivery, reconnect after gateway interruption, and switching
back to managed SSH without relay/feed changes. A separate live workstation
WSS probe verified wrong-token rejection without exposing state.

Detailed evidence lives in [`status.md`](status.md) and
[`architecture/processes/managed-runtime.md`](architecture/processes/managed-runtime.md).

At Slice 11 completion, VPS installation and general TinyFugue installation
workflow were still deferred; Slice 15 later added the packaged server installer.
Gateway/token provisioning followed in Slice 24 and supported automatic
reverse-proxy/certificate provisioning in Slice 25.

## ✅ Slice 12 - Native connection settings

Slug: `native-connection-settings`. Complete.

Slice 12 made External SSH, Managed SSH, and authenticated Direct WSS
configurable through Imp's native Settings UI rather than requiring
operators to edit `tunnel.json` by hand.

Implemented behavior includes:

- a renderer-safe settings-read API that never returns an existing plaintext
  Direct pairing token merely to populate the form;
- validated and canonical per-mode persistence that removes fields and
  credentials owned by other modes;
- explicit Direct-token replacement or preservation without silently inventing
  credentials;
- failure-safe native configuration replacement that preserves the previous
  usable configuration when validation or persistence fails;
- restart-only activation, leaving the established runtime transport lifecycle
  unchanged; and
- browser/mock development remaining independent of native settings commands.

Windows-native acceptance configured Managed -> Direct -> Managed entirely
through the UI. Each saved mode was activated by restarting Imp and
verified with live state plus an outbound action. Direct mode owned no local
SSH listener, and returning to Managed removed the persisted Direct URL and
pairing token.

Detailed implementation and verification evidence lives in
[`status.md`](status.md),
[`architecture/processes/managed-runtime.md`](architecture/processes/managed-runtime.md),
and
[`architecture/boundaries/trust-boundary.md`](architecture/boundaries/trust-boundary.md).

VPS installation was later delivered in Slice 15, gateway/token provisioning in
Slice 24, and supported automatic reverse-proxy/certificate provisioning in
Slice 25. Live transport hot-switching and multi-user credentials remain future work.

## ✅ Slice 13 - First release readiness

Slug: `first-release-readiness`. Complete.

Slice 13 established the release-engineering boundary needed for Imp's first
distributable Windows build, before the subsequent product rename.

Delivered:

- the repository's MIT license and changelog;
- a single checked release-version contract across version-bearing manifests;
- native application version reporting owned by Tauri;
- reproducible Windows x64 NSIS packaging;
- the initial tag-driven GitHub release workflow;
- installation documentation for released Windows artifacts; and
- clean-install Windows acceptance covering live state, an approved outbound
  action, uninstall, reinstall, and managed-SSH lifecycle behavior.

Release acceptance also exposed Windows-specific managed-SSH console and
orphaned-child defects, which were fixed and reverified.

The original TinyScry `v0.1.0` tag and prerelease created during this work were
later withdrawn during Slice 14. The final Imp `v0.1.0` release was published
only after the rename and the packaged server work in Slice 15.

The current release/versioning contract is no longer owned by this historical
slice; it lives in [`releases.md`](releases.md).

## ✅ Slice 14 - Imp rename

Slug: `imp-rename`. Complete.

Slice 14 renamed TinyScry to **Imp — Interactive MUD Peripheral** across the
desktop, packages, Python commands, configuration/state paths, systemd units,
protocol identity, documentation, repository, and release-facing artifact
names.

The rename preserved the existing architecture and trust boundaries. The
canonical WebSocket protocol uses JSON with `protocol: 2`; `IMP2` is the
TinyFugue spool event marker and `IMPCTX 2` is its private context marker.
The native application identifier is `dev.imud.imp`.

The historical TinyScry `v0.1.0` prerelease/tag was removed rather than
retained as Imp's first release. The descriptive `imp-rename` milestone tag
records Slice 14 independently of the final Imp `v0.1.0` release.

## ✅ Slice 15 - Server installation / bootstrap

Slug: `server-install-bootstrap`. Complete.

Slice 15 removes the VPS source-checkout/development-toolchain requirement from
the normal release installation path.

Delivered:

- versioned `imp-server-<version>-linux-x86_64.tar.gz` release bundles;
- an adjacent archive SHA-256 file plus an internal checksum manifest;
- wheels for `imp-relay`, `imp-tinyfugue`, and the locked `websockets`
  dependency, built with the uv-managed CPython pinned in
  `services/relay/.python-version`;
- a per-user installer using
  `~/.local/share/imp/releases/<version>/` and an atomic `current` link;
- stable relay, feed, gateway, and TinyFugue action-helper paths independent of
  a repository checkout;
- optional idempotent TinyFugue startup-file integration with backup;
- relay/feed activation by default, with Direct WSS opt-in at that milestone;
- installation-wide rollback if activation fails;
- bundle acceptance covering clean install, reinstall idempotency, package
  versions, permissions, tamper rejection, and failed-activation rollback;
- Linux bundle build/acceptance in CI; and
- tag-driven publication of the server archive and checksum alongside the
  Windows NSIS artifact.

The reusable bundle acceptance passed on the target VPS environment. The
production VPS was then cut from the development checkout runtime to the exact
accepted packaged `0.1.0` server bundle. Relay, feed, gateway, TinyFugue state
capture, Managed SSH desktop state delivery, and an approved outbound `look`
action all passed from the versioned installed runtime.

The live cutover also exercised an already-running TinyFugue session. Restarting
the feed intentionally cleared its selected-context marker; a fresh TinyFugue
world-selection event re-established the private context and packaged action
consumer before outbound actions resumed.

Slice 15 is complete. The descriptive `server-install-bootstrap` milestone
tag records this work independently of the semantic `v0.1.0` release.

Direct WSS gateway provisioning, TLS/certificate automation, pairing-token
generation/rotation UX, TinyFugue installation itself, and MUD/client
generalization remain outside this slice.

## ✅ Post-Slice 15 - Public release and release automation

No numbered slice was assigned to the release/publication work that followed
Slice 15. The `v0.1.0` tag marks the first public Imp release; the subsequent
public-repository and release-automation work was untagged development history.

Completed work includes:

- publication of Imp `v0.1.0` as the first public alpha release;
- Windows x64 NSIS and Linux x86_64 server release artifacts;
- public-repository contribution and release documentation;
- Conventional Commit validation for release semantics;
- automatic semantic-release execution after successful CI on `main`;
- CI-generated SSH-signed release metadata commits and annotated version tags;
  and
- reusable tag-based artifact verification and GitHub Release publication.

The current release contract and recovery procedure live in
[`releases.md`](releases.md).

## Completed work

### Slice 16 - Mudlet and local client integration

Slug: `mudlet-local-integration`. Complete; untagged.

Slice 16 makes MUD-client choice independent from where the Imp UI runs.

The architectural rule is that a MUD-client adapter talks only to an Imp node
on the same host. Remote access belongs to Imp's state/action transport rather
than to the adapter.

The target topologies are:

1. **Mudlet local:** Mudlet -> local Imp node -> local Imp desktop.
2. **Mudlet remote:** Mudlet -> Imp node on machine A -> authenticated Imp
   transport -> Imp desktop on machine B.
3. **TinyFugue local:** TinyFugue -> local Imp node -> local Imp desktop.
4. **TinyFugue remote:** the existing VPS TinyFugue -> Imp node -> SSH or
   authenticated WSS -> desktop path remains supported.

This slice must preserve the existing separation between normalized state,
trusted actions, and transport. Mudlet-specific concepts must stop at its
adapter boundary, just as TinyFugue-specific concepts do today.

Required outcomes:

- define a client-neutral local Imp-node boundary;
- provide a local-node runtime suitable for a normal desktop installation,
  without requiring a source checkout;
- support the existing TinyFugue producer/action integration against a local
  node;
- add a Mudlet integration that observes GMCP and received text locally and
  publishes normalized Imp state through that node;
- map Mudlet lifecycle into the existing exact-current context guarantees
  without exposing Mudlet-specific identifiers downstream;
- deliver trusted outbound actions through Mudlet with the existing
  no-queue, no-retry, and no-replay guarantees;
- preserve the existing remote SSH and authenticated-WSS paths so a node beside
  Mudlet can be consumed by Imp on another machine; and
- live-verify local Mudlet, remote Mudlet, local TinyFugue, and the existing
  remote TinyFugue topology.

The slice does **not** implement Imp-to-Imp chaining. A future desktop or mobile
Imp may consume one node and expose that state to another Imp peer, so this
slice must avoid a design that prevents that later topology.

MUD-specific GMCP interpretation is client-neutral. Mudlet, TinyFugue, and
future MUD-client adapters emit the same validated GMCP record shape; shared
GMCP adapters translate those records into Imp's canonical state model. A
client package must not embed a MUD-specific normalization implementation.

The implemented shared `Normalizer` retains the mapping proved with AVATAR.
A selectable GMCP-adapter interface, automatic MUD selection, and a generic
fallback are not implemented; ADR 0012 places any future selection in the shared
layer rather than in individual client integrations.

Implementation and live verification cover:

- a packaged desktop-owned same-host Imp node on `127.0.0.1:8787`, independent
  of which transport the desktop HUD itself consumes;
- one shared frozen `imp-node` executable/runtime capable of running either the
  relay or authenticated gateway;
- strict local-node ownership: a pre-existing listener on the adapter endpoint
  is never adopted, replaced, or killed;
- a distinct SSH consumer endpoint on `127.0.0.1:8789`, preventing Managed or
  External SSH from occupying the adapter's local-node port;
- local TinyFugue state and trusted-action delivery through the local node;
- local Mudlet state, profile-selection lifecycle, and trusted actions;
- desktop supervision of the local node and optional authenticated gateway,
  including ownership-safe startup, health checking, restart, and shutdown;
- remote Mudlet state and a real `look` action through SSH;
- remote Mudlet state and a real `look` action through authenticated public WSS
  while `/ingest` remained inaccessible at the TLS edge;
- the existing remote TinyFugue Managed-SSH topology on the separated consumer
  port, including trusted-action delivery; and
- normal Windows release distribution of `Imp.mpackage`: the release workflow
  builds the package before the Windows job, embeds it with the desktop Mudlet
  resources, and the installed application provisions the stable
  `%LOCALAPPDATA%\Imp\mudlet\Imp.mpackage` path.

Live acceptance also ran local Mudlet and remote TinyFugue transport
simultaneously: `imp-node.exe` owned local `8787` while the desktop-owned
`ssh.exe` owned `8789` and forwarded it to VPS `8787`. This directly verified
that the MUD-client adapter boundary no longer changes with the HUD connection
mode.

Slice 16 is complete. Imp-to-Imp chaining and raw/ANSI GMCP robustness remain
separate candidate work.

### Slice 17 - Input boundary correctness

Milestone tag: `input-boundary-correctness`. Complete.

Remediates F01, F06, and F07 from the
[full repository audit](audits/2026-10-03-full-repository-audit.md):

- bounded shared GMCP validation and conversion, with atomic record
  normalization across TinyFugue and Mudlet;
- overflow-safe relay numeric rejection through the existing invalid-frame
  policy; and
- finite, positive stale-feed and gateway-authentication durations at both
  configuration and runtime construction boundaries.

Regression and loopback runtime evidence is recorded in [`status.md`](status.md).
The completed audit remains a historical snapshot; its other findings are
outside this slice.

### Slice 18 - Freshness correctness

Milestone tag: `freshness-correctness`. Complete.

Remediates F02 through shared canonical-observation classification and the
existing matching-context publication path. Unchanged valid observations keep
the feed live without duplicate snapshots or sequence advancement. Unknown,
transient, rejected, and nonselected input do not manufacture freshness.
Selection/reconnect retention and action fencing remain independent.

Deterministic regressions and disposable TinyFugue/Mudlet loopback runtime
evidence are recorded in [`status.md`](status.md). Other audit findings remain
outside this slice.

### Slice 19 - Subscriber isolation

Milestone tag: `subscriber-isolation`. Complete.

Remediates F03 with one serialized writer and a bounded 16-frame FIFO per
subscriber. Broadcast enqueues without awaiting network sends; overflow or a
5-second send deadline retires only the slow peer. Startup/live frame order,
Slice 18 retention/freshness/sequence rules, and transient-text no-replay
semantics remain unchanged. Gateway upstreams are ordinary subscribers.

Actual WebSocket backpressure and lifecycle regression/runtime evidence are
recorded in [`status.md`](status.md). No generic messaging infrastructure,
protocol changes, or other audit remediation is included.

### Slice 20 - Diagnostic hardening

Milestone tag: `diagnostic-hardening`. Complete.

Remediates F04/F11: relay/gateway-owned WebSocket connections explicitly use a
credential-safe logger with an INFO floor and monotonic severity restrictions,
without changing unrelated dependency loggers. Application DEBUG and permitted
nonsecret lifecycle diagnostics remain available. Relay hello identity comes
from the running Python distribution's release-managed metadata, including
installed server wheels and the frozen desktop sidecar.

Logging regressions and source/installed/frozen runtime evidence are recorded
in [`status.md`](status.md). Authentication, protocol compatibility, release
policy, freshness, subscriber isolation, and other audit findings are unchanged.

### Slice 21 - Native runtime ownership

Milestone tag: `native-runtime-ownership`. Complete within the supported platform contract.

Addresses F05 for the Windows release target with atomic child Job Object
membership and kernel kill-on-final-handle-close for owned node, gateway, and
Managed SSH trees. Existing graceful shutdown, supervision, adoption, and
external-process nonownership remain intact. Subprocess regressions run in
Windows CI; real native hard-death/normal-close/relaunch acceptance passed.

Independent-review remediation restores Managed SSH null stdout and uses an
honest executable/argv/stdout spawn API. Owned target SSH explicitly disables
master sharing and authentication-triggered backgrounding. Unix support
requires foreground jump/proxy configuration too: a stock persistent jump
client was observed to escape the target-only policy. No SSH connection/config
rewrite or arbitrary Unix daemon containment was added. Acceptance guards clean
exact fixtures through failures, including deliberately uncontained launchers.

Linux/macOS source builds use lifetime-pipe guardians and private process groups,
not an equivalent non-escapable kernel container. Linux runtime smoke passed;
an intentional `setsid()` descendant escape was also demonstrated. Darwin API
typechecking passed, but native macOS execution and full desktop build remain
unverified. The unrestricted cross-platform no-survivor invariant is therefore
not claimed. Evidence and explicit limitations are in [`status.md`](status.md).

### Slice 22 - Client-neutral UI and docs polish

Milestone tag: `client-neutral-ui-docs`. Complete.

Remediates F08–F10: client-neutral shared action/offline feedback, labelled
native segmented radios with standard keyboard selection and visible focus,
and the current async runtime-client action-sink setup in the TinyFugue guide.
Integration-specific names and the historical audit are preserved. Browser
acceptance and focused rendered-semantics coverage are recorded in
[`status.md`](status.md); no runtime, protocol, or native ownership change.

Slice 22 alone did not claim closure of the full audit; the separate
[closure record](audits/2026-10-05-remediation-closure.md) reconciles the program.

### Slice 23 - ActionBroker timeout validation

Milestone tag: `actionbroker-timeout-validation`. Complete.

Resolves the separately deferred timeout-validation gap, not an F01–F11 finding.
The broker constructor requires a finite, strictly positive result timeout and
raises `ValueError` immediately otherwise. The fixed production default remains
5 seconds; no setting or upper bound was added. Direct construction and loopback
timeout/recovery regressions cover invalid/valid values, unchanged `unknown`
timeout results, late-result rejection, and subsequent successful dispatch.
Higher-level timing validation, action semantics, and the historical audit remain
unchanged. Program closure is recorded separately; no broader action hardening
is claimed.

### Slice 24 - Direct WSS provisioning and onboarding

Complete; no slice completion marker. Shipped installed-bundle-only
`imp-direct-wss setup|rotate|status` for the Linux target user's fixed config
and user-systemd service paths. At Slice 24 / `v0.3.2`, the normal installer
left Direct default-off and preserved gateway state on upgrade. Terminal-only
token handoff, safe existing-config handling, active/inactive rotation,
credential-free status, and handled rollback were implemented.

At that milestone, public hostname, DNS, TLS certificate lifecycle, and
reverse-proxy configuration were operator-owned; Slice 25 added automatic
provisioning for its supported topologies. Published `v0.3.2` Windows and server
artifacts completed live acceptance with **PASS WITH LIMITATIONS**; see
[Slice 24 evidence](status.md#slice-24---direct-wss-provisioning).
The release first-launch gate and verifier diagnostics remain non-blocking
candidate work below, not unfinished Slice 24 scope.

### Slice 25 - Connection-oriented server installation

Complete; no slice completion marker. Implemented in
[`v0.4.0`](https://github.com/i-mud/imp/releases/tag/v0.4.0) and accepted on
published artifacts, with a preflight fix in
[`v0.4.1`](https://github.com/i-mud/imp/releases/tag/v0.4.1):

- self-contained Linux server runtime, with no host Python prerequisite;
- SSH, Direct, and install-only connection selection, with upgrade preservation;
- automatic Direct WSS on supported directly-addressed Debian/Ubuntu hosts and
  explicit router/NAT deployments, using an Imp-restricted, owned Caddy edge;
- schema-3 literal raw-target isolation and exact owned v1-direct/v2-NAT migration;
  and
- TinyFugue selection recovery after feed/service restart, without replaying
  actions or text.

[NAT live acceptance passed](status.md#slice-25---connection-oriented-server-installation):
public-CA TLS, v2-to-v3 migration, public authentication/routing, GMCP, desktop
Direct, feed restart, and idempotent reinstall. Those runs used
**DEVELOPMENT-labelled artifacts**. The published `v0.4.0` artifacts then passed a
smoke on that host, and the published `v0.4.1` server bundle passed clean
directly-addressed automatic Direct acceptance on a VPS, including public-CA
verification and live runtime acceptance. That run also found a
directly-addressed DNS preflight defect in `v0.4.0`, fixed in `v0.4.1`.
Service-restart coverage does not extend to a host reboot, which discards the
ephemeral checkpoint.

#### Acceptance follow-ups

These priorities do not invalidate Slice 25 acceptance. Their dispositions are:

- **Startup-file onboarding:** implemented in Slice 26 PR1 #48.
- **Nested includes:** PR1 inspects one level of literal absolute/`~/` includes
  and offers manual setup when inspection is unsafe. Arbitrary nested-include
  duplicate detection remains open; the bounded implementation does not close it.
- **Upgrade messaging:** implemented by Slice 26 item 5. Retained Direct already
  truthfully reports preservation without public verification or a new token;
  the remaining corrections cover SSH `--no-start` and fresh install-only versus
  upgrade preservation.
- **Retained-edge recovery:** implemented in Slice 26 PR4 #51 for an exact-owned,
  inactive legacy edge with missing `gateway.env`; accepted live on canonical
  fixtures in published `v0.4.6`.
- **Real-runtime CI:** remains open. Run the real Caddy routing matrix and native
  TinyFugue restart regression in CI rather than relying only on deterministic
  substitutes.

### Slice 26 - Installation reliability and onboarding

Complete: the five bounded implementation items were implemented and accepted
live in published `v0.4.6` with TinyFugue 5.2.4. The dated history below records
the earlier blocked, partial and failed segments.

1. TinyFugue onboarding/startup integration (landed in PR1
   [#48](https://github.com/i-mud/imp/pull/48)): explicit
   existing-file selection, early hook loading, one-level literal absolute/`~/`
   include duplicate detection, manual setup when inspection is unsafe, and
   honest operator confirmation of actual startup ordering.
2. Warning before discarding saved Direct credentials (landed in PR2
   [#49](https://github.com/i-mud/imp/pull/49)):
   inline confirmation before saving another mode removes the saved Direct URL
   and token; cancel preserves pending edits without saving. Explicit token
   replacement while staying Direct is unchanged.
3. Correct NAT preflight error classification (landed in PR3
   [#50](https://github.com/i-mud/imp/pull/50)): a read-only
   Python classifier distinguishes directly-addressed DNS from successfully
   inspected NAT-eligible mismatches. Failed interface inspection and invalid
   DNS do not offer NAT; accepted offers rerun authoritative NAT validation.
4. Recovery of an exact-owned inactive legacy edge when `gateway.env` is missing
   (landed in PR4 [#51](https://github.com/i-mud/imp/pull/51)): explicit matching
   Direct setup validates and enables
   retained policy under one legacy-baseline journal, then uses the existing
   new-token handoff and commit. Unsafe state is refused; rollback stops the
   listener before restoring legacy policy.
5. Installation documentation and completion-message corrections (landed in
   [#52](https://github.com/i-mud/imp/pull/52)):
   preserve the already-truthful retained Direct output (configuration preserved,
   no public verification and no new token); avoid readiness claims for SSH
   `--no-start`; distinguish fresh install-only from upgrades preserving existing
   connection configuration.

PR2 does not change Direct provisioning, native credential persistence, or the
protocol. PR3 changes only read-only preflight classification and its installer
decision; public-edge ownership, provisioning, credentials, and rollback remain
unchanged. PR4 narrowly extends legacy enable/rollback and gives new Direct
installer journals per-invocation ownership; ordinary migrations and credential
provisioning are unchanged.
Implementation and fixture evidence alone do not establish live infrastructure
acceptance. Item 5 passed 12 actual-installer smoke scenarios, five installer
fixture tests and `npm run check`; its smoke used fixture
runtime/systemd/public-edge boundaries, not live infrastructure. The
earlier Slice 25 PASS evidence does not accept these later changes. One-level
include inspection does not solve arbitrary nested includes, and real-runtime CI
remains a separate open follow-up.

**2026-10-30 — published v0.4.6 Phase A: artifact verification PASS; live
acceptance/closure BLOCKED.** [Dated evidence and matrix](status.md#2026-10-30--published-v046-read-only-acceptance-blocked)
record the release identity, checksums (50/50 internal), and guarded frozen
runtime smoke with host Python denied. The operator authorized no VPS/desktop
changes; no isolated hosts were available. The active 0.4.1 VPS and existing TF
session were left untouched; an occupied unrelated VPS was excluded. Local
Windows 0.4.0 is not the separately observed, version-unverified remote Windows
environment. No live changes required restoration.

**2026-10-31 — segment 1 completed; live acceptance remains partial.**
[Dated evidence and partial matrix](status.md#2026-10-31--published-v046-segment-1-partial-live-acceptance)
record published 0.4.6 retained-Direct and omitted-mode installs on both the
directly-addressed VPS and a now-established router/NAT host. Existing
credentials/startup hooks were preserved; NAT-eligible classification and the
explicit `--behind-nat` retained-edge path passed, not interactive confirmation
or fresh provisioning. External trusted-TLS HTTP/raw-route checks passed; these
are not authenticated WSS, bundled public-verifier or authoritative TF identity
evidence. PR #48, #50 and #52 have bounded partial results; #49 and #51 were not
run. All five remain incomplete for overall live acceptance.

The Direct host was restored to **0.4.1**, NAT to **0.4.0**, with exact scoped
object/credential/startup comparisons; user services are enabled/active and
healthy. Existing Caddy and the Direct TF session were not restarted. Private
recovery backups remain on both hosts; NAT also retains an inactive 0.4.6
release. TLS storage was compared only at directory-metadata level, not
certificate/private-key contents. Windows read-only inspection confirmed the
actual desktop executable is **0.4.0**; profile changes/NSIS/UI acceptance remain
pending. Supporting acceptance tooling is uncommitted, not newly published.

Remaining live boundaries include actual TF startup ordering and fresh
identity; Windows native credential confirmation/persistence and published
NSIS; fresh Direct/NAT provisioning and interactive NAT decisions; disposable
inactive schema-1/schema-2 recovery with guarded commit/refusal/rollback; SSH
`--no-start` and fresh install-only completion; and authenticated external WSS/
public verification. **Slice 26 remains In progress**; arbitrary nested includes
and real-runtime CI remain separate open follow-ups.

**2026-10-31 continuation:** an actual schema-2 NAT fixture reached schema 3 with
the published 0.4.6 installer, with operator-confirmed token receipt and
completion, and the operator reports loopback and external public-verifier
passes (distinct checks). A privileged audit proves enable/commit invocations
under one transaction ID, not exit codes; token-handoff timing was unobserved.
The Windows seven-case saved-credential checklist passed only as stated, with
published 0.4.6 NSIS installed and Windows restored to 0.4.0 except 13 accepted
cache ACL differences. NAT root restore remains pending; the active credential
is a test credential. Overall acceptance, other modes, token replacement and
MUD state are unclaimed; see [status](status.md#2026-10-31--continuation-schema-2-nat-and-windows-evidence).

**2026-10-31 revised final state:** by explicit operator decision, published
0.4.6 is now retained on the local Windows desktop, the directly-addressed host
and the NAT host, with original credentials/configuration preserved or restored;
the earlier old-version restorations were intermediate and remain recorded.
Evidence is dated in [status](status.md#2026-10-31--revised-final-state-published-046-retained-on-all-three).
It is not closure: schema-1, fresh/interactive NAT, real TF startup identity,
remaining Windows cases and new-scope work remain.

**2026-10-31 schema-1 continuation:** the canonical pinned schema-1 Direct
fixture subsequently ran with published 0.4.6 (observed installer exit 0 and one
transaction through credential creation to schema-3 commit). The operator
reports the published external verifier passed; independent external HTTP and
bad-target WebSocket-upgrade checks passed. These are bounded fixture/security
results, not closure or real TF identity acceptance. All installations remain
0.4.6, but the Direct fixture identity is currently active: original credential
and TLS/configuration baseline remain parked pending operator root restoration.
See the [dated checkpoint](status.md#2026-10-31--schema-1-direct-continuation-recovery-and-external-checks).

**Native UI continuation:** remaining Direct replacement, URL-only blank-token,
External and Managed warning/cancel/removal/restart cases are operator-observed
PASS, including real WSS identity/vitals after restart. The original three
Windows native configuration files were restored with matching hashes/ACLs,
published 0.4.6 retained and app closed; ordinary caches were left untouched.
The compiled published guarded commit also refused the cleared transaction
without changing marker/Caddy. Interactive NAT is staged only; TF acceptance
and server restoration remain pending. **Slice 26 remains In progress.**
See [bounded evidence](status.md#2026-10-31--native-ui-checkpoint-and-cleared-transaction-guard).

**Interactive NAT continuation:** Direct-host original credential/configuration/
root restoration is verified with 0.4.6 retained and original TF unchanged.
The published 0.4.6 NAT installer then exercised default refusal (exit 1,
baseline unchanged) and explicit confirmation (exit 0, one observed transaction
through schema-2 credential creation to schema-3 commit), with actual existing
startup-file selection. The operator reports published loopback and genuinely
external public verifiers passed, using their distinct flag boundaries; no
actions were sent. Independent external NAT raw-target GET/WebSocket-upgrade
checks passed **16/16** with trusted TLS/no redirects; two public-port TCP
connects timed out (scoped evidence, not a scan). All installations remain
0.4.6, but the NAT test identity is active and original restoration awaits
real TF-session acceptance. The operator now reports the isolated NAT test
character's correct identity/vitals on Windows Direct WSS. Read-only health
initially had a stale snapshot; a later monitor saw live feed, without proving
action delivery. One authorized UI `look` froze TF input/output. The operator
independently relaunched TF, reconnected and tried once more, reporting the same
freeze. These are two operator-reported reproductions; the second was not
requested by the assistant. Changed TF fingerprint reflects that relaunch, not
product recovery; duplicate delivery/replay is unproven. Delivery and cause remain
uncertain, further actions are disallowed, and restart acceptance is stopped
for read-only diagnosis.
Final NAT credential/Windows native-file restoration, source checks and
publishing remain pending.
**Slice 26 remains In progress**; see the
[bounded checkpoint](status.md#interactive-nat-continuation--refusal-confirmation-and-public-verification).

**Final segment decision: FAILED, not closure.** Published 0.4.6 onboarding,
credential UI, Direct/NAT classification, canonical legacy recovery and bounded
completion/security checks have positive evidence, but the two TF action
freezes block acceptance. Real identity/vitals and fresh feed were observed;
relay/feed restart acceptance was stopped, not passed. Read-only pipe-wait
diagnosis does not establish the trigger; persistent-quote/reentrancy behavior
needs an offline reproduction and regression-backed fix in a **separate PR**,
not patches to installed artifacts.

Authorized bounded TERM cleanup and scoped restoration are complete: Windows
original native files match hashes/ACLs (ordinary caches untouched, accepted
13 ACL exception retained), NAT original credential matches both parked
baselines, and Direct original identity/root configuration remains restored.
All installations retain **0.4.6**; NAT has no test TF tree and Direct's original
TF is unchanged. Independent unprivileged checks do not cover root TLS archive
contents; those rely on operator success and reviewed restore assertions.
Earlier pending checkpoints are historical. Documentation validation and
publication are tracked separately in the evidence PR, not acceptance claims.
**Slice 26 remains In progress**;
see [final decision and matrix](status.md#final-segment-decision--failed-original-identities-restored-on-046).
Slice 25 acceptance and nested-include/real-runtime CI follow-ups are unchanged.

**Re-acceptance with TinyFugue 5.2.4: PASS; Slice 26 complete.** The action
freeze was a TinyFugue readiness defect, fixed in TinyFugue
[PR #124](https://github.com/ingwarsw/tinyfugue/pull/124) and released as
`5.2.4`; Imp's action path was unchanged. With the unchanged published 0.4.6
runtime and desktop, the NAT and Direct hosts each passed one UI Look, a
relay-only restart and a feed-only restart. The same TF process survived, the UI
recovered and no action replayed. The NAT pairing token was rotated through the
published helper because the original was unavailable; rejection of the
previous token was not tested. Imp
[PR #54](https://github.com/i-mud/imp/pull/54) documents the TinyFugue 5.2.4
requirement and strengthens the restart test. See the
[re-acceptance matrix](status.md#re-acceptance-with-tinyfugue-524--pass-slice-26-complete).
Constructed-fixture legacy recovery, root TLS archive evidence, nested includes
and real-runtime CI remain retained limitations or follow-ups.

### Slice 27 - HUD layout and usability polish

Five merged PRs addressed the HUD audit findings and operator refinements.
See the [implementation status](status.md#slice-27-implementation--complete)
for verification and retained limitations.

1. **Expanded HUD layout correctness (mandatory, 27-01).** Merged as
   [PR #56](https://github.com/i-mud/imp/pull/56) (`2de4eb6`). Chromium and
   isolated Windows WebView2 verified that the normal expanded HUD grows
   and shrinks to fit target and action content at 320 logical pixels.
   Compact, Settings, Alerts, and manager sizing were unchanged by PR 1.
2. **Contextual management and HUD navigation (mandatory, 27-02 and 27-03).**
   [PR #57](https://github.com/i-mud/imp/pull/57) moves management from Settings
   to the corresponding HUD surfaces, including empty states. Closing a manager
   restores its originating surface and focuses Manage. Both modes keep the
   same shortcut order, switch panels directly, and mark the active shortcut
   with a small ×. Keyboard opening focuses Manage in Actions and Alerts or
   the selected Display option in Settings. Escape dismisses the panel and
   restores focus to its shortcut. Close Imp opens inline confirmation;
   canceling preserves the current panel. Merged in `488a172` and released in
   [v0.5.0](https://github.com/i-mud/imp/releases/tag/v0.5.0).
3. **Targeted visual and accessibility polish (27-04 through 27-06).**
   [PR #58](https://github.com/i-mud/imp/pull/58) added wrapping and bounded
   scrolling for long action feedback (27-04), improved status and error text
   contrast (27-05), and verified keyboard traversal in all three managers
   (27-06). It fixed focus loss after Connection saves without adding a general
   focus trap. Merged and shipped in
   [v0.5.1](https://github.com/i-mud/imp/releases/tag/v0.5.1).
4. **Operator refinements to Actions and Alerts cards and scrollbars.**
   [PR #59](https://github.com/i-mud/imp/pull/59) merged in `1a6d259` and shipped
   in [v0.5.2](https://github.com/i-mud/imp/releases/tag/v0.5.2). The expanded
   Actions footer wraps to three rows before scrolling. Both display modes
   keep titles and Manage above the full-width lists, and HUD and manager
   scrollbars follow the theme.
5. **Header dividers and transient success feedback.**
   The operator approved the browser preview before
   [PR #60](https://github.com/i-mud/imp/pull/60) merged in `690c7b4`.
   A theme-matched divider separates Actions and Alerts headers from their
   content in both display modes. Only successful local handoff feedback
   expires after three seconds; reduced motion skips the fade, not the timeout.
   Pending feedback, failures, and diagnostics do not expire.

Three separate acceptance passes used published artifacts on the operator's
existing Windows installation:

- [v0.5.1](https://github.com/i-mud/imp/releases/tag/v0.5.1): **27/27** for
  PRs 1–3, covering the expanded layout, contextual navigation and management,
  and targeted visual and keyboard polish.
- [v0.5.2](https://github.com/i-mud/imp/releases/tag/v0.5.2): **17/17** for
  PR 4's cards and scrollbars, with no adverse observations.
- [v0.5.3](https://github.com/i-mud/imp/releases/tag/v0.5.3): **4/4** for
  PR 5's final smoke test, with no adverse observations. Imp launched and
  Settings showed the expected version; dividers looked correct, successful
  feedback faded and disappeared after three seconds, and the HUD returned to
  its original height.

The earlier passes remain valid for unchanged behavior. The four HUD
follow-ups below remain provisional and do not block closure.

## Slice 28 - External Alpha Readiness

Prepare for a targeted alpha with AVATAR players using local Mudlet on
Windows or TinyFugue on remote Linux with a Windows desktop. The goal is for
players unfamiliar with Imp to find it, choose the right setup, and see
their own fresh character state during ordinary play without developer help.

1. **28.0 — Alpha readiness audit (complete).** The owner accepted the
   read-only assessment of discovery, setup, first use, and support.
2. **28.1 — Documentation correctness and safe onboarding (complete).**
   [PR #62](https://github.com/i-mud/imp/pull/62) corrected External SSH's
   loopback bind, TinyFugue prerequisites, connection setup and troubleshooting.
3. **28.2 — Player-facing documentation, discoverability, and feedback
   (complete).** [PR #63](https://github.com/i-mud/imp/pull/63) routes players
   from the official download to setup, first use and help. The bug report and
   alpha feedback forms ask where players got to without requesting
   credentials or raw game data.
4. **28.3 — External alpha pilot and evidence collection.**
   - **A — Screened early alpha:** Invite two or three Windows x64 local Mudlet
     players from AVATAR, including someone new to Imp and, if available, someone
     who previously struggled with setup. Explain that the installer is unsigned,
     the software is alpha, all users and programs on the host must be trusted,
     and independent clean-install onboarding is unverified. Participation is
     voluntary; unsuccessful setup is useful evidence. Give the repository link
     and the goal: see your own freshly updated vitals during ordinary play.
     Record the independent attempt before helping. Alerts and actions are
     optional later exercises, not entry requirements.
   - **B — Additional routes:** Screen experienced Managed SSH/TinyFugue users
     for a trusted host, corrected running executable, capture hook loaded by
     the actual startup file before login, and noninteractive SSH access.
     Before offering External SSH, verify its native Windows listener binds only
     to `127.0.0.1:8789`. Direct WSS is outside initial recruitment.
   - **C — Broader recruitment:** Widen only after the published-artifact owner
     checks and independent onboarding evidence in the completion conditions
     below. Neither is a prerequisite for Stage A.

   Keep an anonymized record: route and versions, furthest independent
   checkpoint, time to live state, first confusion, help needed, final outcome
   (independent success, assisted success, incomplete, abandoned, or
   safety/correctness blocker), gameplay value, and voluntary reuse. Triage by
   installation, discoverability, comprehension, usability, correctness, or
   missing functionality. Pause an affected route for host exposure,
   credential disclosure, wrong-context action, replay, or misleading retained
   state. Repeated independent stops justify targeted fixes, not an automatic
   setup-wizard project. Direct WSS remains optional.

**Recruitment is paused.** By owner decision, all 28.3 recruitment, including
Stage A, waits until [29.8](#298---managed-ssh-guided-server-provisioning) is
published and accepted by the owner on published artifacts. The stage
conditions above and the completion conditions below are unchanged.

**Completion conditions:** Publish the corrected public paths and feedback
guidance; use published artifacts for an owner check of each offered route;
and document pilot outcomes, including at least one previously unfamiliar
player on each priority path who reaches matching, freshly updated
character state without assistance. An installer launch, a reachable node,
or a retained snapshot is not a live success. Pause any route with unsafe
setup or repeated independent blockers rather than counting assisted
success as an independent pass. Use pilot feedback to prioritize follow-up
work, not to pre-commit to a first-run redesign.

See [implementation status](status.md#slice-28--external-alpha-readiness)
for observed evidence and what remains unverified.

## Slice 29 - Connection onboarding

The onboarding audit (29.0), [player quick starts](https://github.com/i-mud/imp/pull/65),
[reference docs](https://github.com/i-mud/imp/pull/67), and [intent-based
connection dialog](https://github.com/i-mud/imp/pull/68) established the baseline.
[Direct credential-to-endpoint binding](https://github.com/i-mud/imp/pull/66)
landed separately and is unchanged by Guided SSH.

### 29.3 - Guided SSH

**29.3 PR1: server-login fields for Managed SSH (published in v0.7.0).**
[PR #72](https://github.com/i-mud/imp/pull/72) removed the need to create an
alias for a supported server address and established noninteractive login.
It kept alias settings, the existing Managed gameplay transport and the
save/restart flow. v0.7.0 still uses terminal preflight; it did not change
authentication or remote installation.

**29.3e: explicit Managed SSH diagnostic (published in v0.8.0, [PR #73](https://github.com/i-mud/imp/pull/73)).** The user can check the
entered server login or alias before saving. The check replaces the routine
terminal preflight on this route, not first-time host trust and credential
preparation. It starts one owned foreground system `ssh -W 127.0.0.1:8787`
process for one read-only `/state` WebSocket over stdio. Neither Imp nor
that target client opens a listener. Any nested proxy or jump process
must be operator-configured for verified, noninteractive foreground use
without additional forwards or listeners. There is no port adoption,
remote command, retry, `/action` or `/ingest` request. The five-second
overall deadline includes login and relay frames.
Cancellation, dialog close and edited login details request retirement;
stale results cannot update a newer draft. If retirement cannot be confirmed,
Imp refuses another check or save until restart. Only safe result categories
cross to the renderer, and the check does not save or activate a route.

The diagnostic validates versioned `hello` and `status` rather than just a
WebSocket upgrade or `/healthz`. A live result needs a valid snapshot with
non-null context and a live feed status. Stale, down, and no usable state
are not a live result; retained values and snapshot timestamps don't prove
freshness. A timeout doesn't prove the relay is down. The check cannot prove
the intended character, continuing updates, that the separate gameplay
forward can bind, or that state and actions use the checked backend after
Save and restart. Confirm the intended character's vitals update during play.

Acceptance uses the production relay with a synthetic producer on a
disposable SSH server and native Windows/Linux clients. Measure configured
SSH port and verified login; host-key rejection, unauthorized identity,
forwarding denial, missing backend, and invalid protocol; live, stale, down,
and retained-state results; and deadline, cancellation, changed inputs,
late replies, and owned process cleanup. Check an occupied `8789` and an
existing session. Verify no listener from Imp or the directly launched
client, no settings or gameplay changes, and no action. Record evidence in
[status](status.md#slice-29---connection-onboarding); these checks are not
published-artifact or player acceptance.

**Strict gameplay transport is deferred.** Keep
[the negative evidence from #69–71](status.md#slice-29---connection-onboarding)
as production blockers, not as transport passes. A future design must prove
listener conflict refusal and end-to-end endpoint attribution for state and
every action, including cancellation, backend replacement, port reuse, and no
action replay; it must meet the latency, stream isolation, and teardown gates
on Windows and Unix before replacing the current route.

**29.4: Direct connection codes (published in v0.9.0).** A server prints one
`imp1.` code after public verification so the player pastes one value instead
of a URL and token. The desktop decodes it with the strict grammar in the
[Direct WSS guide](../deploy/direct-wss.md#connection-codes), shows
the endpoint for review, and saves through the existing Direct path; manual
entry remains for older servers, endpoints a code can't represent, and
unverified or retained credentials. Endpoint binding from 29.4a is unchanged.
[Acceptance](status.md#slice-29---connection-onboarding) used a disposable TLS
edge, synthetic gameplay and candidate-installer configuration checks; it does
not establish public or NAT reachability. Published-artifact and
independent-player acceptance stay with 29.7.

**29.5b: live switching without owned gameplay processes (published in
v0.10.0).** **Save and connect** saves the exact validated settings and,
in the same native transaction, applies Local, External SSH and Direct WSS
routes, including first setup and Direct endpoint or token replacement,
without restarting Imp. The HUD retires its consumer before the change and
reloads onto the new running route; it refuses while an action is pending,
never falls back to a replaced route or credential, and a reload keeps native
check faults. Changes to or from Managed SSH require a restart in v0.10.0. See
[status](status.md#slice-29---connection-onboarding) for evidence and limits.

**29.5c: Managed SSH live activation (published in v0.11.0).** Part A verified
independent retirement; Part B applies live changes where confirmed
retirement and shared-port conditions allow. Slice 29.5 is complete.
See [status](status.md#slice-29---connection-onboarding) for the native,
OpenSSH and pre-release installer evidence and its limits.

**29.6: remote installer simplification (published in [v0.12.0](https://github.com/i-mud/imp/releases/tag/v0.12.0)).**
The [remote quick start](quickstart/tinyfugue-remote.md) verifies a selected
release before running its installer. The installer reports startup-hook and
service outcomes and gives connection-specific desktop steps. See
[implementation status](status.md#296---remote-installer-simplification)
for evidence and remaining prerequisites.

**29.7a: published-artifact owner acceptance complete.** The owner verified
[v0.12.0](https://github.com/i-mud/imp/releases/tag/v0.12.0) in ordinary play on
Local Mudlet, Managed SSH and External SSH, including Managed recovery and a
live switch to Local. See [status](status.md#297a---published-artifact-owner-acceptance)
for the evidence and limits.

**29.7b is paused and has not started.** By owner decision, independent
onboarding recruitment on every route, including Slice 28 Stage A, waits until
29.8 is published and accepted by the owner on published artifacts. When it
resumes, record independent onboarding outcomes on each priority route. The
[Slice 28 pilot conditions](#slice-28---external-alpha-readiness) are unchanged.

### 29.8 - Managed SSH guided server provisioning

Planned. A player with a supported remote TinyFugue setup and a trusted,
noninteractive Windows OpenSSH login installs Imp's matching server release on
their Linux account from the desktop, after explicit consent, without running
Linux terminal commands. The desktop first checks the server read-only, installs
only on a fresh supported host (Debian 12 or later, or Ubuntu 24.04 or later, on
x86_64), verifies the installation, then uses the existing connection check and
**Save and connect**. The player still confirms that the intended character's
vitals change during play.

Guided setup will not upgrade, downgrade, migrate or repair an existing
installation, change a Direct WSS setup, use sudo, enable lingering, or install
TinyFugue. Other hosts keep the manual installer. TinyFugue prerequisites stay
as documented in the [TinyFugue guide](../integrations/tinyfugue/README.md#prerequisites).

Planned safeguards: an installation lock shared by the installer and guided
setup; an installer mode that refuses anything but a fresh host; a server
archive digest bound into the matching desktop build and checked before
publication, alongside the published checksum; and per-attempt records with
conservative recovery when an attempt was interrupted.

Planned sequence:

1. This roadmap and status update.
2. Installer foundation: shared lock, fresh-only installation and installation
   report.
3. Release artifact binding between the Windows build and the server bundle.
4. Guided provisioning: native remote check and installation, then the desktop
   setup flow, reviewed as separate commits in one pull request.
5. Acceptance: native Windows to Linux candidate acceptance with the same-run
   candidate server bundle, then owner gameplay acceptance on published
   artifacts. 29.7b resumes after that acceptance.

## Candidate work

Unordered, deliberately without slice numbers, and provisional. Live evidence
that exposes a more urgent defect can reorder this work.

### HUD follow-ups

- Freshness presentation design.
- Desktop-edge placement when a fixed-origin HUD resize extends past the work area.
- Contrast for Manage text in some states, light inactive option hovers, and
  dark Connection placeholders, separate from the status and error text fix.
- Native verification at higher DPI and across mixed-scale displays.

### Extensibility

#### Plugin / consumer interface

Define a stable extension boundary so optional consumers can subscribe to Imp's
normalized data without becoming part of a client integration, node, or HUD
implementation.

A database logger is the first concrete motivating consumer, but the boundary
should be generic enough for history, analytics, and other integrations.

The first design should prefer an isolated consumer interface over arbitrary
code injection into the Tauri application. It should also determine whether the
existing normalized protocol/relay boundary can be reused or extended rather
than inventing a second competing event model.

Design questions include:

- what is exposed: snapshots, deltas, transient text, action results, or some
  explicitly versioned combination;
- whether consumers are subprocesses, localhost subscribers, library users, or
  another isolated form;
- ordering, reconnect, discovery, backpressure, and failure isolation;
- configuration and lifecycle ownership;
- versioning and compatibility; and
- capability and trust boundaries.

Consumers should be read-only by default. Any consumer capability that can
issue outbound actions must be designed explicitly around the existing
exact-context, operator-trust, no-retry, and no-replay guarantees rather than
inheriting write access accidentally.

#### Reactions and captured-pattern actions

Extend configurable text triggers beyond the bounded Contains/Wildcard alert
model from Slice 10 into explicit reactions that can connect matched inbound
text to trusted outbound actions.

A reaction should be able to:

- match received text using a deliberately designed pattern language;
- capture selected values from the match;
- reference those captures from an outbound action template;
- optionally produce the existing alert effects;
- optionally issue the resulting trusted action.

For example, a trigger could capture a name, object, direction, or other value
from received text and substitute that value into the configured action.

This crosses the inbound-text -> outbound-action trust boundary and therefore
needs its own design rather than extending wildcard matching casually.
Inbound text must never become an unrestricted command-execution mechanism.
Reaction execution must preserve exact-context authority, explicit operator
configuration, bounded interpolation, and the existing no-retry/no-replay
semantics.

The design should also consider reaction enable/disable controls, match and
capture previews, action-template previews, cooldown/debounce behavior, and a
safe way to test a reaction without sending its action.

### Reliability

#### Raw/ANSI GMCP robustness

Captured GMCP material containing raw ANSI or control bytes has produced
`invalid_raw_json` rejections.

The work is to identify the correct capture/parsing/normalization boundary for
that material before changing today's fail-closed behavior. Sanitization
semantics should not be guessed.

#### TinyFugue runtime crash

An upstream/runtime failure has printed:

```text
Internal error: socket.c, line 3717
resize freed string
```

This has been investigated separately and has an upstream fix/PR effort. It
remains outside Imp feature sequencing rather than being presented as an Imp
feature slice.

### Interoperability

#### MUD-agnostic normalization

Reduce AVATAR-specific assumptions incrementally while keeping Imp's normalized
protocol, relay, and HUD independent of MUD-specific concepts. This follows the
boundary established by
[ADR 0002](architecture/decisions/0002-imp-owned-protocol.md): GMCP-specific
concepts stop at normalization.

This is not a promise of universal MUD compatibility in one slice. New mappings
should continue to be driven by observed protocol behavior rather than guessed
schemas.

### Distribution and onboarding

#### Release installed-first-launch validation

Open, non-blocking follow-up from Slice 24. The Windows build workflow runs
the installed-first-launch check on clean PR/push runners and caught issues
during remediation. The release workflow still builds its NSIS installer
without running `scripts/test-installed-first-launch.ps1`. Add equivalent
installed-first-launch validation to the release workflow before publication,
so future published Windows installers are directly tested. The exact published
`v0.3.2` installer passed live acceptance; this is not a Slice 24 blocker.

#### Public verifier failure diagnostics

Open, low-priority, non-blocking follow-up from Slice 24. Improve the public
verifier's generic failure report to identify the failing check and distinguish
authentication rejection, TLS/transport failure, route-policy failure, and
unexpected response/protocol failure using safe context only. Never log tokens,
secrets, or credential-bearing payloads. One post-active-rotation failure had
no established cause; a diagnostic rerun passed unchanged checks, and the
released verifier later passed final-token acceptance and previous-token
rejection. This is not evidence of a Direct WSS correctness failure or a
Slice 24 blocker.

#### Live connection reconfiguration

[Slice 29.5](#slice-29---connection-onboarding) applies supported changes
without restarting Imp, including Managed SSH when the active owned route
can retire and the shared forwarding port is available. Native permission
to open a Managed socket does not establish strict destination attribution.

#### Desktop distribution hardening

The first public release intentionally leaves two normal-user distribution
limitations in place:

- the Windows installer is unsigned; and
- automatic application updates are not implemented.

Code signing and update delivery are independent distribution problems and
can be sequenced separately rather than being bundled into an unrelated
feature slice.

#### Additional desktop release targets

The Linux x86_64 artifact published today is the server bundle, not a Linux
desktop release.

Linux and macOS desktop artifacts remain potential future work and should only
be called supported releases after their native packaging and acceptance paths
are established.

#### Installation and onboarding friction

Use real first-user installation experience to simplify the setup path,
especially SSH configuration, port forwarding, and TinyFugue startup integration.
The self-contained `v0.4.0` Linux server bundle has eliminated the host Python
prerequisite; older distribution Python versions are no longer a normal
release-installation blocker. Slice 25 follow-ups are listed above.

Remaining observed friction includes:

- confusion between an SSH config alias and a hostname or IP address;
- password-based SSH versus key-based SSH;
- custom SSH ports;
- understanding when an explicit tunnel is required; and
- diagnosing a working MUD/GMCP integration when the HUD still cannot reach the
  remote Imp node.

Prefer removing unnecessary prerequisites or detecting/configuring them
automatically over adding more documentation, while preserving the existing
transport and credential boundaries.

[Slice 29.8](#298---managed-ssh-guided-server-provisioning) plans guided Managed
SSH server installation from the desktop.

### Platforms

#### Mobile feasibility

Still exploratory.

Direct WSS substantially changes the feasibility boundary because a mobile
client would no longer have to reproduce the desktop's OpenSSH local-forward
topology.

Any mobile work should first evaluate Tauri/native-runtime constraints, HUD
interaction design, secure credential storage, notifications, and whether the
authenticated gateway remains the appropriate transport boundary.

#### Imp-to-Imp and multi-device topology

Slice 16 deliberately did not implement Imp-to-Imp chaining, although its
architecture was required not to prevent that future topology.

Explore a supported model where one Imp instance can consume state from another
Imp node or desktop-facing endpoint, enabling scenarios such as:

- a phone consuming an Imp instance already running on a PC;
- one desktop consuming an Imp node on another machine;
- multiple Imp UIs consuming the same underlying MUD session; and
- separating the always-running MUD-side Imp runtime from whichever UI device
  is currently in use.

This should reuse the existing client-neutral state/action and authenticated
transport boundaries rather than introducing a second replication protocol.
Multi-consumer action authority, credential ownership, discovery/pairing, and
loop prevention need explicit design before implementation.
