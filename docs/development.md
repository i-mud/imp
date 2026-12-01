# Development

Start with [development setup](../CONTRIBUTING.md#development-setup) for
prerequisites and dependencies. See the [platform and build boundary](architecture/boundaries/platform-and-build.md)
for the reasoning behind the platform split.

## The two loops

**Frontend loop** - `npm run dev`. Browser at <http://localhost:1420>, mock
source, hot reload, no Rust, no relay. This is where nearly all HUD work
happens. The mock exercises the real protocol decoder, so behaviour you see
here is behaviour the relay path will produce.

**Native loop** - `npm run tauri:dev`. Only needed when changing window
behaviour: always-on-top, transparency, dragging, capabilities, or Rust code.
Requires the platform toolchain.

## Canonical checkout and Windows-native mirror

The canonical checkout is `~/src/imp` inside WSL2. Everything except the
native Tauri build runs there.

For native Windows builds, **do not build through `\\wsl$`**. Cargo on the 9P
filesystem is dramatically slower and file watching is unreliable. The native
Windows tree at `C:\src\imp-native` is a disposable execution mirror, not
a Git checkout or source of truth. Make all source edits in WSL2; never edit
the mirror.

Use `npm run native:sync` in WSL2 for a one-shot mirror refresh. It copies the
canonical tree to the Windows tree while excluding Git metadata, dependency and
build directories, local environment files, and private-key material.

For active native development, run `npm run native:watch` in WSL2. It performs
an initial synchronization, then refreshes the mirror after source changes.
Run `npm ci` and `npm run tauri:dev` from the Windows mirror, where Cargo,
WebView2, and file watching stay on the native filesystem. The mirror needs no
Git or GitHub authentication.

### Windows prerequisites

Tauri 2 requires Rust with the MSVC host, the Microsoft C++ toolchain and
Windows SDK, and the WebView2 runtime. Windows 11 normally includes WebView2.

Install the missing Rust toolchain from PowerShell:

```powershell
winget install --id Rustlang.Rustup --exact --source winget `
  --accept-source-agreements --accept-package-agreements --silent
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
rustup default stable
rustup target add x86_64-pc-windows-msvc
```

If the C++ workload or WebView2 is absent, install it from an Administrator
PowerShell:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact `
  --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Microsoft.EdgeWebView2Runtime --exact
```

Do not enable `core.autocrlf`; `.editorconfig` pins LF endings.

## Linux native builds

Requires root once:

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev \
  libayatana-appindicator3-dev build-essential curl file
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Under WSL2 the window renders through WSLg.

## Type-checking the Rust crate without a local toolchain

Useful when Rust is not installed, or to confirm the crate compiles on Linux
from a machine that cannot install system packages:

```bash
docker run --rm -v "$PWD":/w -w /w/apps/desktop/src-tauri rust:1-bookworm bash -lc '
  apt-get update -qq &&
  apt-get install -y -qq libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev \
    libayatana-appindicator3-dev &&
  cargo check'
```

This is a verification aid only. Shipping binaries are always built natively on
the target OS.

## Adding a package

1. Create the directory under `packages/` or `apps/` with a `package.json`.
2. `npm install` from the root - npm workspaces picks it up from the existing
   `workspaces` globs.
3. Give it `typecheck` and `test` scripts; the root `npm run typecheck` /
   `npm run test` fan out with `--if-present`.

For a Python project: add a `pyproject.toml` with the `hatchling` backend and a
`[dependency-groups] dev` list, then invoke it as
`uv run --project <dir> <command>`. Add root npm scripts so contributors have
one entry point.

## Working on the protocol

A protocol change touches both decoders and the fixture corpus in the same
commit. The chain is in
[`architecture/objects/game-state.md`](architecture/objects/game-state.md) and
the procedure is at the end of
[`../packages/protocol/SPEC.md`](../packages/protocol/SPEC.md).

Prefer adding a fixture over a language-specific unit test: a fixture
constrains both implementations at once.

## Working on the relay

`services/relay/src/imp_relay/state.py` is transport-free and takes its
clock by injection. Test feed-status rules against it directly rather than
standing up a server - `test_server.py` is for wire behaviour only.

Run it on an ephemeral port while developing so a stale process does not
silently shadow your changes:

```bash
npm run relay -- --port 0
```

## Debugging the HUD over the tunnel

In one workstation terminal, forward a separate loopback port to the VPS node.
Replace `imp-vps` with your SSH host alias and leave the forward running:

```bash
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:8790:127.0.0.1:8787 imp-vps
```

From the checkout in a second terminal:

```bash
VITE_IMP_SOURCE=relay VITE_IMP_RELAY_URL=ws://127.0.0.1:8790/state npm run dev
```

Use a free local port such as `8790`, not `8787`, which the desktop-owned local
node uses. `VITE_IMP_RELAY_URL` sets the browser relay state URL; the matching
action URL is derived from it.

If the HUD shows no data, run
`curl --fail --silent --show-error http://127.0.0.1:8790/healthz` on the
workstation. Check `producer_count` and `has_snapshot`; `feed: "stale"` can
mean an attached but idle producer. HTTP reachability, snapshot availability,
and feed liveness are separate signals; see
[`architecture/processes/connection-lifecycle.md`](architecture/processes/connection-lifecycle.md).

## Native runtime ownership checks

On a host with the native prerequisites and bundled resources:

```bash
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --features runtime-acceptance
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --check
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets --features runtime-acceptance
```

The feature builds an isolated subprocess fixture, not another shipped runtime.
Windows CI runs it without terminating the runner's controlling process tree.
The tests exercise the production ownership implementation, abrupt parent
death, descendants, multiple children, external safety, failed startup, and
normal exit/restart. Windows additionally checks atomic job assignment and
nested-job behavior.
Fixture guards retain exact Windows handles, Linux pidfds, or a connected
fixture self-exit channel on other Unix hosts. Windows/Linux identities enter
cleanup ownership before remaining metadata reads or handshake validation;
connected Unix channels are registered before their response is checked.
Guards observe survival/death before cleanup and clean through assertion
unwinding without replacing the original failure. An uncontained launcher and
a deliberately withheld handshake prove the failure/cleanup paths on Windows
and Linux; the Linux `setsid()` negative control records the group boundary.
Windows executable-resolution tests compare production spawns with Rust
`Command`, including cwd shadowing, PATH precedence, explicit paths, and
Unicode/space names. Recheck this parity when updating the Rust toolchain.

For real Windows desktop acceptance, sync the mirror and build its sidecars
using the normal Windows Build workflow prerequisites. Build the production
desktop with a disposable application identifier, then run the acceptance
script from the mirror:

```powershell
$config = Join-Path $env:TEMP ('imp-ownership-' + [guid]::NewGuid() + '.json')
try {
  '{"identifier":"dev.imud.imp.ownership-acceptance"}' | Set-Content -Encoding ascii $config
  npm run tauri --workspace @imp/desktop -- build --bundles nsis --config $config
  if ($LASTEXITCODE) { throw 'Native build failed' }
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-native-ownership.ps1
  if ($LASTEXITCODE) { throw 'Native ownership acceptance failed' }
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-native-ownership.ps1 -InjectFailureAfterSpawn
  if ($LASTEXITCODE -eq 0) { throw 'Injected acceptance failure was not reported' }
} finally {
  Remove-Item $config
}
```

Do not run this against the normal application identifier. The script refuses
occupied runtime ports and an existing acceptance configuration, creates only
disposable settings, and retains exact spawned process handles. It checks real
node/gateway health, hard desktop termination, normal window close, child
crash/restart, relaunch, and survival of an external copy of the same sidecar.
Its Managed SSH case uses a local banner-stalling TCP peer: it exercises the
real system SSH spawn and partial startup, not an authenticated VPS forward.
No installer is installed and no MUD, credential, or remote service is used.

`-InjectFailureAfterSpawn` intentionally exits nonzero after discovering Managed
SSH replacements. Require `Injected failure cleanup passed: all exact fixture
handles exited.` before accepting that negative run. The original failure is
reported only after all retained desktop/runtime/external fixture handles have
been stopped, waited, and checked.

The ownership script runs the build-tree executable, whose resources sit beside
it in the Cargo release output, so it does not exercise the installed layout. Windows CI
additionally installs the built NSIS artifact into the default per-user
`%LOCALAPPDATA%\Imp` directory and runs
`scripts/test-installed-first-launch.ps1`. It requires the installed desktop to
stay alive and to provision `%LOCALAPPDATA%\Imp\mudlet\versions\<version>`,
including the helper, runtime, and `Imp.mpackage`, from the separately
installed `mudlet-bundle` resource.

With `-CheckConnectionUi`, the harness drives the **installed production
executable**. It requests a private WebView2 data folder and a loopback-only
debugger through the child process environment. [Elevated WebView2 hosts can
ignore those overrides](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/security#for-an-elevated-host-app-use-appropriate-override-flags).
On a disposable GitHub-hosted Windows runner, the harness can compare that
launch with the same executable using temporary `imp-desktop.exe`-specific
machine policies. It checks the listener owner before attaching and removes
its policy values on exit. Never enable debugging in the shipped binary.

The UI phases exercise first use, deferral and relaunch, Local, both forms
of External (explicit and legacy), Managed, Direct, invalid-file recovery,
and the distinction between the running connection and edits saved for the
next launch. Direct credential checks use synthetic tokens and reserved
endpoints. The default phases require the desktop-owned node on 8787 and
refuse occupied 8787–8789 except for the suite's isolated relay fixtures.
Except for the Managed diagnostic, each phase boots a fresh page after enabling
the CDP Network domain to observe the WebSockets the HUD opens and closes.

Live switching is exercised without restarting the installed process:
`deferred` connects first setup to Local, `local` switches to External,
`direct` replaces the token and then the endpoint and removes the credential
to Local, and `code`/`code-restart` connect pasted codes. Each must reload onto
only the new route's sockets, close the old consumer, keep the same desktop
process and the single desktop node, and show matching running and saved
summaries. An equivalent Managed save keeps the page and its consumer. A
definitive port conflict during a route change resumes only the previous
route on the same page. `switch` starts a production relay on 8789 as the
player's own tunnel and two synthetic MUD clients that publish
distinguishable characters with one shared context: it
refuses Save and connect while an action is held (writing nothing), switches
Local to External and back, sends an action to each route once, keeps theme,
layout, a saved action and alert, and checks that the external relay is
still running afterwards. The Managed diagnostic additionally reloads the page
during a held check and requires checks and saves to stay blocked until that
check retires. `managed-round-trip` uses two isolated system OpenSSH servers
and distinct relay contexts to verify authenticated Managed A-to-B activation
and exact-context action delivery, plus transitions through Local, Direct
and External. The isolated checks do not establish WAN reachability or live
MUD game data.

Direct connection codes have their own phases. `code` pastes a synthetic code
(outer whitespace and CRLF included) on a Local desktop through the real
clipboard and a real Ctrl+V on the focused field. The text reaches the
clipboard through stdin only, and only on a disposable GitHub-hosted runner (or
with `IMP_DISPOSABLE_PLAYTEST=1`); it is cleared afterwards. The installed gate
pastes a declared subset (unsupported version, oversized before trimming,
decoded newline, plus a constructed embedded newline) because NUL cannot
round-trip the Windows Unicode clipboard; the controlled browser pastes all
fixtures. Each must focus the field, leave no field text, preview or native
save, and not echo the code; a new invalid code after a valid one must do the
same. The manual
fallback must start blank; then the code is previewed and saved. The harness
relaunches for `code-restart`: saved route is Direct, blank-token retention,
replacement by a second code, and removal after confirmation. Codes use
`tests/fixtures/direct-connection-codes.json` and reserved loopback endpoints
that nothing contacts.

The controlled-Chromium counterpart runs the same flow against the Vite
development page with simulated native commands and a synthetic paste event
(a simulated user-initiated paste), so it proves renderer
behavior only, never installed or remote behavior. It starts and removes its
own dev server (refusing an occupied 1420) and a throwaway browser profile:

```bash
CHROME=/path/to/chromium node scripts/run-browser-connection.mjs browser-direct "$PWD/browser-direct-evidence"
```

`browser-managed` runs the existing Managed diagnostic the same way. Screenshots
(`browser-direct-*.png`, `installed-code-*.png` in CI's
`$RUNNER_TEMP/imp-connection-ui`) show only the masked field, the endpoint
preview, and synthetic data.

The installed desktop runs under the real application identifier from
`tauri.conf.json`, so it would load that identifier's settings (Direct URL and
pairing token, SSH target) and WebView data. The script therefore requires a
genuinely fresh Windows profile: it refuses an existing `%LOCALAPPDATA%\Imp`,
an existing `%APPDATA%\<identifier>` or `%LOCALAPPDATA%\<identifier>`, or a
running Imp desktop, and never deletes that state. Run it only on a CI runner or
a disposable Windows user, never on a profile with real Imp settings.

For authenticated SSH acceptance on Linux, build the frozen desktop node and
the feature harness, then run:

```bash
cargo build --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --features runtime-acceptance --bin runtime-ownership-harness
uv run --locked --project services/relay python scripts/test-managed-ssh.py apps/desktop/src-tauri/target/debug/runtime-ownership-harness
```

This requires the installed OpenSSH server (`sshd`), usable server prerequisites,
and free loopback port `8787`. It launches its own local server with disposable
keys/config/known-hosts and the actual frozen node; no system service or operator
SSH configuration is changed. It exercises synchronous 1 MiB LocalCommand
completion, effective config under persistent defaults, authenticated
ProxyCommand/ProxyJump with explicitly foreground jump aliases, normal/abrupt
cleanup, relaunch, and an independently persistent external master/forward.
Its observer retains pidfds only for its own descendant tree, including
adopted daemonized fixtures, and cleans/waits them before propagating failure.

The Linux run includes structured Managed SSH coverage with the same system
OpenSSH client and isolated server. The native Windows counterpart uses a
disposable Linux container. In the native Windows mirror, build the same
harness with the Windows toolchain, then run with native Windows Python via
the locked relay environment:

```powershell
uv run --locked --project services/relay python scripts/test-structured-ssh.py container apps/desktop/src-tauri/target/debug/runtime-ownership-harness.exe
```

This requires Windows system `ssh.exe` and `ssh-keygen.exe` and Docker in
Linux-container mode. Only the container's SSH port is published on a random
IPv4 loopback port; the relay is not published. Both structured checks exercise
strict host trust and refusal, configured and explicit SSH ports, the real relay
state and action paths without replay, and owned-process cleanup. They use
synthetic gameplay data and do not establish published-artifact or independent
human acceptance.

Run the **Managed connection diagnostic** separately. Build the native harness
as above, then run it against the disposable Linux OpenSSH server:

```bash
python scripts/test-managed-check.py container apps/desktop/src-tauri/target/debug/runtime-ownership-harness
```

From the Windows-native mirror in PowerShell:

```powershell
python scripts/test-managed-check.py container apps/desktop/src-tauri/target/debug/runtime-ownership-harness.exe
```

Both require system OpenSSH, Python 3.12+, Docker in Linux-container mode,
and free loopback port 8789. The fixture uses isolated client configuration
and ephemeral keys. It checks direct connections and a strict, non-interactive
foreground ProxyJump, the read-only `/state` request, failure categories and
cleanup, including with an independent SSH forward. It does not use a live
MUD or operator SSH configuration.

Windows hosted CI runs the same matrix against a disposable Windows OpenSSH
server, without requiring Linux Docker. Its separate installed check requires
a fresh profile with no user SSH config. It temporarily provisions a synthetic
alias after the regular installed checks and removes it during cleanup.

## Server bundle checks

Server build, release, and source workflows require `uv` and the locked
managed environment; they never use ambient Python:

```bash
uv sync --locked --project services/relay --managed-python
./scripts/build-server-bundle.sh
services/relay/.venv/bin/python scripts/test-server-release.py <archive>
```

The interpreter version comes only from `services/relay/.python-version`.
The gate builds a throwaway development-labelled artifact A, then runs
`scripts/test-server-bundle.sh` over A and the supplied artifact B. Real
installed operations (DirectWSS, safe edge commands, legacy/frozen upgrade,
failed-upgrade recovery) are launched under a Landlock EXECUTE denial of host
Python/pip with shell infrastructure children, so a Linux x86_64 kernel with
Landlock is required and there is no fallback. Developer Python control and
source fixtures, and fake source-boundary controls, stay outside the guard;
it is not a general sandbox. The build also enforces the frozen runtime's
glibc/libstdc++ ABI floor over
every bundled ELF. Run these on a clean source tree: the gate builds a
development-labelled A and must not be used to publish uncommitted code.

The installer acceptance also proves that `install.sh --fresh-only` runs no
privileged helper by tracing every `execve` of the installed process tree, so
it needs `strace`; CI sets `IMP_REQUIRE_EXEC_TRACE=1` so a missing `strace`
fails instead of skipping. Fresh-only acceptance needs a supported Debian 12+
or Ubuntu 24.04+ x86_64 host. Readiness and path rules are also checked on
supported and unsupported distributions in containers (Docker required):

```bash
python scripts/test-host-readiness.py
```

Run native fresh-only acceptance only inside a disposable VM or a dedicated
isolated test environment (Docker, privileged container; the only fixture is
the startup file). Do not run it on the owner's workstation. A privileged
systemd container affected WSL binfmt/Windows interop and commit signing
during F20. Masking the affected units mitigates that incident; it does not
isolate the host from a privileged container.

```bash
python scripts/test-native-fresh-only.py dist/server/imp-server-*-linux-x86_64.tar.gz ubuntu:24.04
```

This is native installer evidence, not live TinyFugue gameplay acceptance.

## Paired Windows candidates

Use a successful **Windows Build** run for the commit being tested. Download
both `Imp-windows-x64-nsis` (installer and `windows-build-receipt.json`) and
`Imp-server-candidate` (archive, sidecar and manifest) from that same run.
Check the commit and workflow run in the receipt, then compare the downloaded
installer and archive SHA-256 values with the receipt and verify the server
sidecar. Record the run, receipt and archive digest with the acceptance notes.
Do not substitute a published or locally rebuilt archive, even at the same
version. Candidate builds bind `preseeded` acquisition for later guided
acceptance; this change adds no provisioning commands or UI.

## Before pushing

```bash
npm run check
```

Chains lint/docs/version checks, TypeScript typechecks and tests, relay,
shared-adapter, Mudlet, and TinyFugue lint/tests, the cross-component
end-to-end check, and the frontend production build. The Linux CI job runs
exactly this. Native Rust tests and Windows NSIS builds are separate native
gates.
