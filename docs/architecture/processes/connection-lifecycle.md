# Connection lifecycle

## Why this is a process card

Two independent liveness signals decide what the HUD shows, and conflating them
is the most likely bug in this area:

- **Socket liveness** - can the HUD reach its selected desktop transport and
  receive the relay stream? Owned by `apps/desktop/src/lib/source/relay.ts`.
- **Feed liveness** - is the MUD still feeding the relay? Owned by
  `services/relay/src/imp_relay/state.py` and reported as `status.feed`.

A healthy socket with a dead feed is a real and common state: the node is
reachable but its selected MUD-client producer is gone. The HUD retains last
known values but must mark them as not fresh.

## Entry points

- `RelayStateSource.start()` / `.stop()`
- `RelayState.producer_connected()` / `.producer_disconnected()`
- the relay's periodic stale-window check
- `check_managed_connection` / `cancel_managed_connection` - one-shot
  Managed SSH form diagnostic, separate from the HUD lifecycle below
- `save_connection_settings` with `connect` - the HUD's Save and connect,
  which can replace the page's consumer route (see
  [live route replacement](#live-route-replacement))

## Flow

An unconfigured or unavailable native consumer starts no connection
lifecycle. The HUD can open connection settings without polling a relay or
dispatching actions. Saving can replace the consumed route only through
[live route replacement](#live-route-replacement), including Managed SSH.
See [native configuration](managed-runtime.md#desktop-tunnel-boundary).

```
idle
 |  start()
connecting
 |-- local/SSH WebSocket open ----------------------> connected
 |
 `-- Direct WSS open -> send auth -> relay `hello` -> connected

close / error
     |
     v
reconnecting --- bounded backoff, retry ---> connecting
     |
     | stop()
     v
disconnected
```

For the local/SSH transport, WebSocket `open` confirms the connection
immediately. For authenticated Direct WSS, `open` is not enough: the client
first sends the pairing-token authentication frame and reports `connected`
only after the gateway has accepted it and the relay's `hello` arrives. A wrong
token therefore cannot briefly appear connected or reset reconnect backoff.

After the relay path is established it sends `hello`, then the retained
context-bearing `snapshot` if it has one, then `status`. The HUD resets its
`seq` high-water mark on `hello` and on every connection transition, because
the relay's counter restarts with its process. A non-connected phase also
clears the actionable context, so stale displayed values cannot authorize an
action.

The relay enqueues the startup frames without yielding, then registers the
subscriber for live traffic. One writer sends both startup and live frames in
FIFO order. Each peer has at most 16 waiting frames and one in-flight frame;
overflow or a 5-second blocked send removes that peer and aborts its transport.
No producer or watchdog announcement awaits those writes. Disconnect and relay
shutdown cancel and await the connection-owned writer. A gateway state upstream
is subject to the same policy; reconnect restores only the relay's retained
snapshot/current status, never missed transient text.

Feed status, evaluated by the relay:

| Condition                                                     | `feed`  |
| ------------------------------------------------------------- | ------- |
| no producer connected                                         | `down`  |
| producer connected, selection has no matching-context publish | `stale` |
| matching-context publish arrived within the stale window      | `live`  |

The relay re-evaluates on a timer, so `live -> stale` is emitted without a
publish arriving. Without that timer a dead feed would look live forever.

Matching publishes represent accepted observations, not only state changes.
The shared normalizer decides whether GMCP contributes valid canonical-state
evidence; each client adapter applies its existing selected-context fence before
publishing. Repeated identical mapped identity/vital/target observations refresh
the relay's stale window. Unknown/unmapped input, text, and rejected records do
not. Buffered vitals without identity and combat-position history alone do not
establish canonical observation.

An identical matching publish does not replace the retained snapshot, advance
`seq` or `at`, or broadcast a duplicate snapshot. The relay still announces
`stale -> live` when appropriate. Thus unchanged observations keep alert
baselines fresh without manufacturing state transitions or duplicate alerts.

Producer-side liveness has the same event-loop constraint. `RelayPublisher`
owns one long-lived reconnect task, so an idle `/ingest` disconnect is detected
without waiting for another GMCP or normalized-state event. It disposes the
closed transport, connects one replacement with bounded backoff, and reasserts
only the latest retained `select(context, state)`. Observations attempt one send
on the transport available when publication starts. They do not wait for an
unavailable transport or retry on its replacement; canonical values received
during the outage still update the retained selection. No observation or action
evidence is queued for replay.

That recovered selection is `stale`; freshness returns only after a new
authoritative observation received after the producer connection is ready.
This also applies when an old observation send was in flight at disconnect.
If the latest retained selection has `context: null`, the publisher reasserts it
as non-actionable. One reconnect owner prevents overlapping producer sessions.

An identical observation does not change the publisher's retained-selection
revision, so it cannot disable transient text on an already selected transport
while its send is pending. Text still drops while disconnected or selection is
not ready; it never waits, retries, or replays.

TinyFugue feed-process recovery has an additional authority boundary. The feed
preserves its ephemeral normalized checkpoint but clears old raw spools under
its lock before atomically announcing a new private `feed-ready` incarnation.
One TF-owned, reload-safe `imp-feed-watch` quote job checks readiness once per
second with bounded reads and exits when its stdout reader closes. The marker
does not authorize a checkpoint context: the running TF hook reasserts its
actual foreground selection, including null after a switch/disconnect during
the outage. Matching cached state returns through `select` as `stale`; only
fresh authoritative GMCP makes it live. No action or transient text is replayed.
This does not change the existing policy allowing an otherwise valid selected
context's action while feed state is stale.

For an already-running TF using the old hook, install the new bundle and run
`/load ~/.config/imp/capture.tf` once before testing recovery; reconnecting the
MUD is unnecessary to restore a matching checkpoint. Without one (including
after a reboot), the feed waits for character identity from GMCP.

## Live route replacement

Ordinary reconnection keeps the page and its route: the same
`RelayStateSource` retries the same endpoint, and the retained snapshot stays
visible but not fresh. A route change never happens inside a page. Each page
boot registers a native page generation with `connection_config`; only that
page may change settings, and an activation retires it.

**Save and connect** (`apps/desktop/src/components/Hud.svelte`) breaks the old
route before making the new one:

1. Synchronously refuse while an action is pending (nothing is written), then
   gate further actions.
2. When the route may differ, retire the consumer: `HudStore.detach()` stops the state source,
   which clears its reconnect timer, closes its socket and ignores every late
   open, frame or close from it. Action sockets need no step: the refusal
   guarantees every earlier invocation settled, and a settled invocation never
   sends from a late open.
3. One native transaction checks the page generation before save admission,
   validates and preflights the exact update, persists it, and attempts live
   activation. At cutover, the previous page generation is revoked before
   any Managed ownership is retired.
4. `activated`, `stale`, `saved_not_activated`, a reply reporting a gameplay
   retirement fault, or an ambiguous live reply: reload the page, never resume.
   The new page builds a `HudStore` with an empty model, so the old character,
   context, `seq` high-water mark, feed state, text, feedback and alert
   baselines are gone. Actions wait for context received on the new route.
   A failed reload leaves the page retired and asks the player to restart Imp.
5. `unchanged`, `restart_required` or a definitive pre-cutover `refused`:
   restart the same source on the same route only if it was paused and the
   route is still usable. Its first `connecting` event clears actionable
   context until the normal connection lifecycle re-establishes it.

A Direct save that keeps the endpoint and token can only be compared natively,
so it briefly reconnects the same route. Theme, layout, actions, alerts and
their mute state, and window position persist outside the page. Closing a
socket doesn't withdraw bytes already sent: an action that settled as uncertain
stays uncertain, and nothing is retried on the new route.

| Running → saved | Local                 | External SSH                              | Managed SSH                                                              | Direct WSS                            |
| --------------- | --------------------- | ----------------------------------------- | ------------------------------------------------------------------------ | ------------------------------------- |
| Unconfigured    | Live                  | Live                                      | Live if port free                                                        | Live                                  |
| Local           | Same                  | Live                                      | Live if port free                                                        | Live                                  |
| External SSH    | Live                  | Same                                      | Live if port free                                                        | Live                                  |
| Managed SSH     | Live after retirement | Live after retirement; creates no forward | Same if equivalent; otherwise retire, recheck port and start replacement | Live after retirement                 |
| Direct WSS      | Live                  | Live                                      | Live if port free                                                        | Same unless endpoint or token changes |

A pre-existing unowned listener blocks a changed target to Managed. Always
leave that listener running. Application startup can still adopt a compatible
listener; a live replacement never adopts an observed conflict. For a
live-selected Managed route native readiness must report its child and
reachable loopback listener before new state or action socket opens. These
checks and a free-port probe are best effort; Windows can share a listener
address. They are not a reservation or destination attribution.

A changed Direct token is a different route even when the endpoint and the
redacted summaries match. An unreachable replacement stays selected and
reconnects; nothing falls back. A superseded page is `stale` even when save
admission is blocked. For a current page, a native retirement fault, an active
or retiring Managed check, or shutdown already begun refuses admission. These
outcomes write nothing, as do a pending action or unavailable settings.

The store and diagnostic/save admission lock order is store first. A save
reserves both while holding the locks briefly; other saves are refused and
page boots wait for the reservation to settle. Validation, filesystem I/O,
retirement, port probes and worker preparation run without either lock.
Exit before cutover leaves the old route and saved candidate intact. At
cutover the store advances the generation, removes the old running
configuration, and retains ownership evidence until retirement is confirmed.
A new worker blocks behind a launch gate. The final decision holds store
then admission just long enough to publish the route and release that gate.
Shutdown fences this decision, signals the selected supervisor, and waits
for the reservation only until the common six-second deadline. The Managed
join gets only the time remaining, with its unchanged four-second cap.
An already admitted create may race the stop, within Part A containment.

| Failure                                                                           | Saved                              | Previous consumer                                       |
| --------------------------------------------------------------------------------- | ---------------------------------- | ------------------------------------------------------- |
| Stale                                                                             | Unchanged                          | Never resumed by stale page                             |
| Validation, admission, persistence or preflight refusal                           | Unchanged                          | May resume if still usable                              |
| Exit wins before cutover                                                          | Candidate if persistence succeeded | Old route intact until exit                             |
| Unconfirmed gameplay retirement                                                   | Candidate if persistence succeeded | Revoked; no replacement; native fault requires restart  |
| Occupied port after cutover, failed worker preparation or exit wins before launch | Candidate                          | Revoked; never resumed                                  |
| Replacement offline or login fails                                                | Candidate is the running selection | Revoked; only replacement retries                       |
| Lost live IPC reply or failed reload                                              | Native outcome stands              | Old page remains inert; quit and reopen if reload fails |

If native observes a gameplay retirement fault at the post-save activation
decision, it returns `saved_not_activated` and fences the old page. The renderer
never resumes on a summary or refusal that reports the fault. A fault that
latches later cannot change an earlier reply: native then denies new Managed
socket opens and refuses checks and saves. The fault survives reload; a new
page gets no socket authority. A separate Managed diagnostic retirement fault
blocks checks and saves but does not itself retire the gameplay route.
Neither cancellation nor a compatible listener is evidence of retirement.

## One-shot Managed SSH diagnostic

The diagnostic does not start a `RelayStateSource`, change HUD state, or
authorize any action. It uses the entered Managed login to read `/state`
over a temporary SSH stream. A WebSocket upgrade alone is not success: the
native check validates versioned `hello` and `status` and requires a valid
snapshot with non-null context to report live. `down`, `stale`, and no usable
state are separate from transport/protocol failures. Retained values and
snapshot timestamps are not freshness evidence; unchanged accepted
observations can keep a feed live.

The result describes the checked relay at that moment, not the intended
character, future freshness, or the active gameplay path. See the
[runtime boundary](managed-runtime.md#desktop-tunnel-boundary) for ownership,
deadline and cancellation.

## HUD presentation states

`freshnessOf()` in `apps/desktop/src/lib/hud/model.ts` classifies the pipeline;
the component renders that classification through the status indicator. HUD
content remains at full opacity for every freshness state.

| Situation                                | `freshnessOf`  | Presentation                          |
| ---------------------------------------- | -------------- | ------------------------------------- |
| connected, `feed` live, snapshot         | `fresh`        | full-opacity live values              |
| connected, `feed` down, earlier snapshot | `feed-down`    | full-opacity last known values        |
| connected, `feed` stale                  | `feed-stalled` | full-opacity last known values        |
| reconnecting / connecting                | `reconnecting` | full-opacity last known values        |
| idle / disconnected                      | `offline`      | full-opacity last known values        |
| connected, no snapshot ever              | any            | placeholders, "waiting for game data" |

Feed freshness is indicated by the status indicator; stale/down states do not
reduce HUD opacity.

Last known values stay visible rather than blanking, because a HUD that empties
itself on a one-second network blip is worse than one that retains useful
context while the status indicator marks it as not fresh.

The `feed-down` row is the one that matters most and the one that was wrong
first: a relay outliving its producer keeps a perfectly healthy socket, so a
HUD that derives freshness from the socket alone renders minutes-old vitals as
current. `apps/desktop/test/model.test.ts` pins this as a regression.

## Failure boundaries

| Failure                    | Behaviour                                                                       |
| -------------------------- | ------------------------------------------------------------------------------- |
| relay down at startup      | `connecting` -> `reconnecting`, bounded backoff                                 |
| managed SSH tunnel drops   | same reconnect state, enriched with SSH detail when supervisor knows            |
| Direct WSS token rejected  | never reaches connected; socket closes and bounded reconnect applies            |
| gateway/proxy drops        | Direct WSS enters reconnecting and recovers without retained gateway state      |
| relay restarts             | HUD reconnects; publisher reconnects while idle and restores selection as stale |
| one subscriber disconnects | others unaffected                                                               |
| one subscriber blocks      | bounded delivery retires that socket; healthy peers and feed watchdog continue  |
| producer dies              | snapshot retained, `feed` -> `down`, HUD marks retained values as not fresh     |

Backoff is exponential with jitter and a cap, so a long outage does not become
a reconnect storm when the relay returns.

- `apps/desktop/test/relay-source.test.ts` - phases, backoff, `stop()`,
  diagnostic detail, authenticated connection confirmation on `hello`, and a
  retired socket's late open, frames, close and reconnect timer
- `apps/desktop/test/connection-switch.dom.test.ts` - Save and connect
  ordering, pending-action refusal, refusal resume, unknown or stale outcomes,
  failed reload, retired reconnect timers and restored native faults
- `apps/desktop/test/direct-code.e2e.ts` with `scripts/test-direct-code-e2e.py` -
  authenticated A-to-B, token-replacement and offline replacement pages
  diagnostic detail, and authenticated connection confirmation on `hello`
- `apps/desktop/src-tauri/src/node.rs` - local-node ownership and health
  supervision
- `apps/desktop/src-tauri/src/tunnel.rs` - SSH-consumer port classification,
  argv, reconnect failure and owned-child shutdown
- `apps/desktop/src-tauri/src/managed_check/` - bounded, read-only Managed
  diagnostic independent of gameplay state and action streams
- `apps/desktop/test/model.test.ts` - seq reset, reconnect display rule
- `services/relay/tests/test_state.py` - feed transitions
- `services/relay/tests/test_server.py`, `test_subscriber_backpressure.py`, and
  `test_subscriber_lifecycle.py` - hello/snapshot/status ordering, bounded
  subscriber isolation, watchdog/text delivery, and writer/producer cleanup
- `integrations/tinyfugue/tests/test_publisher.py` - idle disconnect detection,
  latest-selection reassertion, null-context recovery, and reconnect ownership
- `integrations/tinyfugue/tests/test_bridge.py` - relay-initiated producer
  close, clean handshake, and subsequent delivery
- `integrations/mudlet/tests/test_runtime.py` - focused-profile producer and
  action-consumer lifecycle
- `tests/e2e/relay_roundtrip.py` - reconnect receives the retained snapshot

## Change-impact notes

The local-node supervisor, SSH supervisor, and authenticated gateway are
intentionally outside this HUD state machine. Local/Managed diagnostics may
refine reconnect detail, while Direct WSS uses the same socket phases without
a loopback transport diagnostic. Neither adds
a `SourceEvent` kind or public HUD state. See
`docs/architecture/objects/state-source.md`,
`docs/architecture/objects/gateway.md`, and
`docs/architecture/processes/managed-runtime.md`.

## Verification

Status: verified
Verified against: the tests listed above, the original managed-SSH lifecycle
runtime checks, and Slice 11 live Direct-WSS recovery after a gateway
interruption as recorded in `docs/status.md`.
Slice 18 additionally verified injected-clock freshness regressions and real
loopback TinyFugue spool/feed and Mudlet runtime paths with unchanged observations,
ignored/rejected traffic, stale restoration, silence, and retained sequence/state.
Slice 19 additionally verified non-reading subscriber retirement under real
loopback TCP backpressure without delaying healthy-peer snapshots, watchdog
status, or text, and shutdown with no subscriber tasks remaining.
Actual offline TinyFugue against a fake MUD additionally passed feed/relay
restart with the same TF process and MUD socket, stale cached-state recovery
then fresh-GMCP liveness, foreground/null changes during feed downtime,
reload deduplication, and no action/text replay. Subsequent disposable-host NAT
acceptance with development-labelled artifacts passed a real service restart:
the still-running TinyFugue selection recovered and the operator reported no MUD
reconnect. The connection generation was not captured immediately before that
restart, so that part is operator-reported rather than independently measured.
Published `v0.4.1` artifacts later passed the same recovery on a clean
directly-addressed VPS, with the same TF process and context kept across a
relay/feed/gateway restart and one action consumer. Slice 25 is complete. See
`docs/status.md`.
This historical verification does not cover the one-shot diagnostic or live
route replacement. Their evidence is tracked separately in
[Slice 29 status](../../status.md#slice-29---connection-onboarding).
