# Server deployment

Install Imp's relay and TinyFugue feed on the Linux host where TinyFugue runs.
Imp runs as your normal user under `systemd --user`. The relay and optional
Direct WSS gateway listen only on loopback. Loopback is not same-user
isolation: other local users and processes can reach the unauthenticated relay.
Use a single-user host or one where all host-local users and processes are
mutually trusted. Untrusted multi-user hosts are unsupported.

For published releases without guided setup, follow the manual instructions
below. The [guided Managed SSH quick start](../docs/quickstart/tinyfugue-remote.md#guided-server-setup-unreleased-candidate)
describes the unreleased candidate, not an available published feature.

## Install from a release bundle

Install **on the Linux host**, as the user who runs TinyFugue. Do not
run `install.sh` as root.

- **Supported installer:** Debian 12+ or Ubuntu 24.04+ with `systemd --user`,
  `apt`, and `iproute2`.
- **Server binary:** Linux x86_64 with glibc 2.36+; musl is unsupported.
  For nonstandard hosts, check the [loader and runtime requirements](operator-reference.md#release-runtime-and-user-services).
- **TinyFugue:** Use a GMCP-capable build of TinyFugue 5.2.4 or later.
  A GMCP-capable build from the upstream
  [5.2.4 release](https://github.com/ingwarsw/tinyfugue/releases/tag/5.2.4)
  is the tested baseline and includes the quote-readiness fix. Imp ships the
  adapter, not TinyFugue, and does not negotiate GMCP for you.

No source checkout, Node.js, npm, Rust, `uv`, or host Python is needed for a
normal release installation.

For the quick download and install, start with
[On the Linux server](../docs/quickstart/tinyfugue-remote.md#on-the-linux-server).
For separate downloads, see [Manual download and verification](#manual-download-and-verification)
below. Either method uses one explicitly chosen release.

### TinyFugue startup file

Use the [TinyFugue launcher and GMCP checks](../integrations/tinyfugue/README.md#prerequisites)
to identify the executable, build and startup file your normal launch actually
uses. These checks don't change or restart a running session.

Identify the existing startup file your launcher uses. If you pass `-fFILE`,
use that file. Without `-f`, TinyFugue looks for `.tfrc`, then `tfrc`, in your
home directory before trying those names in the working directory. The
installer assumes an existing `~/.tfrc`. If your launcher uses a different
file, add the [documented `--tf-startup` option](operator-reference.md#tinyfugue-startup-file)
to the installation command. If `~/.tfrc` is missing, the installer can ask
for an existing file in an interactive terminal. It never creates or guesses
an active startup file. If you aren't sure which file your launcher uses,
confirm it before installing rather than letting the default modify another file.

When inspection is safe, the installer backs up the file and prepends
`/load ~/.config/imp/capture.tf`. If it leaves the file unchanged or finds an
existing hook, verify the hook loads in your actual TinyFugue invocation before
any connection or login. Do not blindly prepend a command to a legacy world list.
The [startup file reference](operator-reference.md#tinyfugue-startup-file)
covers inspection limits and rollback.

### Connection selection

Choose how the desktop will connect before running the installer:

- **1. SSH:** Choose **SSH** when prompted. Imp can manage the tunnel or use one
  you start. SSH creates no public edge. Bind the forward only to workstation
  loopback: it carries the whole relay port and adds no relay authentication.
- **2. Direct WSS:** Review the [Direct WSS guide](direct-wss.md) before running
  the installer. It covers public DNS, firewalls, and the required installer
  options. Don't preinstall Caddy or expose the relay.
- **3. Install only / configure later:** Choose this to install without setting
  up fresh remote access.

Fresh non-interactive installs must explicitly select `--connection ssh`,
`--connection direct`, or `--connection none`; the installer does not guess.
Direct needs a public hostname and, for a new pairing token, an interactive
terminal. On an existing installation, omitting `--connection` or specifying
`--connection none` preserves existing connection state; neither disables Direct.
See the [connection state reference](operator-reference.md#connection-selection)
for explicit changes on an existing installation.

### Manual download and verification

In a fresh directory, download both of these assets from the **same**
[official Imp release](https://github.com/i-mud/imp/releases):

- `imp-server-VERSION-linux-x86_64.tar.gz`
- `imp-server-VERSION-linux-x86_64.tar.gz.sha256`

Replace `VERSION` below with the version in those filenames. From that
directory, calculate the digest of the archive you actually downloaded:

```bash
sha256sum -- imp-server-VERSION-linux-x86_64.tar.gz
```

Open the downloaded `.sha256` in a text editor. It should contain one record.
Only proceed if the filename is exactly the archive name above and all 64
hexadecimal characters of the digest match your command's output. If either
differs or the record is unclear, stop and download the matching assets again.
Do not run `sha256sum -c` directly on the downloaded file.

After verifying the archive, extract it and enter the bundle directory:

```bash
tar -xzf imp-server-VERSION-linux-x86_64.tar.gz
cd -- ./imp-server-VERSION
```

For a fresh interactive install, run the following once, adding `--tf-startup
FILE` if needed. Choose **SSH** or **Install only / configure later** as above,
or follow the [Direct WSS instructions](direct-wss.md) for Direct.

```bash
./install.sh
```

### Advanced: fresh-only and installation reports

With a bundle that supports these options, `--fresh-only --connection ssh
--tf-startup FILE` refuses existing or uncertain deployments instead of
upgrading. It rechecks under the shared per-user
[install lock](operator-reference.md#installation-lock),
`~/.local/state/imp-install.lock`. Never run an older installer (v0.12.0 or
earlier) alongside a newer one or guided setup: older installers ignore the
lock. Don't delete the lock to get around a refusal.

`--report FILE` takes a new absolute path under your home in a safe existing
directory. It records the transaction, mutation, rollback, startup and service
results separately. Exit 4 after a completed install leaves it in place:
a report may be missing or visible but not durably published. A standard-mode
report, including `rollback=retained`, cannot establish safe guided retry.
See the [fresh-only reference](operator-reference.md#fresh-only-installation-and-reports)
for permissions, status codes and report guarantees.

### User lingering

To keep Imp running after logout and start it on reboot without an interactive
login, check that user lingering is enabled:

```bash
loginctl show-user "$USER" -p Linger
```

If it does not return `Linger=yes`, run `loginctl enable-linger "$USER"`.
If policy prevents that, see the [administrator instructions](operator-reference.md#user-lingering).
The installer warns about missing lingering; it does not enable it for you.

## Verifying the deployment

The installer reports if it enabled the relay and feed and checked them active.
To diagnose a warning or check an older installation, run these on the server:

```bash
systemctl --user is-active imp-relay.service imp-feed.service
curl --fail --silent --show-error http://127.0.0.1:8787/healthz
```

With `curl` installed, the installer checks the loopback relay with a
two-second limit. A failed probe is a warning, not a rollback. Neither that
probe nor active services prove that the desktop can connect or that game
data is live.

Continue with your chosen desktop route: [Managed SSH](ssh.md#managed-ssh),
[External SSH](ssh.md#external-ssh), or [Direct WSS](direct-wss.md#direct-desktop-configuration).
If you haven't installed the desktop yet, see [Install Imp on Windows](../docs/install-windows.md#install-imp).
The published v0.11.0 server installer may print older desktop labels or
restart instructions; use the guide for your installed desktop version.
Start TinyFugue with its verified startup file, sign in to the intended character, and play
normally. **Setup is complete when that character's vitals visibly update in
Imp.** A working tunnel, successful authentication, or retained snapshot alone
is not enough.

See [operator verification](operator-reference.md#verifying-the-deployment)
for fuller checks and [troubleshooting](../docs/troubleshooting.md) if the live
HUD does not update.

## Normal upgrade

Choose the new release that matches your desktop. Use the
[quick-start block](../docs/quickstart/tinyfugue-remote.md#on-the-linux-server)
without adding a connection option, or [verify and extract it manually](#manual-download-and-verification)
and run `./install.sh` without `--connection`. If you used `--tf-startup`,
supply the same active file again. An ordinary upgrade does not ask for a
connection choice, rotate credentials or change which connection is enabled.
Use `--no-start` to install without starting, restarting, enabling, or
stopping user services;
it leaves running services running, not necessarily on the newly installed
runtime. If activation fails,
the installer attempts to restore the previous installation. If it reports
incomplete restoration, stop and keep the rollback backups it names.
If TinyFugue is already running, follow the
[live-session hook reload instructions](../integrations/tinyfugue/README.md#running-normal-production-path);
copying the hook doesn't reload the running process.

Only one installer run per user proceeds at a time; see the
[installation lock](operator-reference.md#installation-lock). For an install
that must refuse any existing or uncertain installation, see the advanced
[fresh-only installation](operator-reference.md#fresh-only-installation-and-reports).

## Preseed the candidate archive

The unreleased Managed SSH candidate uses the exact server archive from the
same workflow run as the Windows installer. Have the operator place it at
`~/.imp-provision/incoming/imp-server-VERSION-linux-x86_64.tar.gz`. The
provisioning and incoming directories must be real, account-owned mode `700`
directories; the archive must be an owned regular file, not a link. The
desktop's embedded digest still applies. Published bundles are not substitutes.

## Guided setup recovery

1. If setup is still busy, wait and check again. Losing the connection or
   choosing **Stop waiting** does not establish that the runner stopped or
   that it finished. A held shared lock does not identify which install
   holds it. Never remove the lock or start another installer to test it.
2. If the attempt is unresolved or the install completed without verification,
   preserve `~/.imp-provision/attempts/<id>/` for every affected attempt.
   Review its `runner.log`, `install.log`, `report` and `outcome` if present,
   any retained bundle, the installer's `~/.imp-install-rollback.*` and
   `~/.local/share/imp/.install-backup.*` directories, and the startup file's
   `*.imp-backup.*`. A phase, `started` marker, or absent footprint alone
   cannot establish that nothing changed. Keep these records private.
3. As the affected account, establish whether a completed installation should
   remain or whether the failed install has been fully restored. Check the
   startup bytes against the original backup, release/`current` paths,
   configuration, user units and links, and the actual relay/feed state.
   For existing Direct deployments, use the
   [Direct recovery instructions](operator-reference.md#existing-direct-credentials-and-recovery)
   instead of changing them to make guided setup pass. Ask the server operator
   if restoration or ownership is uncertain. Do not repair permissions or
   ACLs blindly, remove backups just to pass readiness, or retry while
   mutation, restoration or service state is unknown.
4. Only after resolving the state, create an owned, non-symlink regular file
   called `resolved` inside that attempt directory (use mode `600`). This is
   an operator acknowledgment, not proof of rollback, installation or matching
   bytes. Imp checks **all** attempts and still refuses if another attempt is
   unresolved, an installation or recovery backup remains, or any other
   readiness check fails. For a retained working install, use **Check
   connection**, not another install. For a failed install, retry only after the
   read-only server check says the host is eligible, then explicitly approve
   another attempt.

## Further reference

- <a name="automatic-direct-public-edge"></a>[Automatic Direct public edge](direct-wss.md): public server and residential NAT setup.
- <a name="existing-direct-credentials-and-recovery"></a>[Existing Direct credentials and recovery](direct-wss.md#existing-direct-credentials-and-recovery).
- <a name="direct-wss-gateway-advanced"></a>[Direct WSS gateway (advanced)](operator-reference.md#direct-wss-gateway-advanced).
- <a name="public-tlswss-edge-for-direct-mode"></a>[Public TLS/WSS edge for Direct mode](operator-reference.md#public-tlswss-edge-for-direct-mode).
- <a name="bounded-public-verification"></a>[Bounded public verification](operator-reference.md#bounded-public-verification).
- <a name="separate-live-acceptance-authorization"></a>[Separate live acceptance authorization](operator-reference.md#separate-live-acceptance-authorization).
- <a name="direct-desktop-configuration"></a>[Direct desktop configuration](direct-wss.md#direct-desktop-configuration).
- <a name="tinyfugue-integration-details"></a>[TinyFugue integration details](operator-reference.md#tinyfugue-integration-details).
- <a name="tinyfugue-gmcp-login-and-identity"></a>[TinyFugue GMCP login and identity](../integrations/tinyfugue/README.md#gmcp-login-and-character-identity).
- <a name="common-failure-diagnostics"></a>[Common failure diagnostics](../docs/troubleshooting.md).
- <a name="diagnostic-raw-capture-opt-in-vps"></a>[Diagnostic raw capture (opt-in, VPS)](operator-reference.md#diagnostic-raw-capture-opt-in-vps).
- <a name="development-checkout-deployment"></a>[Development checkout deployment](operator-reference.md#development-checkout-deployment).
