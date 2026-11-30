# Implementation status

Canonical status for Imp. Platform-independent checks run in WSL2; the
native shell is also runtime-verified on Windows 11 x64.

## Slice 29 - Connection onboarding

The published [v0.8.0](https://github.com/i-mud/imp/releases/tag/v0.8.0)
release (2026-11-28, from [PR #73](https://github.com/i-mud/imp/pull/73), merge
`faf1174`) contains the Managed SSH diagnostic described under 29.3e. Its
assets are the Windows installer `Imp_0.8.0_x64-setup.exe` and the Linux server
bundle with its `.sha256`. The 29.3e text below keeps its original wording as
the record of how that evidence was reached.

The published [v0.7.0](https://github.com/i-mud/imp/releases/tag/v0.7.0)
installer includes the intent-based dialog and separate Managed SSH server,
username and optional SSH port fields with strict target host verification
([PR #72](https://github.com/i-mud/imp/pull/72)). A saved alias still uses its
original mode. v0.7.0 has no in-app connection check and still uses the
[terminal preflight](../deploy/ssh.md#terminal-preflight).

At PR #72 head `1447347ec6`, the native Windows installed-fixture
[run 46058018012](https://github.com/i-mud/imp/actions/runs/46058018012) failed
with `Expected a loopback WebView2 debugger after the executable-scoped policy launch`.
[Run 46058025528](https://github.com/i-mud/imp/actions/runs/46058025528) and
[run 46060962523](https://github.com/i-mud/imp/actions/runs/46060962523) passed
at the same head. The passing runs do not explain or erase the failure.

**29.3e, published in v0.8.0:** An explicit **Check connection** uses the entered
Managed SSH alias or structured login and reports the remote relay's feed
state or a safe diagnostic. It uses one temporary, owned SSH stdio stream
to read `/state`, with a five-second deadline, no remote shell command, and
no changes to saved settings or active gameplay. It replaces routine
terminal preflight in this source workflow, not host trust, noninteractive
credentials, server setup, Save and restart, or watching the intended
character's vitals update during play.

The no-listener guarantee covers Imp and the directly launched SSH client
for the check. Every nested proxy or jump process must be configured by
the operator for verified, noninteractive foreground operation with no
additional forwards or listeners. The target client's overrides do not
propagate to nested processes. Imp does not enforce those settings.

This does not change Managed gameplay ownership. Both login forms supervise
their own foreground OpenSSH forward but can adopt a compatible process
already listening on `127.0.0.1:8789`. The renderer still uses that fixed port
for state and actions. A health response doesn't attribute the listener,
and a diagnostic result doesn't test its bind or prove where gameplay
will connect. See [tunnel ownership](../deploy/ssh.md#tunnel-ownership-and-ports).

Prior experiments are negative production evidence:

- [#69](https://github.com/i-mud/imp/pull/69): one `ssh -W` per gameplay stream
  lost reverse TCP half-close and added repeated action latency on Linux
  and Windows even in a loopback fixture.
- [#70](https://github.com/i-mud/imp/pull/70): the persistent-session fixture
  sent an action to a replacement backend while the original still provided
  state; a stalled stream blocked a sibling and the paired latency gate failed.
- [#71](https://github.com/i-mud/imp/pull/71): exact-stream attribution did not
  enforce conflict refusal on native Windows. Two OpenSSH listeners shared the
  same address and port. Gate 1 failed; Gate 2 was not started.

The native 29.3e fixture passed 20 cases each on WSL2 (OpenSSH 10.2p1)
and Windows (system OpenSSH 9.5p2). Direct and foreground jump logins
reached the production relay with a synthetic producer and action consumer.
Only `/state` was requested by the diagnostic; no command was dispatched.
The separate SSH connection and deliberately occupied `8789` survived.

| One loopback fixture run                | WSL2            | Windows         |
| --------------------------------------- | --------------- | --------------- |
| Direct login, configured port           | 205 ms          | 375 ms          |
| Compliant foreground jump               | 285 ms          | 438 ms          |
| Timeout at login / upgrade / status     | 5.013–5.030 s   | 5.047–5.062 s   |
| Explicit cancellation: owned retirement | 10.1 ms         | 15.7 ms         |
| Maximum observed orderly retirement     | 10.3 ms or less | 16.1 ms or less |
| Abrupt death to SSH and peer closure    | 21.5 ms         | 16.0 ms         |

These are measurements, not WAN latency guarantees. The diagnostic deadline
is five seconds; retirement has a separate one-second budget. Unknown SSH
diagnostics are not guessed from exit status 255. The [browser result
screenshots](audits/managed-check-browser) use controlled IPC, not SSH. The
installed NSIS/WebView2 gate tests actual native IPC separately. At reviewed
PR #73 head `1054d051ed`, the [Windows job](https://github.com/i-mud/imp/actions/runs/46074232761/job/140758159956)
passed native tests and OpenSSH prerequisite setup. Its independent control
SSH client exited 255 before any candidate diagnostic, NSIS build or
installed phase ran. That exit did not identify a cause; the job never
reached WebView2. No surviving diagnostic process was observed in the
native tests. Independent review found that the admission logic could
nevertheless mistake a failed retirement observation for completed cleanup.

The review remediation treats unconfirmed retirement as a restart-required
fault. It is separate from ordinary cancellation and prevents another check
or connection save. The installed fixture now keeps its redirected logs
outside its required-empty configuration directory. Its SSH username and
file ACLs derive from the same local account token. A configuration preflight
and bounded client/server evidence identify which startup stage failed
without publishing raw SSH logs. These fixes do not establish the cause of
the earlier exit 255.

The installed phase checks idle action feedback. The separate renderer
regression holds a synthetic action pending through a check of a different
destination and verifies its own result still supplies the eventual feedback.
In local remediation acceptance, fault injection during startup and teardown
blocked both check and save after cancellation; no unrelated child was
signalled. The authenticated diagnostic passed all 20 cases on each native
client. Observed cancellation retirement was 10.2 ms on Linux and 15.1 ms
on Windows. The [restart-required screen](audits/managed-check-browser/browser-managed-expanded-dark-20-restart-required.png)
is a controlled Chromium result. The local Windows NSIS candidate built;
the installed eleven-phase gate is separate. See the exact-head results on
[PR #73](https://github.com/i-mud/imp/pull/73).

The [hosted Windows absent-relay trace](https://github.com/i-mud/imp/actions/runs/46132151852/job/140939538548)
distinguishes two outcomes on stock OpenSSH 9.5p2. Policy denial produced an
SSH channel refusal, exit 255 and an attributable forwarding fatal. With no
relay listening on `8787`, the same sshd confirmed the channel and then
closed it. The client exited 0 with no relay bytes; both pipes reached EOF
and stderr contained only the authentication preamble. The latter is a
generic connection failure, not a proven forwarding refusal. The Linux
container sshd refused the channel in both cases, including when the client
ran on Windows. The native diagnostic did not change.

The [next candidate run](https://github.com/i-mud/imp/actions/runs/46133143025/job/140942633911)
passed all 20 Windows diagnostic cases, built NSIS and passed the first ten
installed WebView2 phases. The eleventh timed out waiting for a check status;
its assertion did not identify the status. Replaying that fixture exposed a
sequencing error: disconnecting the producer after the subscriber opens queues
`live` at startup and `down` later. The installed fixture now disconnects the
producer before subscribing, then releases the held startup frames.

The [subsequent installed run](https://github.com/i-mud/imp/actions/runs/46134247855/job/140945973449)
reached the correct live, down, cancelled and unreachable results. The last
result failed an assertion that combined text containment with mandatory
line breaking at normal size. The fixture now checks the entire message and
every line's bounds at both sizes, and requires multiline wrapping at the
enlarged size. Neither the UI nor the debugger policy changed.

The [geometry run](https://github.com/i-mud/imp/actions/runs/46135555980/job/140950062207)
measured one contained line at normal size and two at enlarged size. The
installed phase then failed its final traffic audit, which had not distinguished
the desktop's existing node supervisor from a forwarded client. Both share
loopback in this Windows fixture: the supervisor probes `/healthz` on port 8787 even
in Managed mode. The fixture now attributes each such HTTP request by the
live client-side TCP tuple and the held desktop process, not by its URL alone.
An SSH-forwarded or unattributed health request must still fail acceptance.

**PR #73 final evidence (head `50d14a1b0f`).** The final pull-request
[Windows run 46137011771](https://github.com/i-mud/imp/actions/runs/46137011771/job/140954521263)
passed the native tests, the Windows OpenSSH diagnostic cases, the NSIS build
and all eleven installed WebView2 phases, including `managed-diagnostic`.
[CI run 46137011806](https://github.com/i-mud/imp/actions/runs/46137011806)
passed `check` and the Linux OpenSSH diagnostic job. The earlier failing runs
above stay as recorded; the first exit 255 was never explained. PR #73 was
merged and the release workflow published v0.8.0. That evidence covers the
candidate installer built from the final head, not the published v0.8.0
installer or server bundle, and no independent human onboarding is recorded.

Neither source-fixture results nor candidate-installer checks are
published-artifact acceptance or independent human onboarding. Slice 28
recruitment requirements remain unchanged. The
[roadmap](roadmap.md#slice-29---connection-onboarding) separates the read-only
diagnostic from deferred strict gameplay transport.

**29.4 implemented and published in [v0.9.0](https://github.com/i-mud/imp/releases/tag/v0.9.0)
([PR #74](https://github.com/i-mud/imp/pull/74), merge `a400786d04`).** Direct
connection codes. `imp-direct-wss setup/rotate --public-url` prints an `imp1.`
code carrying the verified `wss://HOST[:PORT]/state` endpoint and the pairing
token. The desktop's **Use remote Imp credentials** form accepts the code,
shows the decoded endpoint for review, and saves as before. The contract and
bounds are in the [Direct WSS guide](../deploy/direct-wss.md#connection-codes).
Manual URL and token entry stays supported and the server still prints the raw
token. The issuer, native save and renderer preview share one format corpus.
The tagged v0.8.0 native loader read all seven valid candidate saves with the
exact endpoint and token. The [masked preview](audits/direct-code-browser/browser-direct-preview.png)
and [restart notice](audits/direct-code-browser/browser-direct-saved.png) are
controlled Chromium evidence, not installed network traffic.

Evidence is separated by kind:

- **Authenticated Direct source fixture:** `npm run test:direct-code` runs
  verified issuance, native save and reload, and the production renderer
  clients against the authenticated gateway and relay behind a disposable TLS
  edge. All three scenarios passed on the final head: code-derived state and
  exact-context action without replay, identical manual setup, and wrong-token
  refusal.
- **Installed native configuration:** the final-head
  [Windows run 46179383983](https://github.com/i-mud/imp/actions/runs/46179383983)
  installed the candidate NSIS and passed all thirteen phases, including code
  entry, relaunch and `managed-diagnostic`, using reserved loopback endpoints
  that are never contacted. Both Managed SSH matrices passed 20/20, and hosted
  server bundle acceptance passed.
- **Published-artifact acceptance:** none recorded. The v0.9.0 installer and
  server bundle have not been exercised through ordinary play.

Limits: a code contains the reusable pairing token, so treat it as the token.
Unsupported endpoint spellings need manual configuration. Import doesn't test
connectivity, and TLS, DNS and public reachability requirements are
unchanged. The server keeps only a digest, so an existing token can't be
recovered. Save and restart remain necessary; confirm the intended
character's vitals update during play. Strict Guided gameplay stays deferred.
Published-artifact gameplay acceptance and independent player onboarding
remain outstanding (29.7).

**29.5b, published in v0.10.0: live switching without owned gameplay
processes ([PR #76](https://github.com/i-mud/imp/pull/76)).** **Save and connect**
is one native transaction: it checks the page generation and save admission,
validates and atomically persists the exact update, and applies it as the running
route when neither it nor the running route is Managed SSH. First setup,
Local, External SSH and Direct WSS switches, a changed Direct endpoint and a
same-endpoint replacement token therefore apply without restarting Imp. The
HUD refuses while an action is pending (writing nothing), retires its state
consumer first, and reloads onto the new running route; refusals resume the
same route without restoring an actionable context. A missing reply or a
superseded page reloads instead of resuming. Changes to or from Managed SSH,
including changed destinations, are saved and stay restart-required; the
Managed supervisor, the desktop node and the producer-side gateway are never
replaced. A reloaded page restores a pending or faulted Managed check from
native state. The on-disk format is unchanged.

Evidence by kind:

- **Native and renderer tests:** store tests cover exact-configuration
  activation, stale and replayed requests, equivalent saves, Managed
  restart-only saves, refusals that keep the page, declined activation during
  exit and a boot waiting behind a held save; admission tests cover the
  restored fault and exit after admission. DOM tests with the real App, HUD,
  store and clients cover consumer retirement before IPC, pending-action
  refusal, refusal resume, unknown or stale outcomes, a failed reload, retired
  reconnect timers and a restored fault.
- **Authenticated Direct source fixture:** `npm run test:direct-code` now runs
  two servers behind the disposable TLS edge with one shared state context:
  native save-and-connect from first setup, A to B, a rotated token and an
  offline endpoint, then Local with no token left running; renderer pages that
  switch A to B without carrying state, credentials or actions, a replaced
  token refused while its replacement works, and an offline route that retries
  only itself. All six renderer scenarios passed in WSL2 before publication.
- **Controlled Chromium:** `browser-direct` and `browser-managed` passed with
  the updated restart-only save contract; this is renderer evidence only.
- **Installed candidate:** the pull request's Windows workflow extends the
  installed NSIS/WebView2 gate with live first setup, Local to External,
  Direct token, endpoint and removal switches, code switches, an External
  relay `switch` phase with a held action, and a reload during a held Managed
  check. Its exact-head result is recorded on the pull request.
- **Published-artifact acceptance:** none.

Limits: an equivalent Direct save briefly reconnects the same route because
only native code can compare the stored token. The pending-action refusal
depends on the action still being in flight; an action that already settled as
uncertain stays uncertain. Installed Direct switching uses reserved endpoints,
so it proves the WebView's socket targets, not authentication; authenticated
Direct switching is source-fixture evidence. The installed gate runs without
the producer-side gateway. These are historical 29.5b results.

**29.5c: Managed SSH live activation, published in [v0.11.0](https://github.com/i-mud/imp/releases/tag/v0.11.0).**
Part A ([PR #77](https://github.com/i-mud/imp/pull/77)) proved confirmed retirement of
the production supervisor, contained child tree, stderr reader and owned
listeners while independent processes survived. Hosted fixture shutdown
took 20.182 ms on Linux and 39.951 ms on Windows; the one- and four-second
budgets were unchanged. This did not enable live changes or authenticate a
gameplay transition.

Part B ([PR #78](https://github.com/i-mud/imp/pull/78)) applies eligible
Managed SSH changes with **Save and connect**. An occupied forwarding port
or unconfirmed retirement can block activation. A gameplay retirement
fault leaves a successfully saved candidate on disk but prevents the old
page from resuming. The HUD boots with only the selected route's authority;
an unavailable replacement never falls back to the old server.

- **Native and renderer:** The final correction passed 142 native tests,
  17 ownership tests and 21 focused renderer cases locally, including
  faults before admission, during persistence and at the activation
  decision, distinct diagnostic faults, and reload without socket authority.
- **Authenticated source fixtures:** [CI](https://github.com/i-mud/imp/actions/runs/46285399031)
  and [Windows Build](https://github.com/i-mud/imp/actions/runs/46285399004) passed on
  signed head `0eb6f6169c93310b2c8c01264af5f5958d3d93e8`. Both platforms
  passed 20 stock OpenSSH diagnostic cases and authenticated switches between
  distinguishable relay contexts. Controlled A-to-B retirement and
  save-to-fresh-state were 20.150 ms and 227 ms on Linux, and 26.948 ms and
  719 ms on Windows. These are controlled source-fixture timings, not
  installed UI latency or WAN guarantees.
- **Installed candidate:** All 14 existing NSIS/WebView2 phases and the
  Managed round trip passed. The latter verified the same desktop process,
  selective retirement, independent service survival, distinct A/B state,
  no carried action authority, and delivery of the explicitly invoked
  B action once. The suite checked fixture and WebView2 policy cleanup.
  An earlier intermittent Windows diagnostic fixture startup failure
  remains unexplained and is not attributed to the application.

Startup adoption is unchanged. Shared-port probes do not reserve the port,
prove ownership or attribute subsequent gameplay streams. Windows can
permit listener sharing. The installed round trip did not exercise an
injected retirement timeout, a concurrent producer-side gateway, or a
separate authenticated username-only change; native and renderer tests
cover the fault semantics, and separate ownership tests cover the gateway.
The PR-built installer is not published-artifact acceptance. Slice 29.5
is complete; published-artifact and independent onboarding acceptance
remain in 29.7.

### 29.6 - Remote installer simplification

**Complete in [PR #80](https://github.com/i-mud/imp/pull/80), published in
[v0.12.0](https://github.com/i-mud/imp/releases/tag/v0.12.0).** The remote
quick start downloads the archive and its exact matching checksum from one
selected release. It verifies before extracting and runs the installer in
the verified private directory, even with `CDPATH` set. A failed install
retains the verified bundle and returns the installer exit status.

For fresh SSH, two manual downloads and four shell commands became one
paste and one tag entry, with the same installer route choice. The underlying
operations still run; no onboarding time was measured. The installer
distinguishes enabled and active services, optional loopback health, hook
insertion or review, and unverified gameplay. It gives route-specific desktop
steps and preserves existing connections and credentials on ordinary upgrades.

The synthetic acquisition fixture reproduced execution of the unrelated
installer on the reviewed block with inherited and shell-local `CDPATH`;
both cases passed after correction. Frozen candidate acceptance covered
isolated user systemd, startup integration, Direct and NAT fixtures, upgrades,
rollback and INT/TERM/HUP. [CI](https://github.com/i-mud/imp/actions/runs/46302342236)
and [Windows Build](https://github.com/i-mud/imp/actions/runs/46302342188)
passed on the final signed PR head.

Players still need a supported GMCP-capable TinyFugue build, the actual startup
file and early capture load, and trusted SSH login or explicit Direct setup.
Direct still requires operator-managed DNS and firewall configuration;
residential NAT also needs TCP 443 forwarding and an outside-network check.
Published-artifact owner acceptance is recorded in 29.7a below. Independent
onboarding remains outstanding. Slice 28 recruitment gates are unchanged.

### 29.7a - Published-artifact owner acceptance

**Complete for the priority routes on
[v0.12.0](https://github.com/i-mud/imp/releases/tag/v0.12.0).** Owner gameplay used
the upgraded Windows desktop and matching Linux server bundle. Clean Windows
installation and launch were verified separately in a disposable guest, not
during the owner run or by an independent player.

- **Local Mudlet:** Imported the package in the test profile, saw the intended
  character and changing vitals, observed a natural vital alert, delivered one
  `look`, and recovered fresh state after relaunch without replay.
- **Managed SSH:** Trusted native Windows OpenSSH login via an existing alias,
  connection check, live save, changing intended vitals, natural alert, one
  `look`, and fresh state after relaunch without replay. On a normal
  TinyFugue 5.2.4 startup, the capture hook loaded before the owner manually
  connected, then vitals reached Imp.
- **External SSH:** The player-owned native Windows forward listened only on
  `127.0.0.1:8789`. The correct character's vitals changed, one `look` reached
  the intended session, and forward loss recovered without replay. The same
  tunnel stayed healthy while Imp was closed; fresh vitals resumed on relaunch.
- **Managed loss and live switch to Local:** The same desktop process replaced
  its retired SSH child after an authorized interruption. Switching to the
  distinct Local session retired the replacement and released `8789`. The
  intended Mudlet state was fresh, both clients stayed running, and no replay
  was observed.

Separate server-login fields passed the unsaved Managed diagnostic on the
owner's desktop; saved owner gameplay used the existing alias. The disposable
published-app rehearsal exercised structured activation and action fencing with
synthetic contexts. No action was sent against stale state during live recovery.

Direct WSS showed fresh intended state after an authorized token rotation. The
server's credential file had been preserved across upgrade, but the available
old token did not match it. End-to-end recovery with the original token,
Direct actions, and off-network NAT were not tested. Direct remains outside
initial recruitment.

The owner needed help interpreting an installer checkbox, distinguishing Mudlet
vital alerts from TinyFugue text matching, and diagnosing the Direct reconnect
message. Time to live state was not measured. Two
[hosted Windows SSH-status failures](https://github.com/i-mud/imp/actions/runs/46304657277/job/141477224740)
remain unexplained and are separate from the previously corrected immediate TCP
refusal assertion. No independent player was contacted; 29.7b has not started
and, by owner decision, is paused pending 29.8.

## Slice 28 — External Alpha Readiness

**In progress.** The 28.0 audit is complete; it inspected
[v0.5.3](https://github.com/i-mud/imp/releases/tag/v0.5.3), current
instructions, and prior evidence without installing Imp or contacting
testers. The separate [Slice 27 acceptance](#slice-27-implementation--complete)
covers the operator's installed Windows checks, not independent onboarding.

**28.1 merged in [PR #62](https://github.com/i-mud/imp/pull/62).** The External SSH example's omitted local
bind address was a conditional hazard with nondefault OpenSSH client
`GatewayPorts`, not an observed exposure. In an isolated Linux OpenSSH
client/server check with `GatewayPorts=yes` and SSH on port 2222, the
corrected example listened only on `127.0.0.1:8789`; the server's
loopback port 8787 and the forwarded port 8789 returned the same fixture
`/healthz` response.
This checks the SSH bind and endpoint distinction, not native Windows
behavior, Imp runtime acceptance, or live MUD state.

**28.2 merged in [PR #63](https://github.com/i-mud/imp/pull/63).** The README now starts with the Windows download,
local Mudlet and remote TinyFugue routes, and first-use checks. The HUD image
shows the published v0.5.3 frontend rendered in Chromium with synthetic data,
not an installed Windows session. Public issue forms accept Local reports and
player feedback without requiring logs.

**28.3: recruitment has not begun and is paused by owner decision pending 29.8.**
Prior live integration and published-release acceptance support this limited
pilot, not a claim of independent clean-install success. Stage A needs neither
a new disposable Windows guest nor another owner acceptance pass. No tester
has been contacted and no independent onboarding or gameplay feedback recorded.

The alpha feedback, bug report, and feature request forms rendered in the
signed-in issue chooser. No issue was submitted. Players can also give feedback
directly to the owner. The pending `SECURITY.md` support-policy decision does
not block Stage A.

For [Stage B and broader recruitment](roadmap.md#slice-28---external-alpha-readiness),
keep these verification requirements distinct:

- **Managed SSH:** Before offering the route, establish host trust, the actual
  running TF 5.2.4+ build with the readiness fix, the actual startup file loading
  capture before connection, and verify trusted noninteractive native Windows
  OpenSSH using either a supported alias or structured server-login fields.
- **External SSH:** Establish the remote TF prerequisites and verify the native
  Windows listener is only `127.0.0.1:8789`. The v0.12.0 owner run verified that
  bind for its own tunnel; it does not prove other players' configurations.
  Direct WSS is optional, not an initial recruitment route.
- **Stage C:** The [v0.12.0 owner checks](#297a---published-artifact-owner-acceptance)
  are recorded. Independent onboarding evidence on each priority path is
  still required before widening recruitment.

## Slice 25 published-artifact live acceptance

Published-artifact live acceptance for Slice 25 used the
[`v0.4.1`](https://github.com/i-mud/imp/releases/tag/v0.4.1) Linux server bundle
and the `v0.4.0` Windows x64 installer. The server needs no host Python. It ships
SSH, Direct, and
install-only installation, automatic Direct WSS for supported directly-addressed
hosts, explicit router/NAT support, and an Imp-restricted Caddy edge with schema-3
literal raw-target isolation. `v0.4.0` introduced that work; `v0.4.1` fixes the
directly-addressed DNS preflight on hosts where `ip -j` emits an empty address
entry. Runtime and migration work landed in
[`5687cba`](https://github.com/i-mud/imp/commit/5687cba5cb70405cf781a02b84797433927c62cb);
TinyFugue feed-restart recovery landed in
[`5c1742b`](https://github.com/i-mud/imp/commit/5c1742b6efff03bfe4c07e8c17a502de21417d09).

**Slice 25 is complete.** Router/NAT live acceptance used **DEVELOPMENT-labelled
artifacts**:

| Check                                                               | Result |
| ------------------------------------------------------------------- | ------ |
| Router/NAT deployment with publicly trusted TLS                     | PASS   |
| Owned v2-to-v3 policy migration                                     | PASS   |
| External authentication and raw-route isolation                     | PASS   |
| TinyFugue GMCP and desktop Direct                                   | PASS   |
| Real service/feed restart recovery                                  | PASS   |
| Idempotent reinstall preserving credentials and certificate storage | PASS   |

Published artifacts were then exercised:

| Check                                                                                          | Result |
| ---------------------------------------------------------------------------------------------- | ------ |
| Published `v0.4.0` bundle and Windows installer smoke on the NAT host                          | PASS   |
| Clean directly-addressed VPS, automatic Direct install, published `v0.4.1` bundle              | PASS   |
| Public-CA certificate, raw-route isolation, external authentication, previous-token rejection  | PASS   |
| TinyFugue, desktop Direct, service/feed and Caddy restart recovery, idempotent reinstall (VPS) | PASS   |

Feed-restart recovery is not reboot recovery: a full host reboot discards the
ephemeral checkpoint, so the feed waits for character identity from GMCP.
Existing TinyFugue sessions using the old hook need one
`/load ~/.config/imp/capture.tf`; do not reboot without operator approval.
The [Slice 25 evidence](#slice-25---connection-oriented-server-installation)
preserves the initial failures and subsequent passing corrections. The
[roadmap follow-ups](roadmap.md#acceptance-follow-ups) distinguish work implemented
in Slice 26 from retained limitations; they do not invalidate Slice 25 acceptance.
Slice 26 later accepted the published `v0.4.6` artifacts; see
[its re-acceptance](#re-acceptance-with-tinyfugue-524--pass-slice-26-complete).

## Slice 26 implementation — complete

Slice 26 is complete after published `v0.4.6` live acceptance with TinyFugue
5.2.4 or later. PR1
[#48](https://github.com/i-mud/imp/pull/48) landed startup-file onboarding; PR2
[#49](https://github.com/i-mud/imp/pull/49) landed the saved Direct-credential
warning; PR3 [#50](https://github.com/i-mud/imp/pull/50) landed NAT preflight
classification; PR4 [#51](https://github.com/i-mud/imp/pull/51) landed exact-owned
retained-edge recovery.

Item 5 ([#52](https://github.com/i-mud/imp/pull/52)) implements completion-message
and installation-doc corrections: retained
Direct already reports preservation, no public verification and no new token;
SSH `--no-start` makes no readiness claim; fresh install-only is distinguished
from an upgrade that preserves connection configuration.

Item 5 verification passed: 12 actual-installer smoke scenarios covered SSH,
install-only, omitted-mode upgrades and fresh/retained Direct, including
credential and service-state preservation where promised. The five installer
fixture tests and `npm run check` also passed. The smoke used isolated homes and
fixture runtime/systemd/public-edge boundaries; it does not prove live connectivity.

These are implementation dispositions, not new live acceptance or publication
claims. One-level literal include inspection does not cover arbitrary nested
startup includes, and real Caddy/native TinyFugue runtime CI remains open. See the
[Slice 26 scope and evidence limits](roadmap.md#slice-26---installation-reliability-and-onboarding).

### 2026-10-30 — published v0.4.6 read-only acceptance: BLOCKED

**Phase A artifact verification passed; Slice 26 live acceptance and closure
remain BLOCKED.** The operator authorized no VPS or desktop changes, required
the existing TinyFugue session to remain untouched, and had no isolated hosts
available. This is bounded read-only evidence, not a complete environment audit
or a replacement for the historical Slice 25 acceptance above.

Published release: [v0.4.6](https://github.com/i-mud/imp/releases/tag/v0.4.6).
Signed annotated tag `00f904d15ce0c9c913ab09f1171d5f2f6b687fbc` resolves to
commit `f952f5f89e18681e36fff3b465742a63e5641d17`; GitHub reported its signature
valid. [Release run 41007081793](https://github.com/i-mud/imp/actions/runs/41007081793)
passed semantic-release, tag verification, Linux build/frozen acceptance,
Windows NSIS build and publication.

| Downloaded asset         | SHA256                                                             |
| ------------------------ | ------------------------------------------------------------------ |
| Linux server archive     | `c28502bf87ea74e8452d951c192df8a929950a0fb91c57f870b03307a912a313` |
| Published checksum asset | `3c88872679b5b64f2c895bfe9ec5e629119840325fb6656b44463db5c5b38836` |
| Windows NSIS installer   | `b20a74bdd26d489b394c6e955a3abac886e46e9f0cb5384a21a71fe6a840627b` |

The Linux archive matched its published checksum; extracted internal checksums
passed **50/50**, and `VERSION`/`BUILD_INFO` reported **0.4.6**. Under the existing
`scripts/exec-guard.py` Landlock guard (ABI 7), with Python environment variables
unset and `PATH=/nonexistent`, published `relay --help` and
`runtime-check 0.4.6` exited 0. Both system and venv Python execution were denied
with exit 126. Developer Python launched the guard, but the frozen child did not
require host Python. This proves bounded frozen startup/version validation,
not live service operation. Unsupported top-level `--help`/`--version` probes
are not defects.

**Observed inventory, not accepted targets:** the active VPS still ran 0.4.1
with a schema-3 Direct edge and an existing TF session. A second VPS had occupied
public ports and unrelated services and was excluded, not treated as disposable.
Local Windows had installed Imp 0.4.0; a separately observed remote Windows host's
Imp version remained unverified. No actual router/NAT target or disposable
schema-1/schema-2 legacy targets were established.

| Required live coverage              | Result / missing boundary                                                                                                                  |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| PR #48 — TF startup onboarding      | BLOCKED: actual startup selection, hook-before-login and real operator invocation not exercised.                                           |
| PR #49 — saved Direct credentials   | BLOCKED: no desktop UI run for cancel/pending edits, confirmed removal, blank-token preservation, replacement or restart persistence.      |
| PR #50 — NAT classification         | BLOCKED: no authorized real Direct/NAT preflight and installer confirmation path.                                                          |
| PR #51 — retained-edge recovery     | BLOCKED: no isolated exact-owned inactive legacy edge, guarded commit/refusal or rollback acceptance.                                      |
| PR #52 — installation messages/docs | BLOCKED: no live fresh/retained Direct, SSH `--no-start`, install-only or upgrade flow; fixture results above are not live evidence.       |
| Direct VPS                          | BLOCKED: no authorized v0.4.6 install/reinstall or retained-credential test; current inventory is not acceptance.                          |
| Router/NAT                          | BLOCKED: no approved private host/router-forward environment or external reachability test.                                                |
| Schema-1 Direct / schema-2 NAT      | BLOCKED: disposable exact-owned inactive fixtures with missing `gateway.env`, real systemd/Caddy/TLS, commit and rollback remain required. |
| Windows published NSIS              | BLOCKED: no authorized isolated profile, installation or native UI/persistence run.                                                        |
| Public security                     | BLOCKED: no external verifier, TLS/auth/raw-target probes or public acceptance run.                                                        |

No installs, restarts, credential rotation/replacement, TF startup edits, login
or action were attempted. A final read-only VPS recheck still observed 0.4.1,
the same enabled/active relay/feed/gateway/Caddy PIDs, one TF process, unchanged
hashes for the three observed public-edge files, and unchanged `gateway.env`
mode/size metadata. Credential bytes and certificate storage were not compared;
exact generated-edge/TLS ownership and complete service-state preservation were
not proven. **No live changes were made, so no rollback/restoration was needed.**
All five work-item live results remain BLOCKED; Slice 26 stays **In progress**.

### 2026-10-31 — published v0.4.6 segment 1: partial live acceptance

**Segment 1 completed; Slice 26 remains In progress, not accepted or closed.**
The dated BLOCKED attempt above remains historical. An actual router/NAT target
is now established (Ubuntu 26.04.1), alongside the directly-addressed VPS.
Both used the unchanged published Linux archive with SHA256
`c28502bf87ea74e8452d951c192df8a929950a0fb91c57f870b03307a912a313`;
internal checksums passed **50/50** on each target.

On each host, explicit retained-Direct installation and omitted-mode reinstall
exited 0, and the installed runtime passed `runtime-check 0.4.6`. The existing
credential and selected TF startup file remained byte-identical. Completion
output accurately reported retained configuration, no generated/rotated token,
and no public authentication verification. The exact existing startup hook was
retained, with the honest warning that TF load order was not established.
Neither the printed rotation command nor TF reload instructions were executed.

NAT preflight returned `nat-no-public`; explicit `--behind-nat` DNS validation
accepted one public A record and no AAAA record. This exercises NAT-eligible
classification and the explicit retained-edge path, **not** interactive NAT
confirmation, fresh provisioning or router configuration.

While each host ran 0.4.6, the other host supplied genuinely external, bounded
HTTP probes with normal trusted TLS, no redirects and literal raw targets.
`/healthz` returned **200**, `/state` **426**, and `/ingest`, `/action-consumer`,
`/unknown`, `/st%61te`, "/foo/../state", `/%2e/state`, `/state/` and "//state"
returned **404**; TLS verification returned 0 throughout. These are external
**HTTP/TLS/routing** results, not bundled public-verifier or authenticated WSS
evidence, authoritative feed identity, or an external port-8787 scan.

| Work item / boundary                | Segment 1 result and remaining acceptance                                                                                                                                                                                              |
| ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| PR #48 — TF startup onboarding      | PARTIAL PASS: exact existing hook retained and load-order warning accurate; actual startup selection/order, hook-before-login and fresh TF identity remain untested.                                                                   |
| PR #49 — saved Direct credentials   | NOT RUN: Windows cancel/pending edits, confirmed removal, blank-token preservation, replacement and restart persistence remain.                                                                                                        |
| PR #50 — NAT classification         | PARTIAL PASS: one live NAT-eligible classification and explicit `--behind-nat` retained-edge path; interactive confirmation/refusal and fresh NAT provisioning remain.                                                                 |
| PR #51 — retained-edge recovery     | NOT RUN: disposable exact-owned inactive schema-1 Direct/schema-2 NAT with missing `gateway.env`, real systemd/Caddy/TLS, guarded commit/refusal and rollback remain.                                                                  |
| PR #52 — installation messages/docs | PARTIAL PASS: retained Direct and omitted-mode upgrades truthfully preserve configuration without a token/public-verification claim; fresh Direct, SSH `--no-start` and fresh install-only remain.                                     |
| Public security / identity          | PARTIAL PASS: external trusted TLS and bounded HTTP raw-route isolation; authenticated WSS/public verifier and authoritative identity remain untested.                                                                                 |
| Windows published NSIS              | NOT RUN: read-only inspection found actual `imp-desktop.exe` ProductVersion 0.4.0 and no running Imp desktop/node processes; selected existing profile changes, installation and native UI/persistence are not yet approved/exercised. |

**Final infrastructure and scoped restoration:** the NAT host is back on
**0.4.0**, with all 14 inventoried objects matching original bytes/link targets,
modes, ownership and nanosecond mtime; the directly-addressed host is back on
**0.4.1**, with eight inventoried objects matching those properties and directory
modes restored. Private credential/startup byte comparisons passed on both.
Relay/feed/gateway are enabled and active, relay health is **200**, and relay/
gateway ports remain loopback-only on both. Existing Caddy stayed enabled/active
without restart (NAT PID **1163**, Direct PID **770**); protected edge files and
service masks were unchanged. NAT had zero TF processes before/after; Direct
retained TF PID **3033** with the same start time. No root mutations, credential
rotation/replacement, or MUD actions occurred.

Private scoped recovery backups/logs remain on both hosts; their contents are
not published. NAT retains an **inactive 0.4.6 release directory** and private
acceptance artifacts; Direct's acceptance-created 0.4.6 release was removed,
with private backups and uploaded/extracted acceptance artifacts retained.
Restoration is scoped, not a whole-host rollback: TLS-store comparison covered
directory metadata only, **not certificate/private-key preservation**.

Supporting snapshot/self-check tooling and its deployment README are uncommitted
on branch test/reusable-live-acceptance, not a new published PR or release. Syntax,
self-check and read-only actual-host snapshot checks passed; documentation
reference checks passed **438**, and formatting was applied. Targeted source
transaction-ownership/quiescence tests passed **41** (**468 deselected**), using
fake boundaries, not the published live runtime. A separate installer-fixture
test invocation timed out at the MCP boundary, so its outcome is unknown; no
full-suite PASS is claimed. All five work items remain incomplete for overall
live acceptance; legacy recovery, Windows, fresh installs and real TF identity
remain required.

### 2026-10-31 — continuation: schema-2 NAT and Windows evidence

**Slice 26 remains In progress; this is partial live evidence, not closure.**
An actual schema-2 canonical NAT fixture was recovered with the published 0.4.6
installer. The operator confirmed token receipt in their own terminal and
installer completion; read-only final state was schema 3, pending null,
gateway and Caddy active, runtime 0.4.6. A narrow privileged audit shows enable
and commit invocations under the same transaction UUID
b15a71e9-625c-48eb-836b-670c1267941f, with actual timestamps. It proves
invocations, not child exit codes; direct pending-journal polling missed the
precise token-handoff timing, so that moment is unobserved. Final state and
operator completion are separate evidence.

The operator reports the published public verifier passed via both loopback and
external routes; the external source was the existing avatar host with the
exact 0.4.6 bundle, and the loopback/external distinction is retained. This
does not establish authoritative MUD state or any real MUD action.

A red installer diagnostic, "Unit imp-gateway.service not loaded" from
reset-failed, is tolerated by the installer (`|| true`); the gateway was loaded
and active afterward. Only that diagnostic is not evidence of a product defect.

Windows: the operator's "everything passed" is interpreted only as the seven-case
checklist: saved Direct on restart; switching to Local showing the save warning;
Cancel preserving pending Local while Direct URL stays retained; blank-token
Direct save; confirmed Local persisting across restart; and URL/token indicator
removal. It does not cover other modes, explicit token replacement or MUD state.
The verified published 0.4.6 NSIS was installed, then Windows was restored to
0.4.0 (874 original files, registry, shortcut, profile). Thirteen cache ACL
differences remain by explicit user decision, keeping narrower inheritance
rather than changing parent ACLs; exact ACL restoration is not claimed. Private
backup access was verified as user and SYSTEM only, with no further ACL changes.

The NAT host's root restore is **pending** an operator command: the latest 0.4.6
test credential is active and does not match the original. The original is
parked in a private backup and TLS storage was safe; final restoration is not
claimed, and further tests stay paused until recovery is verified. The
directly-addressed host remains original 0.4.1 with no added legacy
authorization. Root fixture scripts passed review but are not product code; the
41 source-guard fixture tests remain separate.

Nested includes, real-runtime CI, Slice 25 acceptance and prior history are
unchanged.

### 2026-10-31 — revised final state: published 0.4.6 retained on all three

**Slice 26 remains In progress; this is final infrastructure state, not
closure.** The operator explicitly revised the final policy from restoring old
versions to retaining published 0.4.6 with original credentials and
configuration. The earlier 0.4.0/0.4.1 restorations above were therefore
intermediate, not an intent to downgrade finally; that dated evidence is
preserved. Allowed actions were installer/user-service restarts and the reviewed
gameserver root recovery; no rotation, new test credential, DNS/router/firewall
change, TF termination or MUD action occurred.

- **NAT host:** the operator completed the reviewed root recovery. The parent
  verified original 0.4.0, original credential byte-equal, schema 3, pending
  null and all services enabled/active. One published no-mode upgrade then
  exited 0: runtime 0.4.6, original credential equal to the parked copy, root
  edge/startup bytes and metadata exact, Caddy unchanged (PID 350706), loopback
  relay/gateway, user units on 0.4.6, relay health 200. TLS-store restoration
  rests on the operator-confirmed reviewed script, not an independent full root
  TLS read. The disposable test identity is retired by the original-credential
  restore and comparison; no further rotation or generation occurred.
- **Directly-addressed host:** a single published no-mode install with the
  existing exact startup hook exited 0 with runtime-check 0.4.6, enabled/active
  user units and loopback health 200. Credential/startup, edge files and
  marker schema 3/pending null were preserved; TF PID 3033 kept its start time,
  and the imp-caddy unit stayed enabled/active on unchanged PID 770. The running TF has not loaded the new capture
  hook, so no TF startup acceptance is claimed.
- **Windows:** the verified published 0.4.6 NSIS installed per-user with exit 0;
  registry and executable report 0.4.6. Before/after snapshots of the entire
  native profile (file sizes, hashes, ACLs) were identical, the accepted 13
  cache ACL exception remained, and the app was not launched. The installer was
  reported Authenticode NotSigned; its published SHA256 matched. UI/runtime was
  not retested after this install.

Older-version backups and residue remain private, not the final runtime.
Remaining acceptance is blocked: new-scope work, schema-1, fresh/interactive NAT,
real TF startup identity and the remaining Windows cases.

Additional fixture evidence: an unmodified published 0.4.6 bundle passed a
**five-case completion-only smoke** in **3.05 s**: fresh SSH with mock services
active, SSH `--no-start` configured but not ready, fresh install-only with no
remote connection configured, and existing install-only/omitted-mode upgrades
preserving configuration. Only private HOME and fake user-systemctl boundaries
were substituted; frozen runtime checks were actual, with no source/binary
bundle modification. This supports PR #52 completion distinctions alongside the
live retained-Direct and operator-confirmed legacy-Direct/public-auth evidence;
it is not native connectivity acceptance.

The shipping-bundle startup fixture cases also passed isolated file
preservation/include/manual-selection checks, not real TF login. The full new
frozen matrix did **not** complete: one attempt exhausted temporary storage and
a different-TMPDIR rerun timed out after startup cases passed. No full-matrix
PASS is claimed; the 41 source-guard tests remain separate. A schema-1 fixture
and reviewed root/observer scripts are staged and hash-verified only, awaiting
the operator's preparation command; no new root fixture run or PASS is claimed.

### 2026-10-31 — schema-1 Direct continuation: recovery and external checks

**Slice 26 remains In progress.** The staged canonical schema-1 fixture was
subsequently executed on the directly-addressed VPS with the pinned, unchanged
published 0.4.6 installer and inherited-terminal observer wrapper. This is a
constructed fixture, not proof of historical upgrade provenance. Actual child
exit was **0**. Metadata observed one transaction UUID,
845eda6c-8bd5-40e6-b118-1acca8157672, across schema-1 enable with absent then
present credential file, followed by schema 3/pending null at commit.
The operator received the test token privately. Runtime is 0.4.6, services and
Caddy are enabled/active, ports 8787/8788 are loopback-only, and TF PID 3033
retained its start time. Actual published preflight on this VPS returned
`direct`.

The operator reports the exact published 0.4.6 public verifier **passed** from
the genuinely external NAT host: trusted TLS, authenticated state hello,
wrong/absent-credential rejection, privileged/unknown HTTP and WebSocket route
isolation, and minimal health, per the verifier contract. No action frames were
sent. Independent external HTTP probes also returned health **200**, state GET
**426** and the eight previously listed bad raw targets **404**; valid
WebSocket-upgrade requests to those bad targets also returned **404**.
All used normal TLS (verification 0), literal raw targets and no redirects.
Connections to this public hostname's ports 8787/8788 were unreachable/refused;
this is scoped reachability evidence, not an all-address port scan.

**Current identity/restoration boundary:** all three installations remain
0.4.6, but the Direct host now has the disposable fixture identity active.
Its original credential and 0.4.6 TLS/configuration baseline remain privately
parked pending operator root restoration; the earlier original-identity
final-state note is historical, not this segment's final restoration claim.
Fresh interactive NAT and real TF-session acceptance remain pending. The
accepted Windows cache ACL exception is unchanged.

### 2026-10-31 — native UI checkpoint and cleared-transaction guard

Remaining native UI cases are now **operator-observed PASS**:

- Direct-to-Direct explicit token replacement saved without a removal warning;
  full restart connected over WSS with real identity/vitals visible.
- A URL-only hostname case change with blank token saved and survived restart
  with connected state, exercising token retention.
- External removal persisted across restart with Direct fields absent. An
  initial reported failure was instruction ambiguity (Remove before Cancel),
  not a demonstrated product defect. After returning to Direct, External Save
  warning/Cancel retained pending External edits while saved Direct URL/token
  remained present, independently checked without exposing contents.
- Managed warning/Cancel retained pending mode/alias; approved removal and
  restart preserved Managed/alias with former Direct fields absent.

The closed Windows app was restored to its original three native configuration
files: byte hashes and ACLs match the original fresh manifest. The executable
remains exact published 0.4.6, with no Imp process, listener or owned SSH forward;
no unrelated SSH session was stopped. No ACL changes were needed. Ordinary
WebView caches were left untouched under revised permission; the accepted 13
cache ACL differences remain historical.

The actual published compiled helper was also invoked with the cleared
schema-1 transaction UUID: guarded commit returned **1**, reporting
"no pending Direct edge transaction to commit; nothing changed". Marker hash
and active Caddy PID 234886 were unchanged; no sudo or journal destruction was
involved. This is actual-artifact guard evidence, separate from the 41 isolated
source cases, not another successful recovery transaction.

The NAT interactive fixture is staged only, awaiting review and Direct-host
restoration; it has caused no outage. The Direct test identity remains active
pending the operator's reviewed 0.4.6 original-baseline root restore; marker has
no pending transaction and TF PID 3033 is unchanged. **Slice 26 remains In
progress** until interactive NAT, TF acceptance and restorations are complete.

### Interactive NAT continuation — refusal, confirmation and public verification

The Direct/schema-1 host has now been restored to its original credential,
configuration and root state while retaining **0.4.6**. Parent checks confirmed
original credential byte equality, schema 3/behind-NAT false/pending null,
enabled/active services and unchanged original TF PID 3033. This supersedes the
pending Direct restoration checkpoint above, not the historical evidence.

A fresh canonical schema-2 NAT stage then exercised the **actual published
0.4.6 interactive installer**, not mocked confirmation:

- With the default home startup file absent, the operator explicitly selected
  the existing project startup file. Accepting default Choice **[2]** stopped
  with child exit **1**; schema 2/pending null, absent gateway credential,
  Caddyfile, marker and selected startup remained unchanged by comparisons.
- A separate run selected **1** and exited **0**. Metadata observed the same
  transaction UUID b3942fde-32cf-49fd-a8fd-af3dd1f7c2ed from schema-2
  credential-absent state through pending enable with absent then present
  credential, to schema 3/pending null and successful child exit. The operator
  received the disposable token privately.

Parent checks found Caddy (PID 29464), relay (29315), feed (29320) and gateway
(29484) enabled/active; 8787/8788 were loopback-only, public listeners were
80/443, and startup bytes remained unchanged. The tolerated reset-failed
"gateway unit not loaded" diagnostic recurred; the installer explicitly permits
that failure and the final gateway was active.

The operator reports both published NAT public-verifier runs **PASS**:
local with `--verify-via-loopback`, and genuinely external from the restored
Direct host **without** that flag. No MUD action frames were sent. These are
operator-observed published-artifact checks, separate from the frozen fixture,
source-test and injected-boundary evidence above.

Independent read-only external NAT checks from the Direct host also passed:
all **16/16** GET/WebSocket-upgrade probes of the eight bad raw targets above
returned **404**, curl exit 0, TLS verification 0 and zero redirects. System CA,
literal paths, no proxy/curl configuration, bounded timeouts and no credentials
were used. Health returned **200** with exactly `{"status":"ok"}` plus newline;
ordinary state GET returned **426**. Two TCP-only connects to the public IPv4
ports 8787/8788 timed out without sending payload; this is scoped evidence,
not a port scan. Authenticated WSS remains the separate operator verifier PASS.
Windows read-only preflight again matched the original three native files'
hashes/ACLs, restricted backup access and unchanged 0.4.6 executable, with no
Imp/Node process, listener or owned forward.

All installations remain 0.4.6; native UI checks/configuration restoration are
complete as previously bounded, including the accepted cache ACL exception.
The NAT original credential remains privately parked and final NAT restoration
is pending after real TF-session acceptance. Final source checks and publishing
remain pending. **Slice 26 remains In progress; this is not closure.**

### Isolated TF session checkpoint — identity observed, freshness pending

The operator withdrew the proposed Direct-host switch and confirmed a distinct,
isolated test character loaded on the NAT host. Using the published Windows
0.4.6 desktop paired over Direct WSS with the disposable NAT credential, they
report the **correct isolated character identity and vitals visible**, not the
Direct-host character or cached identity.

A read-only process observation found one TF, one TF-owned feed watcher and one
TF-owned action consumer. Counts were non-atomic with seven process-read races;
an opaque same-process fingerprint was retained privately. Health reported one
producer, snapshot present, sequence 5, but **feed stale**. This does not prove
a fresh/live snapshot. A bounded 120-second natural-GMCP observation is pending
before the authorized restart test; no actions were sent. NAT original
credential restoration and final restoration of the three Windows native
configuration files remain pending.

### TF action checkpoint — observed failure; affected acceptance stopped

The operator explicitly authorized **one** harmless `look` through the actual
Windows UI for the isolated NAT test character. After clicking, they reported
"clicking the actions caused tf to freeze": terminal input and output stopped.
The operator then independently closed the tab, relaunched TF with the same
PowerShell command, reconnected the test character and tried one click again;
the second attempt also froze, and that state was left untouched. These are
**two operator-reported reproductions**, not PASS results. The second attempt
was operator-initiated, not requested by the assistant. Delivery is uncertain;
no further actions are allowed. Affected acceptance and the restart test are
stopped for read-only diagnosis; no agent reproduction, restart or product patch was made.

The bounded monitor saw live feed at least once (seven stale samples, one live
over 14 seconds), ending live with one producer, snapshot present and sequence 5. It counted one TF, one watcher and zero action consumers; the opaque TF
fingerprint differed from the earlier baseline, explained by the operator's
relaunch, not automatic product restart/recovery. Each reported attempt was one
click; duplicate delivery or replay is not established. These observations
prove neither action delivery nor recovery; the freeze cause remains
undetermined. Earlier identity/verifier positives do not turn this failure into
a pass. NAT original-credential and Windows three-file restoration remain
pending controlled diagnosis. **Slice 26 remains In progress.**

### Final segment decision — FAILED; original identities restored on 0.4.6

**Acceptance FAILED; Slice 26 remains In progress, not closed.** The two
operator-reported TF input/output freezes after one UI Look per attempt remain
the blocking result; the second followed an independent operator relaunch/retry.
No duplicate-delivery/replay or automatic recovery is established. Correct
isolated-character identity/vitals over WSS and a fresh/live feed observation
passed, but relay/feed restart acceptance was **not tested**, stopped by failure.

Minimal observed reproduction used the unchanged published 0.4.6 bundle,
the then-used TF build **5.2.3-6-ge164a1d**, early capture with the selected
private startup file, isolated-character login and the actual Windows 0.4.6
Direct-WSS Look UI.
TF binary SHA256 was
`705302c72060db7b408bb83cf61a7e529b32a710905e5b6407434116cd1b4728`.
Read-only diagnosis found TF alive/sleeping in `anon_pipe_read`, with persistent
helper stdout descriptors (watcher 4, consumer 9). Helpers were observed alive;
earlier non-atomic counts are not proof of helper failure. Exact triggering
mechanism remains unconfirmed: `lpquote` is only a hypothesis, without its actual
runtime value or permitted syscall tracing. Changed fingerprint reflects the
operator relaunch, not same-TF continuity.

| Work item                         | Final bounded disposition                                                                                                                               |
| --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| PR #48 — TF onboarding            | Onboarding fixtures, real explicit startup selection/preservation/early hook and identity PASS; action integration FAIL blocks closure.                 |
| PR #49 — saved Direct credentials | Operator native UI cases PASS, including replacement, URL-only blank-token retention and mode-change warning/cancel/removal/persistence.                |
| PR #50 — NAT classification       | Actual published Direct preflight and interactive NAT refusal/confirmation PASS.                                                                        |
| PR #51 — retained-edge recovery   | Actual canonical schema-1/schema-2 fixtures PASS; constructed provenance and isolated negative-guard limits remain as recorded.                         |
| PR #52 — installation messages    | PASS within live Direct and isolated SSH/install-only completion boundaries; not live native SSH connectivity acceptance.                               |
| External security                 | Direct and NAT trusted-TLS checks PASS; NAT 16/16 bad-target HTTP/upgrade rejections and operator public-verifier results remain separately attributed. |

**Cleanup/restoration is now complete within the recorded scopes**, superseding
the earlier pending checkpoints. Authorized TERM cleanup removed only the
recorded frozen test process tree, with bounded exits, no KILL and no unrelated
process termination. Windows Imp was closed; only the original three native
configuration files were restored, exact hashes/ACLs matched, with zero ACL
changes. Published 0.4.6 remains unchanged, no Imp/node/native listener/owned
forward remains, and ordinary caches were untouched; the previously accepted
13 cache ACL exception still stands.

The operator executed the reviewed fresh NAT root restore successfully.
Independent read-only checks confirmed runtime **0.4.6**, current credential
byte-equal to both fresh and earlier original parked copies, schema 3/NAT true/
intended hostname/pending null, original root Caddyfile/unit bytes and ownership/
modes/link count, preserved masks, and enabled/active Caddy (PID 34317) without
drop-ins or pending reload. Relay/feed/gateway are enabled/active, 8787/8788
loopback-only; public listeners are TCP 80/443 and UDP 443. TF/test tree count is
zero; original startup bytes/mode and a single canonical hook were verified.
Fresh private original/disposable/admission records remain, with root backup
mode 0700. TLS archive contents were not independently readable unprivileged:
preservation there rests on operator success and reviewed helper assertions,
not an independent full TLS comparison. Direct-host original credential/config/
root state on 0.4.6 and original TF PID 3033 remain restored, with no added work.

Proposed follow-up is a **separate fix PR**: reproduce persistent-quote/
reentrancy behavior offline, then fix with regression coverage. No product code
or installed artifact was patched during acceptance. Documentation validation
and publication are tracked separately in the evidence PR; they do not imply
acceptance. Slice 25 acceptance, arbitrary nested-include limits and real-runtime
CI follow-ups are unchanged.

### Re-acceptance with TinyFugue 5.2.4 — PASS; Slice 26 complete

**The blocking action freeze is fixed, and Slice 26 is complete.** The freeze
was a TinyFugue defect, not an Imp defect: Imp's action path was unchanged across
0.4.0, 0.4.1 and 0.4.6. When a quoted command closed its pipe, TinyFugue cleared
its reader slot but left the descriptor in its `active` readiness set. A later
stale readiness bit then made it block in a pipe read. TinyFugue
[PR #124](https://github.com/ingwarsw/tinyfugue/pull/124) also clears the
`active` bit in `readers_clear()` and adds a native persistent-quote/GA
regression test. It was released as tag
[`5.2.4`](https://github.com/ingwarsw/tinyfugue/releases/tag/5.2.4)
(commit `9e8894501366012106f577fef1471e84ed429e39`). Imp
[PR #54](https://github.com/i-mud/imp/pull/54) strengthens the TF restart test
and documents the required build; acceptance used no Imp code change.

Both hosts kept the published 0.4.6 runtime unchanged (installed `imp-server`
SHA256 `3e2c8131df93ca17a9df0774dcb2faf09b5d6c8c40d83c129658c78a6647b064`
matches the release payload). TinyFugue 5.2.4 was built side by side with the
previous feature set, passed its native test, and became the normal `tf`
command. The previous binary is kept for rollback. Windows used the published
0.4.6 desktop.

| Check (one UI Look per host)                                           | NAT host | Direct host |
| ---------------------------------------------------------------------- | -------- | ----------- |
| Isolated test character identity/vitals in Windows Imp over Direct WSS | PASS     | PASS        |
| One Look: one TF response; local echo shows TF responsive              | PASS     | PASS        |
| `imp-relay` restart only: same TF process, UI recovers, no replay      | PASS     | PASS        |
| `imp-feed` restart only: same TF process, UI recovers, no replay       | PASS     | PASS        |
| Exactly one owned feed watcher and action consumer after each restart  | PASS     | PASS        |
| Gateway and Caddy untouched during the run; marker `pending=null`      | PASS     | PASS        |
| Test TF quit normally; no TF or Imp helper process remains             | PASS     | PASS        |

Same-process continuity used TF PID, start time, boot ID and executable hash.
On the NAT host the observer lost its stored fingerprint, so continuity there
rests on the TF start time predating the restarts, unchanged units and the
operator's same-terminal observation. After the feed restart `/healthz` may read
`stale` while the character is idle: the relay marks the feed stale after 10 s
without GMCP. The feed-recovery criterion was therefore one producer plus a
retained snapshot. A relay restart starts a new sequence.

The NAT host's original pairing token was no longer available to the operator.
With authorization it was rotated through the published `imp-direct-wss rotate`
helper and verified with loopback and external public verifiers. **This
supersedes the earlier restored-original NAT credential.** Rejection of the
previous token was not tested. The Direct host kept its credential, gateway and
Caddy unchanged. Windows was restored to its original Direct profile, with
exact file hashes and ACLs. The accepted 13 cache-ACL exception is unchanged.

Retained limitations, none blocking:

- TinyFugue 5.2.3 and earlier can still freeze after an action; use 5.2.4 or
  later. Imp PR #54 records this guidance and was open at acceptance time.
- Legacy recovery was accepted on constructed canonical fixtures, not on
  naturally aged installations.
- Root TLS archive preservation rests on operator success and reviewed restore
  assertions, not an independent full TLS comparison.
- Arbitrary nested-include detection, real-runtime CI and live native SSH
  connectivity remain open follow-ups.

## Slice 27 implementation — complete

### PR 1 — Expanded HUD layout (27-01)

[PR #56](https://github.com/i-mud/imp/pull/56) merged in `2de4eb6`. The
normal expanded HUD measures the full panel at 320 logical pixels wide. When
a target appears or clears, the window grows or shrinks even if saved actions
are unchanged. Chromium and isolated Windows WebView2 mock runs verified
that the target and action strip no longer overlap in the tested layouts:

| Runtime                      | Height: no target → target → cleared | Target-to-footer gap |
| ---------------------------- | ------------------------------------ | -------------------- |
| Chromium, 16px font          | 175 → 218 → 175                      | 8px                  |
| Chromium, 20px font          | 217 → 271 → 217                      | 10px                 |
| Windows WebView2, 100% scale | 183 → 230 → 183                      | 8px                  |

PR 1 passed `npm run check`, ten focused sizing/lifecycle tests, and 200
Chromium cases. All 80 paired Chromium and 25 paired Windows comparisons for
compact, attached-panel, and manager sizing matched the previous baseline.

Native checks used a disposable configuration on a private desktop at 100%
scale; higher native DPI, mixed-scale transitions, and installed-profile and
live MUD behavior were not exercised. Browser DPR is not native DPI evidence.
The resize keeps the window origin fixed: growth near the bottom of the work
area can extend below it. PR 1 fixes internal layout, not desktop placement.

### PR 2 — Contextual management and HUD navigation (27-02 and 27-03)

Manage Actions opens from the Actions palette in either display mode or
directly from the expanded footer. Manage Alerts opens from the bell panel in either mode. These
entries stay available with no saved definitions; Settings no longer links
to either manager. Close or Escape returns to the originating surface and
focuses its Manage button. Opening Actions or Alerts by keyboard focuses
Manage; opening Settings by keyboard focuses the selected Display option.
In either display mode, the top row keeps the same order: Alerts, Actions,
Settings, Close Imp. Selecting another panel shortcut switches directly.
The active shortcut gains a small × and a matching accessible label
(for example, “Close actions”). Activating it again or pressing Escape
collapses the panel and returns focus to its shortcut. An outside pointer
press dismisses a compact attached panel without taking focus.

Close Imp shows an inline confirmation in the top row without changing the
window size or the underlying panel. Focus starts on Cancel and stays within
the two confirmation controls. Cancel or Escape restores the row and focus to
Close Imp. Only Confirm closes the app from that prompt.

[PR #57](https://github.com/i-mud/imp/pull/57) merged in `488a172` and shipped in
[v0.5.0](https://github.com/i-mud/imp/releases/tag/v0.5.0). Its final
`npm run check` passed, including 226 desktop tests (57 HUD DOM tests);
64 focused tests passed across four suites.

Isolated Windows WebView2 mocks passed 340 checkpoints at 96 DPI across
both modes and themes. Across 96 exit-confirmation steps, the app made
no resize requests and the native window emitted no resize events.
Each of four deliberate Confirm activations requested exactly one close;
focus transfers were checked on the private Windows desktop. Minimum
compact width remained 280 logical pixels. At 320 logical pixels wide,
the expanded HUD measured 174 → 221 → 174 with no saved actions and
186 → 233 → 186 with overflowing actions as a target appeared and
cleared; each transition emitted one native resize event.
The [final WebView2 before/after comparison](audits/slice-27-contextual-management.png)
shows the stable shortcuts and inline exit confirmation in both layouts.

Chromium passed 11,728 assertions across 24 profiles and eight cross-layout
cases, including direct switching, settings saves, manager return and focus,
pending actions, and target transitions. All 96 inline-confirmation scenarios
preserved window size. The shortest compact fixture measured 280 × 32 at
normal font size and 348 × 32 at enlarged font size; the active × had at
least 5.2:1 contrast in the tested profiles.

PR 2's pre-release verification used disposable mocks, not the installed HUD
or a live MUD. Installed-release acceptance for PRs 1–3 is recorded below.

Earlier contextual-management evidence predates final shortcut and exit behavior:
`npm run check` passed 199 desktop tests (44 targeted, 30 new); Chromium
covered 24 paired configurations across both themes and display modes,
empty/one/16 definitions, and 16px/20px fonts. All 12 closed compact layouts
were unchanged, and Manage controls stayed in place after 2,150px of
horizontal scrolling or 641px of vertical scrolling.

Isolated Windows WebView2 mock runs recorded 40 candidate and 26 baseline
measurements. They verified the 280px compact baseline, every manager origin,
Close/Escape return, deletion of the last definition, and target transitions.
Native DPI was not established beyond 100% scale. Desktop-edge placement remains a separate
limitation: a resize does not move the window back onto the work area.

### PR 3 — Targeted visual and accessibility polish

[PR #58](https://github.com/i-mud/imp/pull/58) shipped in v0.5.1.

**27-04 — Feedback clipping.** A valid 64-character unbroken action label
overflowed both live regions. At 16px in Chromium the pending text needed
627px in a 294px expanded feedback area. Both regions now wrap at the
current width and grow to at most four lines; longer diagnostics scroll to
the final character. With 64 actions and enlarged (20px) metrics the compact
panel measured 403px against its 420px limit. No invocation, result wording,
live announcement, or native sizing logic changed.

**27-05 — Status and error contrast.** The table gives minimum WCAG normal-text
contrast over the measured black, slate (`#64758c`), and white backings. For
each sample, composite the panel over the backing in sRGB, then compute
relative luminance; do not sample antialiased glyph edges. The dark panel is
`rgb(12 18 27 / 94%)` (white limits contrast); the light panel is
`rgb(247 249 252 / 96%)` (black limits contrast).

| Affected text                    | Foreground before → after | Ratio before → after |
| -------------------------------- | ------------------------- | -------------------- |
| Dark unknown vital/target, slash | `#6e7b88` → `#7d8a97`     | 3.77 → 4.63          |
| Light error text                 | `#cf3242` → `#c42e3f`     | 4.36 → 4.79          |
| Light Connection “Saved”         | `#12855a` → `#117950`     | 4.03 → 4.71          |

The error text covers Actions, Alerts, the quick alert toggle, and Connection.
Text-only semantic colors leave vital fills and status dots unchanged. These
measurements are not a claim about arbitrary desktop composition or HDR.

**27-06 — Manager keyboard traversal.** Actions, Alerts, and Connection
replace the HUD rather than overlaying interactive controls. At a tab-order
boundary, focus can land on BODY for one step; another Tab or Shift+Tab
resumes traversal. No focus trap was added. A different loss was reproducible:
ordinary Connection saves disabled the focused Save button and left focus on
BODY after completion. Restore Save after controls re-enable, without moving
focus from another control or activating an unfocused document.

**Verification.** The full `npm run check` passed (230 desktop tests; 86
tests in the four focused suites). Six Chromium non-regression profiles
passed 2,952 assertions covering HUD sizing, switching, Manage, pending
actions, failed saves, and exit confirmation. The separate contrast run
paired 222 rendered states per revision. An installed Impeccable detector
and manual design review supplemented browser measurements.

The [before/after screenshots](audits/slice-27-feedback-and-contrast.png)
are from isolated Windows/Tauri WebView2 mocks, not browser previews. In
the enlarged light expanded HUD, a long diagnostic gave native heights of
260 → 318 → 260 at width 320 as the target appeared and cleared. In compact
mode the normal minimum remained 280 × 32; an enlarged 29-action panel
measured 344 × 405. Scrolling to the last glyph and opening/canceling exit
confirmation did not resize the window. Both monitors were at 100% scale;
enlarged font metrics are not higher or mixed native DPI.

All three managers were traversed forward and backward with empty and
populated definitions in Chromium and WebView2. Disabled controls were
skipped. Escape and both Close controls returned to the originating Manage
button. A separate process took and returned focus on a private Windows
desktop; completing a save while that process was active did not raise Imp.
No visible-desktop Alt+Tab, installed HUD, or live MUD session was used.

**Published-artifact acceptance for PRs 1–3.** The user confirmed that all 27
manual checklist items passed with published
[Imp v0.5.1](https://github.com/i-mud/imp/releases/tag/v0.5.1) on their existing
Windows installation. This covered upgrade, connection, persistence, sizing,
navigation, management, exit confirmation, feedback wrapping, and keyboard
interaction. It does not cover PR 4.

### PR 4 — Actions and Alerts cards and themed scrollbars

[PR #59](https://github.com/i-mud/imp/pull/59) merged in `1a6d259` and shipped
in [v0.5.2](https://github.com/i-mud/imp/releases/tag/v0.5.2). It addressed
the operator's additional requests after the v0.5.1 acceptance pass.

The expanded Actions footer wraps buttons across the full width below the
title and Manage. It grows to three rows, then scrolls vertically without
widening the HUD. This exposes more actions without the previous horizontal
strip; long labels still fit on one line with an ellipsis. When empty, only
the title and Manage remain. The Actions palette and Alerts panel use the
same title-left, Manage-right header in both display modes. Their lists
wrap across the full width; Manage stays in a predictable position even
when the list is empty or scrolled. Action feedback and alert save errors
sit beneath their lists.

The contextual lists, action feedback, manager saved lists, and action
command textarea use theme-matched scrollbar thumbs and tracks. The layout
and scrollbar changes do not change action dispatch, alert persistence,
window placement, shortcut behavior, or focus restoration.

**Verification.** All 72 tests passed across the focused HUD management,
HUD resizing, action invocation, and action presentation suites.

Chromium captured 100 scenarios per revision across both themes and font
sizes. The expanded footer stayed 320 CSS px wide and showed three complete
rows before scrolling, in a list 65 CSS px tall at 16px and 80 CSS px at
20px. In the candidate, keyboard traversal reached the last item in all
80 nonempty cases, the wheel exposed it in all 20 overflowing cases, and
Manage stayed reachable in all 100 cases. The
[Chromium before/after comparison](audits/slice-27-hud-cards.png)
shows the expanded footer, compact Actions palette, and expanded Alerts panel.
Eight interaction profiles preserved shortcut and Escape focus, kept
Manage available during a pending action, wrapped long feedback, and kept
the HUD size unchanged during inline exit confirmation.
With Chromium's forced-colors emulation enabled, all five contextual list
surfaces and expanded footer feedback computed `scrollbar-color: auto`.

Isolated Windows/Tauri WebView2 passed 100 layout cases at 100% scale.
At 320 logical pixels wide and normal font size, the expanded HUD's
height grew from 174 logical pixels with no actions to 201 with one row,
224 with two, and 247 with overflow and three visible rows. An appearing
target increased that last height from 247 to 294. Clearing the target
restored the height to 247. With enlarged font metrics the same
overflowing HUD measured 305 → 363 → 305, matching in both themes.
In both themes, the normal compact HUD returned to 280 × 32 after
closing an overflowing Actions or Alerts panel, and the compact width
never exceeded 560 logical pixels in the width-cap checks. These were
disposable mocks, not the installed HUD or a live MUD session. Enlarged
font metrics do not establish higher or mixed native DPI behavior.

**Published-artifact acceptance for PR 4.** The operator passed **17/17**
checks on their existing Windows installation, with no adverse observations:

- The upgrade succeeded, Settings reported v0.5.2, and the existing
  connection, actions, alerts, and preferences were retained.
- Expanded actions wrapped naturally through three visible rows, then
  scrolled vertically. Every action remained accessible, long labels did
  not widen the HUD, and removing temporary actions restored the footer height.
- The target appeared and disappeared without overlap or retained height.
- In both display modes, contextual cards showed the title on the left and
  Manage on the right, with full-width items below. Manage remained accessible
  while scrolling, and managers returned to their originating surfaces.
- Scrollbars matched both themes. Neither scrolling nor inline exit
  confirmation resized the HUD.

The separate v0.5.1 and v0.5.2 installed-release passes remain valid evidence
for unchanged behavior. The pixel measurements above come from Chromium and
isolated native runs, not the operator's checklists.

### PR 5 — Header dividers and transient success feedback

[PR #60](https://github.com/i-mud/imp/pull/60) merged in `690c7b4`.
The operator approved the final polish in the browser preview before merge.

A subtle divider using the existing theme token separates the title and Manage
row from the content in the Actions and Alerts cards in both display modes,
including the expanded Actions footer. The lists still use the full width and
the cards keep their compact spacing and native sizing behavior.

Pending action feedback stays visible until the action resolves. Successful
local handoff (`forwarded`) feedback is removed after three seconds, with a
short fade before removal. Reduced motion skips the fade, not the timeout.
Rejections and uncertain delivery (`unknown`), including their diagnostics,
do not expire. A newer invocation supersedes prior feedback, and an old
dismissal cannot clear the new message. Live announcements remain in place;
removal frees the feedback space so the HUD can shrink naturally. This changes
presentation only, not invocation, delivery, retries, or persistence.

**Automated and Chromium evidence.** All 68 focused action-invocation and
HUD-management tests passed, including expiration, overlapping lifecycles
and failure retention; `npm run check` passed. Chromium covered 80 layout
cases and 24 feedback-expiry cases, including reduced motion.

**Isolated native evidence.** Six Windows/Tauri cases at 100% scale tested
three views in each theme. Widths stayed fixed; both themes produced the
same heights. Successful feedback expired after 3,001–3,016 ms.

| View             | Width (px) | Height before → shown → expired (px) |
| ---------------- | ---------: | ------------------------------------ |
| Expanded footer  |        320 | 205 → 227 → 205                      |
| Expanded Actions |        320 | 101 → 123 → 101                      |
| Compact Actions  |        387 | 97 → 119 → 97                        |

**Installed-release operator evidence.** The final smoke test on published
[v0.5.3](https://github.com/i-mud/imp/releases/tag/v0.5.3) passed **4/4**
with no adverse observations. Imp launched and Settings displayed v0.5.3;
the Actions and Alerts dividers looked correct; successful feedback faded
and disappeared after three seconds; and the HUD returned to its original
height. This completes Slice 27 alongside the separate v0.5.1 (27/27) and
v0.5.2 (17/17) installed-release passes recorded above.

**Deferred.** The contrast pass also found misses on Manage text in some
states, light inactive option hovers, and dark Connection placeholders.
These control/hint findings are separate from status text. Freshness design
and fixed-origin desktop-edge placement remain deferred. Higher and mixed
native DPI remain unverified.

## Working end to end

Imp currently supports TinyFugue and Mudlet as MUD-client adapters. Both feed
the same client-neutral normalization and node boundary.

```text
local:

MUD <-> MUD client <-> client adapter <-> shared GMCP adapter
                                            |
                                            v
                                  same-host Imp node :8787
                                            |
                                            v
                                      Imp desktop

remote:

MUD <-> MUD client <-> client adapter <-> shared GMCP adapter
                                            |
                                            v
                                      Imp node :8787
                                       /          \
                                      /            \
                    SSH -> desktop :8789       gateway :8788
                            |                   -> TLS/WSS
                            v                       |
                       Imp desktop <---------------'
```

The desktop owns and supervises its same-host node on `127.0.0.1:8787`
independently of which node the HUD consumes. A pre-existing listener on that
producer/node port is never adopted, replaced, or killed.

Managed and External SSH use the separate consumer endpoint
`127.0.0.1:8789`, forwarding to a remote node on port `8787`. Managed mode may
adopt a healthy existing relay on `8789`; if that adopted endpoint disappears,
the supervisor can take over by starting its own SSH child once the port is
free. An unrelated listener is never killed.

Direct WSS bypasses SSH and reaches the node through the separate authenticated
gateway. The gateway authenticates before opening the upstream node connection
and exposes only desktop-facing state/action capabilities.

This separation means a local Mudlet or TinyFugue adapter can remain attached to
the desktop-owned node while the same HUD consumes a different remote node.

| Component                 | State                                                                                                                                                                             |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `packages/protocol`       | Version 2 complete: client-neutral context-bound state/actions plus transient received text and fail-closed dual decoders.                                                        |
| `services/relay`          | Loopback-only Imp node with selected-state ownership, freshness, transient text, Origin policy, and a single-flight action broker; separate authenticated gateway for remote WSS. |
| `integrations/common`     | Shared client-neutral GMCP record, normalization, and publishing layer used by supported client integrations.                                                                     |
| `integrations/tinyfugue`  | Versioned spool/feed lifecycle, exact-context selection, transient text capture, and fixed-macro trusted-action delivery.                                                         |
| `integrations/mudlet`     | Lua/profile lifecycle capture, desktop-provisioned helper, shared state publishing, and exact-context trusted-action delivery.                                                    |
| `apps/desktop` (frontend) | Compact/expanded HUD, themes, alerts, actions, and transport-independent state/action clients.                                                                                    |
| `apps/desktop` (Tauri)    | Windows-native shell with independent local-node, SSH, and optional gateway supervision plus persisted connection configuration.                                                  |

## Verification

### Automated CI coverage

`.github/workflows/ci.yml` runs on pull requests targeting `main`, pushes to
`main`, and manual dispatch. It installs the committed npm and uv dependency
state with Node 24 and the uv-managed Python pinned in
`services/relay/.python-version`, then runs the canonical project gate once:
`npm run check`.

That gate covers:

- protocol validation and the shared fixture corpus;
- frontend formatting, lint, type checks, tests, and production build;
- relay lint, strict type checks, and tests;
- shared-adapter lint, strict type checks, and tests;
- Mudlet adapter lint, strict type checks, and tests;
- TinyFugue adapter lint, strict type checks, and tests;
- deterministic fixture and trust-boundary behavior; and
- the producer-to-relay-to-subscriber loopback end-to-end test.

CI requires no Imp secrets or external infrastructure. It does not compile
the Rust crate and does not prove native or live runtime behavior.

The Linux server bundle has a separate release gate (ABI check, frozen A/B
install/upgrade/rollback acceptance with legacy-layout coverage, and a
Landlock guard denying host Python/pip to real installed flows) described in
[`releases.md`](releases.md). Fake source-boundary controls are outside that
kernel guard. Results are recorded per release run, not asserted here.

### Manual, native, and live evidence

These checks require a native platform, real processes, or operator-controlled
infrastructure and remain separate from CI:

Slice-specific evidence below records what was exercised at that milestone,
not the current HUD navigation, package version, or release procedure. In
particular, pre-Slice-16 SSH tests used local port `8787`; today's SSH consumer
port is `8789`, and the desktop-owned local node runs even in Direct mode.
Historical release mechanics are superseded by [`releases.md`](releases.md).

| Evidence                  | Status                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Windows Tauri runtime     | Verified on Windows 11: clean launch and console, close, topmost, drag, transparency, live updates, and a non-maximizable HUD. Slice 8 verified expanded/compact Settings and Actions sizing/restoration, width-preserving attached panels, originating-width management and its drag region, the bounded wrapped compact palette and icon trigger, native restart persistence, and keyboard focus paths. The final post-PR #6 polish/theme smoke re-checked theme switching, compact/expanded behavior, Settings, Manage Actions, native sizing, drag, non-maximizable behavior, keyboard/focus paths, and general polish. It did not add live MUD action-path or VPS evidence.                                                                                                                                                                                                                                                                                                                                                                                         |
| Actual OpenSSH child      | **Historical pre-Slice-16 evidence.** Verified in native managed mode for a child process already owned by the desktop: its tunnel dropped during a real VPS reboot and recovered automatically without an application restart. That run does not cover startup adoption of a pre-existing relay endpoint.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Adopted-endpoint takeover | **Historical pre-Slice-16 evidence.** Verified on Windows 11 after the flap fix. A manual SSH forward exposing the remote relay was running first; the desktop started in managed mode and reported adoption of the existing relay on `127.0.0.1:8787`, owned no SSH child, and showed no transient `local port 127.0.0.1:8787 is unavailable` while that forward remained. Terminating the manual forward made the same running app log `127.0.0.1:8787 is free again`, then `SSH tunnel starting (avatar -> 127.0.0.1:8787)` and `SSH tunnel established`: a new listener appeared on `127.0.0.1:8787`, `/healthz` was reachable, and the spawned process carried the exact managed argv (`-N -T`, `BatchMode=yes`, `ExitOnForwardFailure=yes`, `ServerAliveInterval=15`, `ServerAliveCountMax=3`, `-L 127.0.0.1:8787:127.0.0.1:8787`, `-- avatar`). No application restart was needed. `feed:"stale"` during the run was expected and unrelated. No VPS reboot was performed for this acceptance, and the spawned child's parent PID was not independently confirmed. |
| Real VPS/systemd behavior | Verified on a real VPS reboot: `Linger=yes` preserved the user manager; the feed and relay user services returned before interactive login.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Interactive TinyFugue     | The fixed-path `fwrite()` blocking behavior was measured on TinyFugue 5.1.6; the hook did not block the interactive client. Build 5.2.2-3-g4f0ff34 was then used for live play and the reboot bootstrap with no observed blocking, but that measurement was not rerun on it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Real MUD/GMCP session     | Verified from live play and a redacted capture; observed normalization covered `Char.Status` and `Char.Vitals`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| External SSH runtime      | Verified with a manual local forward, including interruption and recovery.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Relay bind                | Verified through the live restart and reboot: the VPS listener remained at `127.0.0.1:8787` only.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| Non-loopback guard        | Superseded by a permanent restriction: every non-loopback host is rejected and no override exists. Deterministic coverage is current; the old live opt-in evidence no longer describes the code.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `GET /healthz`            | Tunneled HTTP 200; observed `down`, `live`, and `stale` feed states.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Last-known safety         | Reverified live after the identity fix. Before the feed restart: `seq=3`. After it, before any fresh GMCP: `feed=down`, `producer_count=0`, `has_snapshot=true`, `seq=3` - the snapshot stayed relay-owned and the restarted feed republished nothing. Fresh material GMCP then gave `feed=live`, `producer_count=1`, `has_snapshot=true`, `seq=5`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Runtime spool and hook    | Verified after reboot: systemd recreated the private runtime spool and persistent TinyFugue hook symlink.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| TinyFugue ownership       | Verified after reboot: TinyFugue did not auto-start; it remains operator-owned and intentionally interactive.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| Identity bootstrap        | Verified live after a real reboot: the ephemeral checkpoint was gone, and the next normal login produced `Char.StatusVars` followed by a full `Char.Status` carrying `character_name`, a `0600` checkpoint, and `feed: live` with a non-null sequence.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| TinyFugue GMCP login hook | Required and verified: the operator build must expose the `GMCP_LOGIN` hook its login scripts use to negotiate GMCP and send `Char.Login`. Tested with `5.2.2-3-g4f0ff34`; a version number alone does not prove `GMCP_LOGIN` is compiled in, so the capability is the invariant.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| Outbound action path      | The Slice 7 connectionless fence procedure passed on pinned TinyFugue build `5.2.2-3-g4f0ff34` (`4f0ff34145b7c3f23e6233874d45ee102d98d9e9`). Slice 8 then live-verified native UI `look` through `RelayActionSink` -> relay -> TinyFugue -> MUD with one independently observed execution. Consumer removal rejected without execution; restoration did not replay the rejected action; one fresh action executed once. `forwarded` still proves only the fixed bridge write and flush.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| Tauri Rust crate          | Slice 12 Windows-native mirror: 39/39 Rust library tests passed without warnings, covering transport selection, connection-settings validation/canonicalization, token non-exposure, failure-safe persistence, and managed/external ownership behavior.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |

### Slice 14 Imp rename evidence

Slice 14 established Imp as a clean product and runtime identity break before
the canonical `v0.1.0` release was published after Slice 15.

- `git diff --check` and the complete `npm run check` gate passed, including 62
  protocol tests, 146 desktop tests, 120 relay tests, 89 TinyFugue integration
  tests, the relay end-to-end test, linting, type checking, and the production
  frontend build.
- The Windows native mirror compiled `imp-desktop`; all 39 Rust library tests
  passed. The release build produced `Imp_0.1.0_x64-setup.exe`.
- Fresh native acceptance verified Imp branding, version `0.1.0`, Compact as
  the fresh-install display mode, System as the fresh-install theme,
  Settings/Actions behavior, installation, launch, and normal exit.
- The VPS was cut over to the `imp-relay`, `imp-feed`, and `imp-gateway` user
  services. Live state reached the relay with `feed:"live"`, and a desktop
  outbound-action smoke test reached the MUD successfully. Obsolete VPS
  service, helper, configuration, state, and checkout identities were removed.
- GitHub repository rename and canonical Imp `v0.1.0` publication were completed
  after Slice 15; see the completed release history in [`roadmap.md`](roadmap.md).

### Slice 13 release-readiness evidence

- At Slice 13, the repository release version was `0.1.0`, checked
  deterministically across 15 version-bearing locations. Current checks include
  the later shared-adapter and Mudlet packages; tags must match `v<version>`.
- The native Settings surface reports the running Tauri application version
  rather than a separately hard-coded renderer version.
- The Windows candidate workflow built an x64 NSIS installer on GitHub Actions.
  Its PR run passed alongside the normal repository CI gate.
- That produced installer was installed and exercised on Windows independently
  of the WSL development checkout. With WSL shut down, the installed
  application launched, reported version `0.1.0`, configured Managed SSH from
  the native Connection UI, received live state, and sent an approved outbound
  action successfully.
- Candidate acceptance exposed one packaging-specific defect: the managed
  `ssh.exe` child opened a persistent console window in an installed release
  build. Windows process creation now applies `CREATE_NO_WINDOW` only to that
  managed SSH child. A subsequent local release build verified that Managed SSH
  connected without opening the extra console window, and the native Rust gate
  passed 40 library tests.
- Final-candidate acceptance exposed a second Windows lifecycle defect: after
  the desktop exited, its owned managed `ssh.exe` child could remain running as an
  orphan. Cleanup now runs on Tauri's actual `RunEvent::Exit` boundary rather
  than `ExitRequested`. A local release build verified both normal window close
  and the tray **Quit** action: in each case the exact managed SSH PID terminated
  and no matching managed `ssh.exe` remained.
- The Windows installer remains intentionally unsigned for this alpha. The
  candidate tested did not display a SmartScreen warning on that machine and
  download path, but absence of such a warning is not claimed generally.
- A tag-driven release workflow is implemented with a read-only Windows build
  job and a separate tag-only publication job. Manual dispatch produces the
  same NSIS build shape without publishing a GitHub Release.
- Final release acceptance passed on merged commit
  `de435f05b5dc92b29f1fee53c68616c6cb2b842f`. The corrected Windows candidate
  passed clean install, version reporting, Managed SSH, live state, an approved
  action, managed-child cleanup, uninstall, and reinstall with WSL shut down.
- The superseded pre-rename `v0.1.0` tag pointed to that accepted Slice 13
  commit. Release workflow run `36410287527` and SHA-256 digest
  `05ed219a57951f96e8e8de584fd1a3256840af2d1863766e0200c7e104268b79` are
  historical evidence for that superseded publication only; they are not Imp
  release identifiers.
- The final Imp `v0.1.0` publication followed Slice 15. The superseded Slice 13
  workflow run and digest above must not be used to identify that public release.

### Slice 12 native connection settings evidence

- The Windows-native Settings surface now manages External, Managed, and Direct
  transport configuration without requiring manual edits to `tunnel.json`.
- The settings-read API exposes mode, SSH target, Direct URL, and only a
  `hasPairingToken` boolean. An existing plaintext Direct pairing token is not
  returned merely to populate the form.
- Managed-mode validation now rejects an empty SSH target. Mode-specific writes
  canonicalize the file: External retains no transport-specific fields,
  Managed retains only its SSH target, and Direct retains only its WSS state
  URL and pairing token.
- Direct settings can preserve an already stored token while changing other
  Direct fields without returning that token to the renderer. Entering Direct
  from another mode requires an explicitly supplied valid token.
- Native persistence stages and replaces the configuration as one write
  boundary. Validation or persistence failure leaves the previous in-memory
  and on-disk usable configuration unchanged.
- Saved transport changes deliberately take effect only after application
  restart; Slice 12 does not introduce live supervisor/source replacement.
- Windows-native acceptance saved the existing Managed configuration through
  the UI, restarted, recovered live state, and executed an outbound `look`
  action.
- The same UI then changed Managed -> Direct using the established WSS endpoint
  and pairing credential. After restart, live state and an outbound `look`
  action passed through Direct WSS, the UI showed the Direct URL without
  revealing the stored token, and Windows had no listener on local port 8787.
- The UI then changed Direct -> Managed with SSH target `avatar`. The persisted
  file contained only `mode` and `sshTarget`, proving the Direct URL and
  pairing token were removed. After restart, managed SSH restored live state
  and outbound action delivery.
- Browser development kept the native settings boundary inert rather than
  invoking Tauri configuration commands.
- The final Slice 12 gates passed 144 desktop tests with zero Svelte
  diagnostics and 39 Windows-native Rust library tests without warnings.
  PR #13 then passed the repository `npm run check` CI gate before merge.

### Slice 10 transient-text and alert evidence

- A normal received AVATAR line traversed TinyFugue capture, the private spool,
  feed context fencing, transient publisher, relay, and a current `/state`
  subscriber with the exact selected context.
- A line actually received on a background TinyFugue echo world was visible in
  that world's history but did not reach the selected-context subscriber.
- A newly connected subscriber received none of the previous unique text
  markers (`REPLAY_COUNT=0`), confirming that received text is not retained or
  replayed.
- Windows-native alert acceptance created and edited a received-text alert,
  verified persistence, repeated identical matches, sound and notification
  delivery, case-sensitive and case-insensitive behavior, and confirmed that
  notification bodies contain the configured alert label rather than raw
  received MUD text.
- Contains mode remained literal: `*` did not match ordinary text and did match
  a received line containing a literal `*`.
- Wildcard mode was live-verified after the internal matcher optimization.
  `TS10_WILD_*_END` matched both `TS10_WILD_ABC_END` and
  `TS10_WILD__END`, proving that `*` consumes arbitrary text including zero
  characters. Prefixed and suffixed lines did not match, confirming whole-line
  anchoring.
- With `*TS10_WILD_ABC_END*`, a prefixed-and-suffixed line matched. A wildcard
  pattern containing no `*` matched only the exact whole line. A lower-case
  received line also matched an upper-case wildcard pattern when case
  sensitivity was disabled.
- Existing text definitions without `matchMode` migrate to Contains, while
  unknown modes are rejected by deterministic validation.
- Compact and expanded Bell quick lists operate on the same persisted alert
  definitions as the manager. Disabling a matching text alert through Bell
  suppressed the next matching line immediately; re-enabling it caused the
  next identical line to alert.
- The final Windows-native UI smoke verified compact and expanded Bell panels,
  synchronized quick toggles, intrinsic expanded Settings/Alerts heights with
  no large blank region, native-height restoration while switching panels, and
  compact panel dismissal behavior.
- At Slice 10, the compact Actions trigger stayed available with zero
  definitions and showed `No actions defined.`; the expanded action strip
  still disappeared when empty. Slice 27 PR 2 provides management in both
  empty states.

### Slice 8 native and live action evidence

- The Windows Tauri app launched cleanly and remained non-maximizable.
  Expanded and compact Settings and Actions sizing/restoration were exercised
  live. Compact attached panels retained the HUD width, Manage Actions retained
  its originating HUD width and remained draggable, and the compact action
  palette used bounded wrapped buttons behind its icon trigger.
- Native restart persistence passed. Create, edit, and delete changes survived
  as expected, and exact command text with intentional leading and trailing
  spaces survived a restart unchanged. Keyboard Tab, Enter, and Escape paths
  and focus restoration passed.
- A native UI `look` action traversed the real `RelayActionSink`, relay,
  TinyFugue helper, and MUD path and executed exactly once. The UI displayed
  `Forwarded to TinyFugue. Final MUD delivery is not confirmed.` The execution
  was established by separate observation; the `forwarded` result alone does
  not establish MUD receipt or execution.
- Removing the matching TinyFugue action consumer caused an action to be
  rejected and not executed. Restoring a matching consumer did not replay it.
  One new action after restoration executed exactly once. No queue, retry,
  replay, reconnect resend, or duplicate invocation was observed.
- Deterministic tests cover `unknown` result semantics and its no-retry
  wording, and manual browser mock acceptance checked that presentation. No
  live `unknown` result was deliberately manufactured.

Slice 4 live evidence:

- Named targets acquired and their health updated. Explicit `opponent_name:""`
  clearing remained supported, and a `"Fight"` -> non-`"Fight"` transition
  cleared a target when no explicit clear arrived. A target-bearing checkpoint
  survived a feed restart during confirmed `"Fight"`, continued updating, and
  cleared when combat ended.
- The operator's `received-gmcp` and `imp_capture_gmcp` hooks were both
  generic priority-1 non-fall-through GMCP hooks. They intermittently lost
  whole events: named target acquisitions reached diagnostics while the
  production checkpoint remained `target:null`. The canonical capture hook was
  changed to `-Fp2`; repeated live fights then acquired, updated, and cleared
  targets correctly. Priority 2 is the shipped, live-verified configuration,
  not the only claimed valid priority.
- After the GMCP hook remediation, repeated character relogs intermittently
  left a stale character name. Normal relogs with the final hook updated
  identity correctly, but rapid login/world transitions could still miss an
  authoritative `Char.Status.character_name` update. That defect was
  [subsequently resolved upstream](#avatar-gmcp-identity-resolution).

CI does not replace any row in this table and must not be cited as evidence for
Windows Tauri behavior, actual OpenSSH supervision, VPS/systemd behavior,
interactive TinyFugue, a real MUD/GMCP session, or the post-reboot identity
bootstrap - that last one depends on an operator-owned TinyFugue build and login
scripts the deterministic gate never executes.

## Bugs found and fixed during bootstrap

Recorded because each was caught by verification rather than by review, and
each is the kind that comes back.

1. **Stale vitals rendered as live.** The HUD derived freshness from the socket
   alone, so a relay that outlived its producer kept showing minutes-old vitals
   at full confidence - the one failure a companion HUD must not have.
   Freshness now lives in `freshnessOf()` in `apps/desktop/src/lib/hud/model.ts`
   and requires both a live socket and a live feed. Pinned by a regression test
   in `apps/desktop/test/model.test.ts`.
2. **Python 3.14-only syntax under a 3.12 floor.** The TF adapter used
   unparenthesised `except A, B:` (PEP 758) while declaring
   `requires-python = ">=3.12"`, which is a `SyntaxError` on any 3.12/3.13 VPS.
   It passed lint because the project pinned ruff's `target-version` and mypy's
   `python_version` to the local interpreter. Both overrides are gone; ruff now
   derives its floor from `requires-python`, so lint catches a recurrence.
3. **Vite watched locked Cargo executables on Windows.** The first native
   launch compiled the Rust crate but then failed with `EBUSY` while Vite tried
   to watch a generated Cargo executable. `vite.config.ts` now ignores the
   native source tree; the next native launch succeeded.
4. **The panel did not fill the `320x210` native window.** At the configured
   viewport the panel measured 226 pixels high, clipping its bottom; after
   expansion it left a transparent dead region below the content. The HUD now
   fills `100vh` and uses compact spacing. Runtime measurement is exactly
   `320x210`, with the target row ending at pixel 205.
5. **Blocking input starved the producer's event loop.** `imp-bridge` read
   its input with a synchronous `for` loop, so its WebSocket client never
   processed the relay's close frame: after a relay restart the producer socket
   stayed in `CLOSE-WAIT` and no later state was ever published. `process_lines`
   now awaits `asyncio.to_thread(stream.readline)`, leaving the event loop free
   for close, ping and timeout handling. Pinned by
   `integrations/tinyfugue/tests/test_bridge.py`.
6. **TinyFugue GMCP startup was misconfigured.** After a VPS reboot discarded
   the ephemeral checkpoint, Imp received vitals and status deltas without
   character identity. The hook was configured in `~/.tfrc`, not the startup
   file TinyFugue used, and the installed build lacked the `GMCP_LOGIN` hook
   required by the operator's scripts. Loading the hook from the active startup
   file on a build with `GMCP_LOGIN` restored identity after reboot without
   changing Imp normalization, checkpoint, or protocol behavior.
7. **Startup adoption of an existing relay was terminal.** In managed mode a
   healthy relay already listening on `127.0.0.1:8787` made
   `TunnelSupervisor::managed()` report `ExternalPortInUse` and return without
   a worker, so Imp permanently relinquished supervision. Observed live on
   Windows after a VPS reboot removed the pre-existing forward: no listener or
   Imp-owned SSH child remained, `/healthz` was unreachable, and the HUD
   stayed red until Imp itself was restarted - after which it
   spawned its own forward and recovered immediately. Adoption is now a
   monitored state: the endpoint is re-probed, never killed, and the same
   supervisor spawns its own child once the port is free. Pinned by
   `apps/desktop/src-tauri/src/tunnel.rs`. This is distinct from the earlier
   owned-child reboot recovery, which already worked.

## AVATAR GMCP identity resolution

The project owner reported the character identity reacquisition defect directly
to AVATAR's lead programmer, who later announced the fix in AVATAR's changelog.
This closes the deferred issue on upstream confirmation, not Imp live
verification.

## Known deferred issues

1. **Separate TinyFugue runtime crash.** One upstream/runtime failure printed
   `Internal error: socket.c, line 3717` followed by `resize freed string`.
   Memory pressure and OOM were ruled out. This is tracked separately from the
   Imp action UI and transport.
2. **Raw/ANSI GMCP parsing robustness.** Some captured GMCP material with raw
   ANSI/control bytes has produced `invalid_raw_json`. The correct
   capture/parsing/normalization boundary remains to be investigated.

## Completed implementation

The Slices 17–23 audit-remediation program is complete. All numbered findings
and the separately deferred broker timeout gap are remediated; the
[closure record](audits/2026-10-05-remediation-closure.md) maps landed PRs and
verification without changing the historical audit or expanding native/live
acceptance claims. The known deferred issues above are separate candidate work.

Slice 23, `actionbroker-timeout-validation`, resolves the separately deferred
ActionBroker finite-positive result-timeout validation gap, not an F01–F11
finding. Direct construction now rejects zero, negative, infinite, and NaN
timeouts with `ValueError`; finite positive values and the production 5-second
default remain accepted. Direct-broker loopback coverage verifies that a missing
consumer result still returns `unknown` with `consumer result timed out`, rejects
a late result, and releases in-flight ownership for a subsequent successful
action. Higher-level timing validation and action routing/result semantics are
unchanged. The historical audit is unchanged; program closure is recorded
separately in the closure record.

Slices 5 (`hud-ui-refinement`) and 6 (`alerts-window-polish`) are complete.
Their native Windows evidence is recorded above. Slice 6 delivered
desktop-local low-HP alerts, independent bundled sound and native notification
effects, validated persisted alert preferences, settings presentation, and a
non-maximizable native window.

Slice 7, `trusted-outbound-actions`, is complete. It is a clean protocol-v2
cutover that adds:

- an exact `(session, foreground, connection)` context to selected state;
- per-world TinyFugue normalization and a session-aware ephemeral checkpoint;
- a permanently loopback-only relay, endpoint-specific Origin rules, and a
  one-consumer/one-in-flight action broker with no retry or replay;
- a strict private context marker and fixed-macro action helper that carries
  raw commands only as data; and
- a separate desktop `ActionSink`, with a network-free mock implementation.

Deterministic verification covers the protocol and process boundaries. The
connectionless outbound procedure in `integrations/tinyfugue/README.md` was
also completed in a fresh operator process on the pinned TinyFugue build. It
live-verified exact-current delivery and helper replacement, both synchronous
generation fences, the three corrected `/eval` scope boundaries, no-retarget
quote pinning, idle relay recovery, no replay across helper loss, and prompt
reader-loss shutdown. Relay `forwarded` still means only that the fixed
TinyFugue bridge was written and flushed; that Slice 7 connectionless procedure
does not itself establish real MUD-server command execution.

Slice 8, `configurable-action-ui`, is complete. It adds validated ordered action
definitions in renderer-local plaintext storage, a same-window create/edit/delete
surface, bounded expanded and compact action controls, exact-context
`ActionSink` injection, and result wording that does not overstate `forwarded`.
At most 64 definitions are retained. Saved definitions are reusable templates,
not queued or retained dispatched-action history, and do not change the Slice 7
no-retry/no-replay transport.

The canonical automated gate, manual browser mock acceptance, Windows-native
acceptance, and live real-MUD action-UI acceptance passed. The live run
independently observed exact-once execution for an approved `look`, rejection
without execution when the matching consumer was absent, no replay when it
returned, and exact-once execution for a fresh action. Live `unknown` behavior
was not manufactured or claimed.

Slice 9, `managed-tunnel-takeover`, is complete. Managed mode no longer treats
an already-running relay endpoint as a terminal outcome: it adopts and monitors
that endpoint, never signals it, and spawns its own supervised SSH child once
the endpoint is gone and the port is free. A port held by anything else is
reported unavailable and left alone. Rust checks cover classification, adoption,
takeover, refusal, shutdown while monitoring, a slow adopted endpoint, a
segmented stale health response, and shutdown during a stalled health read.

A first Windows-native run exposed a diagnostic flap while the adopted endpoint
was healthy: the health read reused the connect probe's 500 ms window, so an
endpoint answering at SSH-forward latency intermittently read as a foreign
listener. A watch cycle now classifies the port once and applies a single
transition, and the health read has its own longer deadline.

Windows-native acceptance was then re-run after that fix and passed: a manual
SSH forward exposing the remote Imp relay was adopted with no transient
conflict logged, and terminating that forward made the same running app take
the forward over with its own supervised `ssh` child - established, listening,
and serving `/healthz` - without a restart. That acceptance involved no VPS
reboot; the reboot was the earlier event that exposed the original defect, and
the child's parent PID was not independently confirmed.

### Post-Slice 9 desktop polish and theming - complete

The HUD now has refined compact and expanded presentations, shared UI styling
cleanup, Lucide icon controls, improved light-theme contrast, and Dark, Light,
and System themes. Theme preference is persisted locally; System mode follows
live OS-theme changes. The action strip is measured at runtime, Settings uses
its current sizing, and panel/focus behavior was tightened for accessibility.

HUD content remains full opacity while live, stale, down, reconnecting, or
offline. The status indicator remains the authority for freshness; retained
last-known values do not become actionable when the context is cleared.

Browser and deterministic checks passed, followed by a Windows-native smoke of
theme switching; compact/expanded behavior; Settings; Manage Actions; native
sizing; drag; non-maximizable behavior; keyboard/focus paths; and general
polish. That smoke did not deliberately manufacture a stale/down transport
failure, re-test the live MUD action path, or verify new VPS behavior.

Slice 10, `configurable-notification-triggers`, is complete. It generalizes the
original low-health alert into persisted configurable vital and received-text
alerts, adds transient selected-context received-text delivery without retained
HUD state, and provides bounded Contains and whole-line Wildcard matching with
independent case sensitivity. Only `*` is special in Wildcard mode; there is no
regular-expression engine or capture behavior.

Windows-native acceptance covered creation/editing/persistence, sound and
notification effects, configured-label-only notification bodies, optimized
wildcard behavior, quick enable/disable through Bell surfaces, compact and
expanded alert presentation, intrinsic Settings/Alerts sizing, and the
zero-definition compact Actions/Alerts affordances. Alerts remain local
presentation behavior and do not dispatch outbound commands.

Slice 11, `authenticated-wss-transport`, is complete. It adds a separate
loopback `imp-gateway`, pairing-token authentication before relay access,
native Direct-WSS desktop configuration, and runtime selection between Direct
WSS and the existing SSH modes. The relay remains permanently loopback-only
and unchanged in role; the gateway exposes only state and action capabilities.

Deterministic verification covers malformed, binary, wrong-token and timed-out
authentication; pre-auth relay isolation; Origin and endpoint rejection;
loopback listener/upstream restrictions; state/text semantics; action
round-trips; relay loss; and no automatic action retry.

Live Windows acceptance used a publicly trusted TLS endpoint and verified
Direct WSS with no local `8787` listener, live state changes, a real `look`
action, automatic recovery after a gateway interruption, and switching the
same desktop back to managed SSH without changing relay or feed configuration.
A separate live workstation WSS probe verified that an incorrect pairing token
was rejected with close code `1008` and exposed no state. Relay, feed, and
gateway user services were left enabled for boot. Relay/feed reboot survival
was previously live-verified; gateway reboot survival has not yet been
separately observed after enabling it.

Certificate renewal infrastructure was configured for the live endpoint, but
an actual renewal has not yet occurred and is not claimed as verified.

Slice 12, `native-connection-settings`, is complete. External SSH, Managed
SSH, and authenticated Direct WSS can be configured through native Settings.
Direct pairing-token reads remain write-only from the renderer's perspective:
an existing plaintext token is not returned merely to populate the form.
Windows-native acceptance exercised Managed -> Direct -> Managed using the UI,
with live state and an approved outbound action after each restart.

Slice 13, `first-release-readiness`, is complete as release-engineering work.
It established the MIT license, changelog/version contract, Windows x64 NSIS
build, tag-driven GitHub release workflow, native version display, installation
documentation, and clean Windows artifact acceptance. The original `v0.1.0`
tag/prerelease produced during that work was later intentionally withdrawn
during the product rename; it is not the current final release tag.

Slice 14, `imp-rename`, is complete. TinyScry was renamed to Imp — Interactive
MUD Peripheral — across product identity, repository/package names, Python
commands, protocol/context markers, native identifier, configuration/state
paths, services, documentation, and release artifact naming. The live VPS and
Windows desktop were smoke-tested under the renamed identity.

Slice 15, `server-install-bootstrap`, is complete. It introduced the versioned
Linux x86_64 server archive containing the relay and TinyFugue wheels, exact
locked `websockets` wheel, TinyFugue hook, user-systemd units, installer, and
internal checksum manifest. Later pre-`v0.4.0` bundles added the shared
`imp-adapter` wheel. An adjacent SHA-256 file protects the complete archive.

At Slice 15, the installer created a private CPython 3.12 virtual environment
from the bundle without network dependency resolution, used versioned releases
behind `~/.local/share/imp/current`, installed the stable action-consumer helper
and TinyFugue hook, enabled relay/feed only, and left Direct WSS opt-in. Failed
activation restored the previous runtime, integration files, helper link,
TinyFugue startup file, service enablement, and prior running-service state.
The [Slice 25 packaging cutover](#slice-25---connection-oriented-server-installation)
replaced wheel/venv installation with the self-contained frozen runtime in
`v0.4.0`.

The reusable bundle acceptance passed on the target VPS environment for outer
and internal integrity, clean install, idempotent reinstall, package versions,
permissions, TinyFugue startup insertion, tamper rejection, final-path console
script interpreters, and complete failed-activation rollback. CI and the
release workflow build and test that server artifact; releases publish its
archive and checksum alongside the Windows installer.

Production live acceptance also passed using the exact accepted server archive.
`~/.local/share/imp/current` selected the versioned `0.1.0` runtime; relay,
feed, and the already-configured gateway ran from that runtime; the stable
action-helper link resolved into it; and fresh TinyFugue GMCP reached the
packaged feed and relay. The private selected-context marker was mode `0600`,
the packaged action consumer registered for the current TinyFugue context, the
Windows desktop recovered current HUD state over Managed SSH, and an approved
`look` action reached the MUD.

The cutover also verified fail-closed behavior across a feed restart while
TinyFugue remained connected. The restarted feed did not retain the previous
selected-action context. A fresh TinyFugue world-selection event re-established
the context marker and action consumer before actions were accepted again.

The descriptive `server-install-bootstrap` milestone tag records the completed
slice independently of the canonical `v0.1.0` release.

Slice 16, `mudlet-local-integration`, is complete.

The desktop now owns a packaged same-host Imp node independently of the HUD's
selected consumer transport. The existing Python relay is bundled as an onedir
`imp-node` sidecar, and the same executable/runtime can run either the relay or
the authenticated gateway.

The loopback roles are intentionally separate:

```text
127.0.0.1:8787  same-host producer node for Mudlet/TinyFugue adapters
127.0.0.1:8788  optional authenticated gateway for producer-side WSS
127.0.0.1:8789  SSH consumer endpoint for Managed/External desktop transport
```

The local node is supervised in every desktop connection mode. It no longer
adopts an existing relay-shaped endpoint: any pre-existing listener on `8787`
is left untouched and reported unavailable. This prevents an old/manual SSH
forward from being mistaken for the same-host producer node. Managed SSH may
still adopt a valid existing relay on `8789`, where remote consumption is the
intended role.

Local TinyFugue acceptance used the real TinyFugue integration, local
`imp-feed`, and the desktop-owned node. Injected GMCP produced live HUD state
and trusted actions sent through the local node reached TinyFugue's pinned send
path.

Local Mudlet acceptance covered real GMCP state, profile switching, foreground
ownership, Alt-Tab behavior, and trusted actions. Exactly one selected Mudlet
profile remained the producer, and a real `look` command sent through Imp
reached Mudlet and the MUD.

Remote Mudlet transport was live-verified over both supported paths. For SSH, a
reverse OpenSSH tunnel exposed the Windows local node on VPS loopback; a remote
client read Tesla's retained state and sent a trusted `look` that returned
`forwarded` and reached the MUD. For authenticated WSS, the VPS gateway was
temporarily stopped and its loopback `8788` replaced by a reverse tunnel to the
Windows desktop-owned gateway. Existing Caddy TLS termination then exposed that
gateway through the established public endpoint. Public `/healthz` succeeded,
`/ingest` remained `404`, authenticated WSS returned Tesla's exact state/context,
and a real `look` traversed WSS -> gateway -> local relay -> Mudlet -> MUD. The
temporary reverse tunnel was removed afterwards and the normal VPS
`imp-gateway.service` was restored and verified healthy.

The desktop transport separation was then live-verified on Windows with Mudlet
left connected while the HUD was switched to Managed SSH. `imp-node.exe`
continued to own `127.0.0.1:8787`, while the desktop-owned `ssh.exe` separately
owned `127.0.0.1:8789` with:

```text
-L 127.0.0.1:8789:127.0.0.1:8787
```

The local and remote `/healthz` responses carried different retained sequence
numbers, proving they were distinct nodes. The HUD consumed the VPS node through
`8789`, and trusted `look` delivery to the remote TinyFugue/MUD path still
worked.

The first reconnect in that final remote TinyFugue acceptance left the HUD
without authoritative character identity or vitals, while trusted actions
still worked. A second reconnect restored the name and vitals. This was the
[identity defect later resolved upstream](#avatar-gmcp-identity-resolution),
not a transport failure.

Mudlet release distribution is also complete. The release workflow builds
`Imp.mpackage` before the Windows job, downloads it into the desktop Mudlet
resources, and requires it when building the frozen desktop helper. On launch,
the installed desktop provisions both its versioned copy and the stable
user-facing path:

```text
%LOCALAPPDATA%\Imp\mudlet\Imp.mpackage
```

The user installs that small package once per Mudlet profile through Mudlet's
package manager; the shared native helper/runtime remains desktop-managed. Imp
does not modify Mudlet profiles automatically.

The temporary desktop-side WSS credential used for acceptance was removed after
testing and `remote-access.json` returned to disabled state.

### Slice 17 - Input boundary correctness

Slice 17, `input-boundary-correctness`, is complete. It remediates F01, F06, and
F07 from the [historical repository audit](audits/2026-10-03-full-repository-audit.md)
without changing the protocol or extending the observed AVATAR mappings.

Shared GMCP records permit at most 32 nested payload containers. JSON recursion
failures at the shared and client-envelope boundaries are ordinary rejections.
Mapped vitals must be integers in `0..1_000_000_000`; opponent percentages must
be finite numbers in `0..100`. Invalid conversions and out-of-range numbers
reject the whole record rather than being clamped.

The normalizer stages identity, vitals, target, combat position, and checkpoint
provenance before committing any accumulator. Rejection leaves both exposed
state and unpublished buffered fields untouched; later valid records cannot
reveal changes from the rejected record.

The Python protocol decoder range-checks integers without converting them to
float and applies finiteness checks only to floats. Oversized integers follow
the existing invalid-frame policy close (`1008`), not an internal-error close.
Shared fixtures protect the unchanged contract in both Python and TypeScript.

Relay stale-feed and gateway authentication durations must be finite and
positive in config objects and runtime constructors. CLI arguments and the
gateway timeout environment setting reject infinities, NaN, zero, and negatives.

Focused adapter/client, protocol/server, and duration regressions passed.
The complete `npm run check` gate also passed.
Loopback smoke runs exercised the real TinyFugue feed and Mudlet JSONL bridge,
publisher, relay, and subscriber: hostile nesting and numeric input were
rejected, later valid input continued, and prior vitals/target remained intact.
Actual relay/gateway CLI invocations rejected invalid durations with exit `2`
and no traceback. This is Python-runtime evidence, not new native-client or
live-MUD acceptance.

### Slice 18 - Freshness correctness

Slice 18, `freshness-correctness`, is complete. It remediates F02 without new
wire messages, heartbeat infrastructure, or transport abstractions.

The shared normalizer distinguishes valid mapped canonical-state observation
from ignored/rejected input. TinyFugue and Mudlet publish accepted observations
through their existing selected-context fences, including identical identity,
vital, and target values. Empty/unmapped records, unknown packages, transient
text, rejected records, buffered pre-identity vitals, and combat-position history
alone do not refresh freshness; a position transition that clears an existing
target remains a canonical-state observation.

The relay refreshes the stale window on matching-context publication. Identical
state retains the existing snapshot, timestamp, and sequence without a duplicate
subscriber snapshot. Selections still emit snapshots and invalidate freshness;
reconnect reasserts only the retained selection, not an observation. Publication
attempts one send on the ready transport; an unavailable or failed transport
drops observation evidence while retaining canonical values for recovery. Only
a new authoritative observation after recovery may restore live. Identical
observations do not invalidate transient-text delivery on the selected
connection. Status transitions remain independent. Action authorization and
transient/action no-replay semantics are unchanged.

TinyFugue selection authority is generation-ordered rather than arrival-ordered.
Within a session, foreground generations never decrease, including null
selections. Equal generations preserve the known world while allowing
reassertion or a newer connection; selections cannot revive an older cached
world connection. A new session resets ordering history.

Regression coverage includes shared observation classification, TinyFugue
foreground/background and connection-generation boundaries, actual spool
retired-inode interleaving, clock-controlled adapter/publisher/relay outages,
an in-flight observation interrupted by transport replacement, and transient
text during an identical observation send. Relay sequence/retention/stale
restoration, subscriber status recovery without duplicate snapshots, and
vital-alert baseline retention with exactly one threshold-crossing alert are
also covered.

Disposable local runtime smoke exercised a real TinyFugue spool/feed and a
Mudlet decoded-input runtime, shared publisher, real relay, subscriber, and HTTP
health observation. With a 0.3-second stale window, repeated identical vitals
kept each feed live over 0.6 seconds with `producer_count=1`, `seq=2`, and only
the original selection/changed-state snapshots. Unknown, text, rejected, and
wrong-context traffic subsequently allowed staleness; an unchanged valid status
observation restored live; silence became stale normally. All components and
temporary spool/runtime directories were cleaned up. This is Python-runtime
evidence, not new native-client, live-MUD, or notification-delivery acceptance.

Follow-up local loopback smoke used a 0.15-second stale window. Twenty identical
observations over 0.7 seconds kept both adapters live without changing the
retained sequence/timestamp or duplicating subscriber snapshots. During
0.32-second relay outages, unchanged and changed values were retained, recovered
selections remained stale, and a new unchanged observation restored live without
another snapshot. Actual retired-inode interleaving delivered an older Alpha
selection after a newer Beta selection; Beta remained authoritative and Alpha
observations could not refresh it. Negative traffic, transient text, and silence
did not refresh the feed. Disposable components and temporary files were
cleaned up.

Focused common-adapter, TinyFugue, Mudlet, relay, and alert tests passed.
The full `npm run check` gate passed, including both protocol decoders/corpus,
desktop tests and production build, Python lint/format/strict typing, adapter
and relay tests, documentation/version checks, and loopback end-to-end delivery.
`git diff --check` also passed.

### Slice 19 - Subscriber isolation

Slice 19, `subscriber-isolation`, remediates F03 from the
[historical repository audit](audits/2026-10-03-full-repository-audit.md).
`RelayServer` owns one writer and a FIFO limited to 16 encoded frames per
subscriber, plus at most one in-flight frame. Broadcast enqueues without waiting
for peer sends. Overflow or a 5-second send deadline removes only that peer and
aborts its transport; disconnect/shutdown cancel and await its writer.

Startup is atomically queued as `hello`, retained `snapshot` if present, then
current `status`; live snapshots/status/text follow in emission order.
Delivery buffers are transient, not a second retained-state model. `RelayState`
and Slice 18 snapshot/sequence/timestamp/freshness semantics are unchanged.
Text remains context-bound, nonretained, nonreplayed, and non-freshness-bearing.
Slow gateway state upstreams follow the ordinary subscriber retirement policy;
delivery is not guaranteed to peers that cannot keep up.

A disposable baseline probe using actual WebSockets stalled relay and healthy
subscriber at sequence 132, with only 3,833 of 20,000 producer sends completed.
Aborting only the non-reading socket let both reach 20,001. After isolation,
the post-test loopback smoke completed all 20,000 publications in 5.474 seconds;
relay and healthy subscriber reached sequence 20,001 without manual slow-peer
removal. Actual transport backpressure was observed at sequence 86, with
32,807 transport write-buffer bytes and two queued frames. Slow-peer overflow
retirement was observed after producer send 105, at 0.511 seconds; maximum
observed FIFO depth was exactly 16.

While that peer was still blocked and registered, the healthy subscriber
received watchdog staleness within 0.369 seconds and transient text within
0.0006 seconds. A new subscriber received the ordered retained-state handshake
without replaying that text. Cleanup left zero registered subscribers and zero
pending tasks. This is disposable local Python/WebSocket runtime evidence,
not deployment, release, live-MUD, or native-client acceptance.

A separate actual-socket probe stopped publishing once a send was blocked.
The send deadline retired that peer 4.996 seconds later with only three frames
queued; the healthy subscriber still received `live -> stale`. Cleanup again
left zero pending tasks.

Six added regressions cover actual TCP pressure with two ordered healthy peers,
exact queue capacity/overflow, blocked startup, watchdog/text isolation,
send deadline, pending-delivery disconnect, writer failure/cancellation,
shutdown overlapping retirement, and a real authenticated gateway proxy under
remote-client backpressure. The 174-test relay suite, Python lint/format/strict
typing, 64 TypeScript protocol tests, cross-component E2E, documentation checks,
and `git diff --check origin/main` passed.
The full `npm run check` gate also passed, including desktop/adapter/client
tests and the frontend production build.

The gateway backpressure regression allows buffered frames to drain after
upstream retirement and requires a normal remote stream close. Its 5-second
receive guard detects inactivity, not a total drain-time contract.

### Slice 20 - Diagnostic hardening

Slice 20, `diagnostic-hardening`, remediates F04/F11 from the
[historical repository audit](audits/2026-10-03-full-repository-audit.md);
that audit remains immutable.

A baseline DEBUG loopback probe exposed both accepted and rejected disposable
credentials through `websockets.server` and `websockets.client`. Independent
review found that the initial parent-level suppression could be bypassed by
explicit DEBUG descendants and could weaken stricter caller configuration.

Relay/gateway listeners and both gateway upstream paths now explicitly supply
the Imp-owned `imp_relay.websocket` logger. It has an INFO floor and preserves
the highest existing Imp/application/root and dependency parent/server/client
severity threshold, including restrictions established by earlier startup.
Global dependency loggers are untouched. Application DEBUG and permitted
connection lifecycle INFO remain available; no token fragments, redaction
framework, or authentication changes were introduced.

Logging regressions exercise explicit server/client DEBUG under every supported
application level, with a NOTSET capture handler that can observe propagated
DEBUG even under root CRITICAL. Actual WebSockets cover successful auth,
wrong-token rejection, malformed JSON, wrong auth shape, binary auth, closure
during auth, and an auth-shaped payload traversing the action upstream client.
Additional regressions cover WARNING/ERROR/CRITICAL caller restrictions, both
components alone, changing root level between component starts, restarts, and
unrelated consumer DEBUG remaining visible. Credentials, serialized auth frames,
and their hex representations are absent from Imp-owned connection diagnostics.

Before correction, the added uncensored review regressions had 35 failures and
one pass. The final 42 logging cases, 34 gateway tests, and 217 relay tests
passed. Post-review CLI probes explicitly enabled both dependency descendants
at DEBUG and repeated the full authentication/upstream matrix without leaking
credentials or auth/close payloads. The rebuilt Linux frozen sidecar repeated
that matrix successfully; F11 package identity remained `0.2.4`.

Relay hello now reads `importlib.metadata.version("imp-relay")`, without an
override or fallback. Existing release automation updates the relay's
`pyproject.toml` and lockfiles. uv installs editable metadata for source runs;
server wheels carry installed metadata; PyInstaller explicitly copies it into
the frozen sidecar. Wire compatibility remains `protocol: 2`.

Normal uv CLI, disposable wheel-installed CLI, and Linux frozen-sidecar probes
all observed hello version `0.2.4`, independently matched against package
metadata. All three DEBUG gateway smokes delivered hello/status after valid
auth, rejected an invalid credential with `1008`, and excluded both credentials
and auth payloads from captured stdout/stderr while retaining startup/connection
diagnostics. Server-bundle build/install acceptance also passed and now checks
the actual hello against installed metadata and bundle `VERSION`.

The full `npm run check` gate, separate protocol/E2E checks, and
`git diff --check origin/main` passed, including documentation/version checks,
all frontend/adapter/client tests, strict typing, and the production build.

This is local diagnostic/package-runtime evidence, not deployment, release,
live-MUD, or native-client acceptance. Other audit findings remain out of scope.

### Slice 21 - Native runtime ownership

Slice 21, `native-runtime-ownership`, addresses F05 from the immutable
[historical audit](audits/2026-10-03-full-repository-audit.md). Disposable
baseline Rust launchers reproduced the leak on Linux and Windows: after
SIGKILL/TerminateProcess killed the launcher, its frozen node still answered
`/healthz`. These were production spawn-primitive probes, not Tauri crash tests.

The desktop now initializes one runtime owner before creating supervisors.
Node and optional gateway retain bundled sidecar resolution and argv. Owned
Managed SSH intentionally adds `-S none` and `ForkAfterAuthentication=no`, so
the target client neither shares a master nor backgrounds after authentication.
Existing ports, auth, filtering, relay routes, package identity, Slice 20 logging,
and reconnect/adoption decisions are unchanged. External/adopted listeners,
masters, and services never enter ownership.

Windows uses an unnamed, non-inheritable kill-on-close Job Object. Children
enter the job atomically through `PROC_THREAD_ATTRIBUTE_JOB_LIST` at process
creation; there is no suspended-but-unassigned gap. Normal descendants inherit
membership without breakaway permission. Setup/creation failures fail closed.
Linux/macOS source builds use an independent guardian and lifetime pipe to
clean up private child process groups; that is not a non-escapable kernel tree
container. Platform limits are recorded in the
[runtime card](architecture/processes/managed-runtime.md).

Independent-review remediation reproduced three real OpenSSH failures before
changing policy: a synchronous 1 MiB LocalCommand blocked on the lost null
stdout despite a bound listener; an owned ControlPersist master and usable
forward survived owner death; and persistent target SSH through ProxyJump lost
its proxy/forward while the desktop harness remained alive. These are observed
stock-configuration failures, not hypothetical malicious-child cases.

The narrowed spawn API restores null Managed SSH stdout without logging it.
Node/gateway stdout and stderr remain piped; all children inherit cwd/environment
and use null stdin (the sidecars do not read their former unused input pipe).
Linux 10.2 and Windows 9.5 OpenSSH effective-config probes verified that
`-S none` removes ControlPath and the separate fork override resolves to `no`,
even with configured ControlMaster auto/yes and ControlPersist yes. Explicit
Master/Persist overrides proved redundant and were removed.

An additional authenticated probe showed that the generated ProxyJump client
does not inherit the target's options: a persistently configured jump master
survived owner death, although the target and forward did not. The approved
scope requires foreground jump/proxy configuration rather than rewriting SSH
connection logic. Independently persistent nested clients are explicitly
outside the supported Unix contract; the
[runtime card](architecture/processes/managed-runtime.md#desktop-tunnel-boundary)
gives the required jump-alias settings.

Initial Slice 21 Windows 11 acceptance used the actual release desktop with only a
disposable config identifier changed. Its node and gateway answered their real
health endpoints. Abrupt TerminateProcess killed both, and a separate Managed
case killed the actual system SSH child as well. The SSH peer intentionally
stalled before authentication: no live tunnel, VPS, credentials, or MUD were
used. Exact spawn PIDs, retained process handles, and desktop parent lineage
established ownership; no executable-name or port scavenging was used.

The same native run crashed node/gateway/SSH individually and observed
supervisor replacements, exercised real normal window close, and relaunched
without stale `8787`/`8788` listeners. An external frozen node with the same
executable remained healthy throughout. All three desktop cases completed
within the 15-second acceptance bound. Measured totals were approximately
2.1–2.3 seconds including health probes, not raw kernel termination latency.

Initial Windows validation passed 67 library tests and seven integration
cases, including private-job flags/handle inheritance, invalid-job startup
with a runnable positive control, abrupt death of two owned trees with
grandchildren, external safety, normal shutdown/relaunch, actual child crash,
failed executable startup, argument preservation, and an enclosing/nested job.
The `runtime-acceptance` tests are enabled in both Windows Build and release
native validation. Real window acceptance remains a separate procedure in
[`development.md`](development.md).

Initial Linux validation passed 66 library tests and four ownership integration cases;
the two ignored entries are subprocess dispatchers, not skipped acceptance
scenarios. A separate production-primitive smoke launched the actual frozen
node, gateway, and system OpenSSH with a local pre-authentication stalled peer.
SIGKILL of each owning harness stopped its recorded runtime and guardian within
the ten-second bound (observed 2.6–14.1 ms including observation/probes).
Normal node/gateway shutdown and same-port relaunch passed; an external frozen
node stayed healthy. The disposable observer reaped exact orphaned guardian
PIDs, rather than relying on WSL PID 1 as a fixture reaper. Linux Clippy passed
without warnings.
Additional Linux probes killed the guardian itself and observed the direct
runtime child die via `PDEATHSIG`, with owner wait surfacing failure. A separate
owned runtime deliberately forked a `setsid()` descendant: the owned root and
guardian died after desktop-harness SIGKILL, but that escaped descendant stayed
alive. Its exact fixture PID was then terminated and reaped. This demonstrates,
rather than merely infers, the source-build containment limitation.

The Unix ownership module type-checked for `aarch64-apple-darwin` against the
existing libc dependency. This checks Darwin API/cfg availability only: it is
not a full Tauri/macOS build or native runtime acceptance.

The Windows native sidecar/helper builds and NSIS packaging passed; the
installer was not installed or published. `npm run check` passed, including
frontend/adapter/client/relay/protocol checks and the production frontend build.
Windows Clippy passed with three existing unnecessary-cast warnings in
`topmost.rs`; strict `-D warnings` remains blocked by those untouched warnings.

Remediation revalidation:

- Linux default Rust: 65 passing library tests plus the ignored helper
  dispatcher. Ownership feature: the same library suite and eight passing
  integration cases (one additional dispatcher). Windows default Rust:
  66 passing library tests; feature: 66 library plus nine integration cases.
- Exact binary stdout/stderr capture and null-stdin EOF passed on both hosts;
  a synchronous 1 MiB null-stdout writer completed without a reader/logger.
  Disposable subprocess probes also verified inherited cwd/environment.
- The intentionally uncontained launcher failed its death assertion on Linux
  and Windows; unwind guards then stopped the exact root/grandchild fixtures.
  Linux's deliberate `setsid()` survivor was similarly observed before cleanup.
  Linux pidfd/subreaper observation reaps exact adopted fixture identities.
- The actual frozen Linux node/gateway passed hard death, normal shutdown,
  same-port relaunch, external safety, and direct-child guardian-death checks.
  The authenticated SSH fixture passed target/client LocalCommand readiness,
  both foreground proxy paths, normal/abrupt cleanup, and relaunch. A separately
  persistent external master kept its forward and unchanged socket/config.
- Windows 11 release desktop acceptance was rerun with the disposable
  identifier: Local/Managed hard death, real normal close, all runtime
  crash/replacements, external frozen-node survival, and port release passed.
  Normal cases took approximately 2.06–2.39 seconds including HTTP probes.
  `-InjectFailureAfterSpawn` exited 1 as intended after Managed replacements,
  only after reporting all retained fixture handles exited.
- Native frozen-node/Mudlet-helper builds and production/disposable-identifier
  NSIS builds passed without installing or publishing an installer.
- Darwin production/test cfg and Unix fixture cleanup paths type-checked for
  `aarch64-apple-darwin`; shared SSH policy is platform-independent source.
  No native macOS execution or full Tauri/macOS build was performed.

Final targeted-review remediation:

- Windows cwd-shadowing was reproduced before changes: baseline Rust `Command`
  selected installed OpenSSH 9.5; the owned spawn selected the benign cwd
  sentinel. Executable resolution now follows Rust 1.98.1 before atomic
  creation and supplies a non-null application image. Production-path parity
  checks cover PATH/application/system precedence, implicit cwd exclusion,
  explicit relative/absolute paths, extensions, Unicode/spaces, and long paths.
- Observer handshake failure was reproduced on Linux and Windows: setup timed
  out while the uncontained grandchild remained alive. Exact identities now
  enter cleanup ownership before fallible setup. The regression still observes
  the timeout, then confirms death before independent safety cleanup and
  listener release; both uncontained generations have cleanup guards.
- Windows default Rust passed 66 library tests. Ownership-feature validation
  passed 66 library, ten ownership, and three executable-resolution integration
  tests; two parity dispatchers are intentionally ignored outside subprocesses.
  Linux passed 65 library and nine ownership integration tests, with its helper
  dispatchers ignored outside subprocesses. Platform containment, binary stdio,
  negative-boundary cleanup, and external-process survival remain covered.
- The authenticated Linux SSH/proxy fixture and actual frozen node/gateway
  lifecycle passed again. Darwin production, harness, and observer test cfg
  typechecking passed; no native macOS execution is claimed.
- Final Windows release desktop acceptance passed Local and Managed hard death,
  normal window close, runtime replacements, relaunch/port release, and external
  frozen-node survival. Retained SSH handles identified installed
  `C:\Windows\System32\OpenSSH\ssh.exe`; both foreground options remained present.
  The original 15-second startup timeout did not recur. Failure injection exited
  1 after reporting cleanup success for all exact fixture handles.
- Final formatting, convention Clippy, desktop TypeScript tests, diff whitespace
  checks, and `npm run check` passed. Windows Clippy still reports the three
  existing untouched `topmost.rs` cast warnings.

This evidence does not establish native macOS runtime or Linux/macOS desktop
release acceptance. A descendant that deliberately changes Unix group/session,
a stopped/failed Unix guardian, and independently broker-created Windows
processes are not claimed by the containment contract. Other audit findings were
outside Slice 21's scope and were remediated in their respective slices; no
deployment or release was performed by that slice.

### Slice 22 - Client-neutral UI and docs polish

Slice 22, `client-neutral-ui-docs`, remediates F08, F09, and F10 from the
immutable [historical audit](audits/2026-10-03-full-repository-audit.md):

- Shared action forwarding, missing-context, unavailable-consumer, and
  relay-unavailable guidance no longer imply TinyFugue-only support. Connection
  help still names Mudlet and TinyFugue as supported local-client examples.
- Display, Theme, Connection mode, Alert trigger, and Text match mode use
  labelled native radios in named groups. Segmented styling and selected states
  remain intact, with an inset visible keyboard-focus outline. Connection
  choices remain disabled while saving.
- Keyboard display changes retain Settings and restore selection focus after
  the compact/expanded remount. Pointer display changes still dismiss Settings.
  At Slice 22, the other Settings/Actions navigation and Escape handlers were unchanged.
- The TinyFugue acceptance guide uses async `createRuntimeClients()` and its
  returned `actionSink`, preserving the current exact-context consumer route,
  fixed-macro bridge, and no-retry/no-replay contract.

Browser acceptance exercised all five groups with Tab and arrow keys, checked
single-group Tab stops, selected/focused state, connection wrapping and saving
guards, and Escape restoration in Settings, Alerts, and Actions. Screenshots
were inspected for expanded Settings at 320x227, compact attached Settings,
320-wide Connection/Alerts dialogs, and client-neutral offline/action feedback.
No unexpected wrapping or clipping was observed on those surfaces.

At Slice 22, the Node-only Vitest stack had no DOM/keyboard test library. Focused
regressions checked rendered native-radio labels, grouping, and checked
attributes; real Chromium keyboard/interaction assertions supplement them.
The documented factory was executed in the relay-mode browser and returned a
`RelayActionSink`; an unavailable endpoint returned `unknown`, not a fabricated
successful action. No live MUD/VPS or new Windows-native acceptance is claimed.

Validation passed: 15 focused frontend tests, all 152 desktop tests, desktop
TypeScript/Svelte checks with no warnings, the frontend production build, all
101 TinyFugue tests, formatting/lint/docs/version checks,
`git diff --check origin/main`, and the complete `npm run check` gate.

### Slice 24 - Direct WSS provisioning

Slice 24 is complete. The installed-bundle `imp-direct-wss setup|rotate|status`
CLI, stable installer link, Direct WSS onboarding text, and operator
documentation shipped and completed published-artifact live acceptance.
Initial local validation: 79 focused provisioning/gateway tests passed, and
the rebuilt server bundle passed its acceptance script. The latter exercises
the installed CLI through a PTY with real relay/gateway processes and a
stateful fake user-systemd manager: setup, idempotence, active/inactive rotation,
credential retention across distinct releases, read-only status, and rollback.
It does not establish real user-systemd acceptance.
The full `npm run check` gate also passed: 64 protocol, 152 desktop, 271 relay,
31 shared-adapter, 32 Mudlet, and 101 TinyFugue tests, strict typing/lint/docs
checks, cross-component roundtrip, and the production frontend build.

The Direct connection dialog was inspected in a browser at desktop and narrow
viewport widths. The documented bounded verifier passed against a disposable
locally trusted TLS edge with real relay/gateway processes, including old-token
rejection and privileged-route 404s without sending an action. Neither check
establishes Windows-native persistence, public-CA TLS, or public deployment.

#### Published-artifact live acceptance

Overall result: **PASS WITH LIMITATIONS**. The actual published `v0.3.2`
artifacts were accepted; final desktop and server versions were both `0.3.2`.
No branch, CI, synthetic-version, or locally rebuilt artifact substituted for
either release artifact. Verified SHA-256 values:

- `Imp_0.3.2_x64-setup.exe`:
  `4e9879983373329eaff0d3d83efb89ad50ccd84df50ea3e70da56f6299df3030`
- `imp-server-0.3.2-linux-x86_64.tar.gz`:
  `bf1f5252976adf275658c32f188ee362a3838d383cc5f0cecf292086583f7a57`

The Windows installer's **Start Imp** path opened the HUD and kept it running,
with no new desktop crash event and no recurrence of
`STATUS_STACK_OVERFLOW / 0xC00000FD`. Mudlet's bundled source
`%LOCALAPPDATA%\Imp\mudlet-bundle\` and writable destination
`%LOCALAPPDATA%\Imp\mudlet\` were distinct. The destination's `current.txt`
contained the relative pointer **versions/0.3.2**; that version directory contained
`imp-mudlet-helper.exe`, `Imp.mpackage`, and `imp-mudlet-runtime\`, with
`Imp.mpackage` also at the writable root. No new `v0.3.2` staging debris
remained. Historical `.staging-0.3.1-*` directories remain intentionally
preserved as crash evidence, not automatic-cleanup scope.

The published server bundle upgraded the real VPS while preserving the active
Direct credential and parked original credential until final cleanup. The
released public verifier passed valid-token authentication, missing/wrong-token
rejection, privileged HTTP/WebSocket route isolation, and health policy with
TLS validation enabled and no bypass. Public routing remained gateway-backed,
not relay-backed. The released desktop paired through Direct WSS and received
character identity and vitals/state.

Exactly three authorized `look` actions were delivered successfully, each
exactly once: after initial pairing, after active rotation and re-pairing, and
after final reinstall verification. No additional MUD actions were sent.

- **Active rotation:** succeeded, preserved enabled/active gateway state, and
  disconnected the existing desktop session. The new token authenticated;
  the preceding token was rejected on both `/state` and `/action`. Desktop
  re-pairing succeeded.
- **Stopped rotation:** with the gateway enabled but intentionally inactive,
  succeeded without activation or changing enablement. After explicit start,
  the newest token authenticated and the preceding token was rejected.
- **Exact-release Windows reinstall:** preserved Direct desktop settings
  byte-for-byte and reconnected automatically without re-pairing. Mudlet
  provisioning remained correct, recursion did not recur, and server Direct
  configuration was unchanged.

Final VPS relay, feed, and gateway services were enabled and active. Only
loopback `127.0.0.1:8787` (relay) and `127.0.0.1:8788` (gateway) listened on
the checked Imp ports; there was no `8789` listener or public Imp relay
listener. Relay health showed a live feed, one producer, and a snapshot.
Gateway health and path/unit policy were supported, with digest-only config,
`0600` file mode, and `0700` private-directory mode. Windows had one desktop
running in Direct mode and a local `imp-node` owning `127.0.0.1:8787`.

Bounded acceptance-window service-journal inspection found zero
warning-or-higher entries and zero standalone token-shaped message matches.
This is not a whole-host secrecy audit. Only after all final checks passed,
`~/imp-acceptance/parked-gateway.env` was deleted; absence was verified and the
active credential remained unchanged.

#### Non-blocking limitations

- The Windows build workflow's installed-first-launch gate on clean PR/push
  runners caught issues during remediation. The release workflow still builds
  its NSIS installer without itself executing
  `scripts/test-installed-first-launch.ps1`. The exact published `v0.3.2`
  installer passed live acceptance, so this is not a Slice 24 blocker.
  [Release installed-first-launch validation](roadmap.md#release-installed-first-launch-validation)
  remains open candidate work.
- The first verifier attempt after active rotation returned a generic failure
  whose cause was not established. A diagnostic rerun passed all unchanged
  checks; the same released verifier later passed final-token acceptance and
  previous-token rejection. This is not evidence of a Direct WSS correctness
  failure or a Slice 24 blocker.
  [Public verifier failure diagnostics](roadmap.md#public-verifier-failure-diagnostics)
  remains a low-priority open follow-up, without token or secret logging.

### Slice 25 - Connection-oriented server installation

The installer released in `v0.4.0` supports `--connection ssh|direct|none`,
conservative fresh-install prompting, preservation on ordinary upgrades, and a
narrow Debian/Ubuntu Caddy path for Direct WSS. The dedicated edge has root-owned
configuration, exact-byte ownership checks, and a pending state-restoration
record. DNS and trusted HTTPS route rejection precede the terminal-only
`imp-direct-wss setup --public-url` handoff. Existing credentials are preserved
without claiming a new authenticated public verification.

Direct also supports explicit home/router NAT with `--behind-nat`: exactly one
global IPv4 A, no AAAA, and an operator-configured TCP 443 forward. Caddy disables
HTTP-01 but retains TLS-ALPN-01. Readiness, provisioning, and the async manual
verifier dial only `127.0.0.1:443` while retaining public TLS/SNI/Host identity;
hairpin is unnecessary. Schema 3 now records the raw-target policy for both
topologies. The full `{http.request.orig_uri}` CEL allowlist forwards only
literal `/state`, `/action`, or `/healthz`, optionally followed by literal `?`
query, not normalized `.path`. The unchanged gateway independently rejects
noncanonical targets and queries; no authentication bypass was observed.
Installer migration selection is narrowed: explicit Direct may migrate eligible
legacy state even when the incoming gateway is disabled and inactive; no-option
and `none` only attempt implicit migration if the original gateway was enabled
or active. `--no-start` uses that incoming snapshot without changing existing
user-service behavior. With both flags false, formerly Direct, now SSH upgrades
leave the retained legacy edge unqueried and unchanged, with no root/sudo required
for it. `none` preserves selection rather than persisting a transport transition
or disabling Direct, so Direct-to-`none` uses the same predicate. Existing
credentials never implicitly provision, rotate, or enable Direct. Exact ownership
checks still limit migration to version-1 direct/version-2 NAT state, refusing
pending transactions, wrong UID, or config/unit drift. Connection, hostname, NAT, credentials,
certificate data, and service state are preserved. Existing commit/rollback
snapshots restore old files/state on handled failure and retain the journal
when restoration is incomplete.

Former-Direct selection acceptance passed for v1 direct and v2 NAT: explicit SSH
disabled the gateway and retained edge, then no-option, `none`, and `--no-start`
upgrades succeeded with sudo unavailable and no edge-helper invocation.
Enabled/active, enabled/inactive, and disabled/active incoming gateways still
selected implicit migration; explicit Direct selected inactive legacy state
without credential or enablement changes. `--no-start` preserved the incoming
user-service state while migrating eligible owned policy.

Historical local validation during development passed (artifact labels and test
counts below belong to those runs, not to a fresh verification of `v0.4.0`):

- Focused Direct edge, provisioning, gateway, and manual-verifier tests: 313 passed.
- `npm run check`: 64 protocol, 152 desktop, 505 relay, 31 shared-adapter,
  32 Mudlet, and 101 TinyFugue tests; lint, strict typing, documentation/version
  checks, cross-component roundtrip, and production frontend build passed.
- Installed-bundle acceptance against a disposable development-labelled
  `0.3.2+slice25.round2` bundle passed, including the connection-mode
  matrix, interactive prompts, upgrade preservation, owned/operator edge
  boundaries, negative-route readiness, failure rollback, and the existing
  real relay/gateway provisioning fixtures.
- Pre-live blocker regressions send actual INT/TERM/HUP to installer subprocesses
  after runtime/TinyFugue and connection mutations, and after child token handoff
  before parent success bookkeeping. The latter retains credential/runtime while
  closing/restoring the public edge. Real provisioner signals after digest
  replacement restore setup/rotation config and gateway state without token
  output; handler restoration and deferred signals inside verification exceptions
  are also covered.
- Failed first/second stock masks return to an absent, directly retryable baseline,
  preserving pre-existing masks. The preparation journal supports rollback before
  package work, including retry after systemd cache-reload failure; package failures
  retain protective masks. FIFO inspection rejects the non-regular file without
  blocking.
- Round 2 closes the controlling PTY after an owned SSH transition: HUP exits
  129 and filesystem, TinyFugue, gateway, relay/feed, and edge restoration
  completes despite dead-terminal diagnostic writes. An injected restore-copy
  failure preserves its backup while independent restoration continues.
- Native TERM immediately after preparation-journal, Caddyfile, and unit-file
  publication leaves no foreign orphan and permits normal retry. The journal
  is written and directory-synced before generated files are published.
- Real process-group TERM followed by TERM/HUP during a real rollback subprocess
  preserves the prior credential and active/enabled state; user-systemd children
  run in separate sessions. Guard-entry interruption and native interruption
  during original-handler restoration restore all handlers and the signal mask.
- The public-verification failure was reproduced as intermittent synchronous
  TLS/WebSocket opening stalls, also outside the provisioner. Public provisioning
  verification now uses the existing asyncio client with the same security
  floor, TLS validation, proxy refusal, redirect refusal, and timeouts. The exact
  previously failing setup case passed 30 independent runs; a representative
  neighboring-test order passed five runs of 46 cases, without failure.
- Final pre-live fixes port the documented manual verifier to the same asyncio
  public connection policy. Local trusted-TLS tests cover valid protocol-v2
  state, wrong/missing/optional previous credentials on state and action,
  forbidden HTTP/WebSocket routes, both health policies, untrusted/mismatched
  certificates, redirects, proxy bypass, and bounded hello failure. Five
  independent repeat runs completed 80 full verifier flows without failure.
- SSH commit-return INT/TERM/HUP regressions preserve disabled/inactive gateway
  and edge state with unchanged credentials; pre-commit restoration is unchanged.
  Native TERM immediately after journal or Caddyfile staging creation cleans
  unique staging files, leaves the listener off, and permits ordinary retry
  without touching unrelated temporary files.
- Pre-NAT final-pass focused provisioning/edge/gateway/manual-verifier tests:
  348 passed. Current-source development bundle `0.3.2+slice25.final` build,
  installer connection acceptance, and installed-bundle acceptance passed.
- The final-pass `npm run check` passed: protocol 64, desktop 152, relay 540,
  shared adapter 31, Mudlet 32, and TinyFugue 101 tests; lint, format, typing,
  docs/version checks, cross-component end-to-end, and production frontend build
  passed. Svelte reported zero errors and warnings.
- NAT focused provisioning/edge/gateway/config/manual-verifier suite: 504 passed
  before one added endpoint assertion;
  Direct-edge suite: 145 passed. Three independent positive-matrix runs completed
  96 full async verifier flows across direct and loopback modes without failure.
- Current-source `0.3.2+slice25.nat` build, installer connection acceptance, and
  installed-bundle acceptance passed. NAT variants cover publication/retry,
  pre/post-commit signals, protected reconciliation startup/query, closed PTY,
  possible handoff retention, and no-option/none credential/edge preservation.
- NAT `npm run check` passed: protocol 64, desktop 152, relay 671, shared adapter
  31, Mudlet 32, and TinyFugue 101; lint, format, typing, docs/version, end-to-end,
  and production frontend build passed, with zero Svelte errors/warnings.
- Disposable official Caddy 2.6.2 HTTPS and WebSocket-upgrade route matrices
  passed for both generated topology templates in
  `services/relay/tests/test_caddy_routes.py`. A recording-upstream request
  ledger and unique response marker distinguish Caddy `404` from upstream
  `404`; status alone is not route-source proof. Literal routes and intentional
  query variants reach upstream, while normalized/encoded alternatives do not.
  This fixture uses local test certificates: it proves neither public-CA
  issuance nor authenticated WSS frame/runtime behavior.
- Raw-policy/migration focused tests: 397 passed, including the actual-Caddy
  route-source matrix. The current-source development bundle
  `0.3.2+dev.rawedge.20261010` passed the ABI gate and mandatory distinct frozen
  A/B release acceptance, including legacy migration, failed activation rollback,
  Direct/NAT orchestration, and existing signal/ownership/reconciliation checks.
  Installed process trees denied 32 host Python/pip targets under Landlock.
  The container's unavailable user manager was explicitly skipped; a separate
  WSL2 isolated native user-systemd run passed with the final artifact.
- Raw-policy `npm run check` passed: protocol 64, desktop 152, relay 967,
  shared adapter 31, Mudlet 32, TinyFugue 101; lint/format/types, docs/version,
  end-to-end and production frontend build passed, with zero Svelte errors/warnings.
- Former-Direct focused edge/provisioning/gateway/verifier suites: 736 passed,
  including the actual Caddy 2.6.2 matrix. Development artifact
  `0.3.2+dev.formerdirect.20261010` passed the ABI gate, full installer connection
  acceptance, standalone installed-bundle acceptance, and mandatory distinct
  frozen A/B release acceptance with legacy migration and activation rollback.
  Installed flows denied host Python/pip under Landlock; a separate isolated
  native user-systemd frozen-runtime smoke passed on WSL2. `npm run check` passed:
  protocol 64, desktop 152, relay 967, shared adapter 31, Mudlet 32, TinyFugue 101,
  plus lint/format/types, docs/version, E2E, and the production frontend build.

These interruption checks cover the named local subprocess/PTY boundaries with
fake service state, not generic crash/power-loss atomicity. Filesystem and
system-service restoration remain best-effort when those operations fail.

The automatic-edge installer acceptance uses deterministic DNS, privilege, apt,
TLS, and system-service boundaries. It proves orchestration, not real package
maintainer scripts, ACME issuance, or root Caddy service behavior. The separate
actual-Caddy fixture above proves raw-target routing only. Local trusted TLS,
including a cached certificate, is not a fresh external port-forward reachability
check. No desktop Connection UI was changed.

Packaging cutover (released in `v0.4.0`): the server bundle contains one
PyInstaller onedir runtime, `<bundle>/bin/imp-server` with
`<bundle>/bin/imp-server-runtime/`, selected through multicall roles and
hardlinked role aliases. The target server needs no Python installation to
install, run, or recover; the source developer toolchain still requires
Python 3.12 and `uv`. TinyFugue
remains operator-installed. The manual public verifier now lives in the
package as `imp_relay.public_verifier` (`imp-server public-verify`) with its
security semantics unchanged, and the edge helper as `imp_relay.direct_edge`.
Legacy venv releases are left in place and restored on rollback. Installed-bundle
acceptance passed with `python`, `python3`, and `python3.12` rejected on the
target PATH, including legacy-layout upgrade and failed-upgrade restoration.
Local WSL2 native user-systemd acceptance also passed under isolated unit names
and ports: frozen relay/feed/gateway processes delivered state and the frozen
action consumer received a trusted action. This isolated run is not live Caddy,
sudo, or router/public-CA evidence.

The initial user-reported live NAT VM succeeded with the self-contained
installation and no host Python 3.12, Caddy 2.6.2 TLS-ALPN issuance of a publicly
trusted certificate, and external authenticated WSS. That run stopped at the
normalized-`.path` edge defect. The schema-3 raw-target correction and exact-owned
v2-to-v3 NAT migration, raw-route checks, authentication checks, and desktop live
state/action acceptance subsequently passed. At that intermediate stage,
feed/relay restart failed to recover the still-running TinyFugue selection; a
TF relogin was only a workaround. The later passing restart acceptance below
supersedes that failure.

The correction released in `v0.4.0` adds one TF-owned, reload-safe `imp-feed-watch`
quote job and a private per-incarnation readiness marker. The feed clears old
raw spools under lock but preserves normalized checkpoint values. Readiness
does not restore authority: live TF reasserts its actual foreground or null
selection, and matching cached state returns stale until fresh GMCP. The
checkpoint remains ephemeral.

Actual offline TinyFugue against a fake MUD passed:

- feed and relay restart with the same TF PID and MUD socket, stable identity
  and vitals restored stale, then live after fresh GMCP;
- foreground switching during feed downtime selected the current world rather
  than the old one, and null/disconnect during downtime recovered null;
- two hook reloads left one actual watcher and did not launch extra action
  helpers; session and connection counters survived;
- no action or transient-text replay, and rejection of an old-context action.

The development bundle `0.3.2+dev.tfrecovery.20261015083058.1d2957` passed its
ABI gate, standalone installed-bundle acceptance, and mandatory distinct frozen
A/B release acceptance. These exercised real isolated user-systemd flows without
skips and denied host Python/pip execution under Landlock. Its native watcher
also emitted readiness and exited on pipe loss with `XDG_RUNTIME_DIR` unset.
`npm run check` passed: protocol 64, desktop 152, relay 786 passed/184 skipped,
shared adapter 31, Mudlet 32, TinyFugue 112, plus lint/types, docs/version, E2E,
and production frontend build. The retained native TF restart regression passed.

Live NAT acceptance passed using development-labelled artifacts built during
Slice 25. The NAT run covered migration, route isolation, authenticated WSS,
TinyFugue GMCP, desktop Direct, a real service restart that recovered the
still-connected TinyFugue selection without a reconnect, and an idempotent second
install with credentials, ownership, certificate and ACME storage unchanged. The
connection generation was not captured immediately before the final restart, so
"no reconnect" rests on the operator's report; session and generation matched.
Old-hook TinyFugue sessions need one `/load ~/.config/imp/capture.tf` after
installation. A host reboot discards the ephemeral checkpoint. Do not reboot
without operator approval.

The published `v0.4.0` Linux bundle and Windows installer then passed a smoke on
the same NAT host as a normal upgrade. Credential, edge-ownership, Caddyfile and
edge-unit hashes and Caddy storage metadata were unchanged through the upgrade, a
Caddy restart and a second install. A fresh TinyFugue session, desktop Direct
state, external authentication, and a relay/feed/gateway restart all passed; the
restart kept the same TinyFugue process, session and context, with one action
consumer and one feed watcher. The final action-consumer singleton and pipe-loss
fixes were therefore exercised on published artifacts, not only in native
TinyFugue and packaging checks.

Clean directly-addressed acceptance ran on a VPS whose public IPv4 is assigned to
its interface, after its earlier Imp and Caddy installation was removed and its
DNS was an A record only. The published `v0.4.0` bundle failed its DNS preflight
there and wrongly offered the NAT prompt, because `ip -j address show scope
global` emitted an empty address entry that `_local_addresses()` could not read.
Nothing was installed. [PR #45](https://github.com/i-mud/imp/pull/45) skips
entries without an address, with a regression test that fails on the old code,
and shipped as `v0.4.1`.

The published `v0.4.1` bundle then passed on that host without a NAT question:
edge marker `behind_nat` false and schema 3, Caddy from the Ubuntu repositories,
a valid Let's Encrypt certificate for the hostname, and 404 for `/st%61te`, a
dot-segment form of `/state`, `/%2e/state`, `/ingest`, `/action-consumer` and
`/unknown`.
External authentication passed with previous-token rejection after rotation. A
real TinyFugue session and the desktop showed character, vitals and green status
on fresh GMCP. The same TinyFugue process and context survived a
relay/feed/gateway restart, with one consumer and one watcher observed for
three seconds. The desktop recovered after that restart, a Caddy restart and a
second install, and credential, edge-ownership, Caddyfile and edge-unit hashes
were unchanged.

Evidence limits: this run paired the published `0.4.0` Windows desktop with the
`0.4.1` server; the `0.4.1` installer was not tested. Caddy certificate-storage
comparisons covered paths, owners, modes and sizes, not modification times.
Desktop status after each restart is the operator's observation.

Published artifact SHA-256:

- `imp-server-0.4.0-linux-x86_64.tar.gz`:
  `2226a7f9a8a835a84c6f1a92a8ceff5337c3ed60199488cde541ad17e67d4db5`
- `Imp_0.4.0_x64-setup.exe`:
  `2157e580960b942b3431e4b0e7b38cc13a98e89fcf8d4d00c80a03432bc3ebf5`
- `imp-server-0.4.1-linux-x86_64.tar.gz`:
  `20cef1102a10237321a41f9e2323dc9a91d40cc6518468fe9e1cc6385fb66f8e`

For future candidate work, see [`roadmap.md`](roadmap.md).
