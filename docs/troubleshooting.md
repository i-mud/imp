# Troubleshooting Imp

Start with what you see below. In either HUD layout, hover over the status dot
beside the character name; **Settings → Display → Expanded** also shows the
connection message when there is no character. The last checkpoint is seeing
the **intended character's vitals visibly update during ordinary play**. A
working SSH login, a connected relay, or numbers left over from a previous
session don't establish that.

## Imp won't start

- **Meaning:** This is a desktop installation or launch problem, not a test of
  the server connection.
- **Check and recover:** Check the Windows notification area in case Imp is
  already running. Otherwise launch the installed Imp app, not the setup file.
  If setup didn't finish, check that you downloaded the official Windows x64
  `.exe` from [Imp releases](https://github.com/i-mud/imp/releases), not the
  Linux server bundle or a source archive. The installer is unsigned; see
  [Windows installation](install-windows.md#install-imp).
- **Stop:** If Windows or your organization's policy blocks it, don't disable
  protection. Ask your administrator. If the supported installer completed but
  Imp still won't open, [report](#report-a-problem-safely) whether it failed at
  install or launch and the sanitized error text, if any.

## Imp says the connection is not set up

- **Meaning:** In v0.6.0 and later, this message means Imp has no saved
  connection and is not trying to reach a relay.
  Dismissing the prompt doesn't pick a connection.
- **Check and recover:** Select **Set up connection** or go to
  **Settings → Connection → Manage**, then follow the
  [Windows connection guide](install-windows.md#configure-the-connection).
  This prompt isn't present in [v0.5.4](install-windows.md#published-v054).

## Connection settings are unavailable

- **Meaning:** If Imp couldn't read or validate an existing configuration
  at startup, it does not use a default route or overwrite the file.
- **Check and recover:** Select **Review connection settings**. If the
  existing file is unreadable or invalid, quit Imp from the tray.
  Restore a known-good configuration or move the existing file aside,
  keeping it private, then reopen Imp. See
  [configuration file locations](../deploy/operator-reference.md#desktop-configuration-files-for-diagnostics).
  Moving the file aside leaves Imp unconfigured; set up the connection again
  only when you have the required details. In particular, you'll need both
  the URL and token to set up Direct again.
- **Stop:** If you can't recover the file or required details safely,
  [report](#report-a-problem-safely) the sanitized error, not the file.

## Server login works but Imp won't connect

- **Meaning:** An interactive SSH login doesn't prove port forwarding, the Imp
  relay, or the separate Direct WSS path works.
- **Check and recover:** In **Settings → Connection → Manage**, check the
  connection **In use** (in v0.5.4, the selection shows what was last saved).
  Follow the matching route:
  - **Managed SSH (Use my server login):** In v0.8.0 or later, select
    **Check connection** with the same server details or SSH alias. It checks
    the entered login and the relay's reported feed, not the running HUD
    route, desktop port or character. Use the
    [terminal preflight](../deploy/ssh.md#terminal-preflight) in v0.7.0 and
    earlier or to investigate the login. Handle prompts in your own SSH client.
    If the host key is unexpected or has changed, stop and verify it with
    the server operator.
  - **External SSH (Use my own SSH tunnel):** Make sure your
    [SSH forward](../deploy/ssh.md#external-ssh) is still running on
    `127.0.0.1:8789` and points to the right server's loopback relay.
    A login window without that forward isn't enough.
  - **Direct WSS (Use remote Imp credentials):** SSH is unrelated. Check
    the public `wss://` URL ending in `/state` and its trusted TLS certificate.
    Obtain the pairing token from your server operator through a trusted
    private channel; see [Direct WSS setup](../deploy/direct-wss.md).
- **Stop:** If the chosen path fails its checks, ask the server operator. Don't
  bypass host-key or TLS checks, replace an unknown process using a port, or
  expose the loopback relay to make the connection work. See [operator checks](#operator-checks).

If the Managed check reports forwarding unavailable or cannot read the relay,
ask the operator to check forwarding permission and the server's loopback relay.
A timeout may also mean the path or login was slow. A stale, down, or missing
feed is different from a login failure: see
[Imp is connected but shows no character](#imp-is-connected-but-shows-no-character).
If the check reports live but the HUD still isn't connected after saving,
check the [gameplay forward and desktop port](../deploy/ssh.md#troubleshooting).
If Imp cannot confirm that the temporary SSH process stopped, **quit and
reopen Imp** before checking or saving again. This is a local cleanup fault,
not evidence that your server login failed. Your saved settings are unchanged.
Reloading the HUD doesn't clear it: the warning stays until Imp restarts.

If Imp cannot confirm that the previous **gameplay tunnel** stopped during a
switch, the replacement doesn't start. The saved settings can differ from
what was running. Quit and reopen Imp; reloading the HUD cannot clear this
fault. If the port is occupied by another program or your own SSH tunnel,
release it yourself before trying Managed SSH again.

## Guided server setup (candidate)

These results apply to the unreleased **Set up Imp on this server** flow, not
to the published Managed **Check connection**. Start with **Check this
server**; it does not install or save anything.

- **Eligible server:** Confirm the six
  [TinyFugue prerequisites](quickstart/tinyfugue-remote.md#guided-server-setup-unreleased-candidate)
  and select the actual file. A low disk-space warning is advisory; free space if needed.
- **Existing installation, matching version:** Use **Continue** or **Check
  connection**. A version match alone does not verify installed bytes or capture.
- **Existing installation, other or unknown version:** Guided setup does not
  update, downgrade or repair it. Check the connection if appropriate, or
  ask the operator about the [manual upgrade](../deploy/README.md#normal-upgrade).
- **Existing Direct setup:** Guided setup won't change it. Use
  [Direct WSS](../deploy/direct-wss.md) for that deployment; a detected setup
  does not establish that its gateway works or is reachable.
- **Installation in progress:** Wait and use **Check again**. The shared lock
  does not identify a particular attempt or say what changed.
- **Needs recovery:** Don't install again. Use the
  [operator recovery steps](../deploy/README.md#guided-setup-recovery).
- **Unsafe paths:** Ask the owner to check ownership, links, group or other
  write access, default or extended ACLs, and the systemd user unit destination.
  The installer will not change permissions to make a host eligible.
- **Indeterminate:** Imp couldn't establish the current state. Ask the
  operator to check existing files, units and the user manager; unknown is
  not a clean host.
- **Missing prerequisites:** Ask the operator to check the listed tools and
  that the login can access its systemd user manager. Imp cannot install
  packages or enable lingering for you.
- **Unsupported account:** Sign in as the non-root account that actually runs TinyFugue.
- **Unsupported platform:** Guided setup requires Debian 12+ or Ubuntu 24.04+,
  x86_64 and glibc 2.36+. Check the
  [manual installer requirements](../deploy/README.md#install-from-a-release-bundle).

If SSH trust or sign-in fails, resolve it with the operator using
[verified Windows OpenSSH](../deploy/ssh.md#managed-ssh); do not bypass the
host-key check. If commands aren't allowed, set up the server manually with
the operator; a working Managed forward need not allow commands. If a login
needs prompts, use the [External SSH](../deploy/ssh.md#external-ssh) route
after manual installation. A missing candidate archive requires the
[same-run archive](../deploy/README.md#preseed-the-candidate-archive), not any release
with a matching filename. If the startup file is refused, select the existing
regular, readable and writable file owned by the login; use the verified real
file rather than a symlink and ask the operator to check unsafe parents.

- **Stopped waiting, disconnected or invalid response:** Don't assume setup
  failed, finished or rolled back. Check the same server read-only and use
  what it recorded. No retry starts automatically.
- **Failed before installation changes:** Read the reason, then check the
  server again before trying. A digest or sidecar mismatch requires obtaining
  the correct pair, not bypassing verification.
- **Failed with rollback verified:** The recorded restoration passed. Check
  current readiness again before explicitly approving a retry.
- **Unresolved:** If the record is missing or invalid, or rollback was
  incomplete, preserve the records and backups and follow
  [guided setup recovery](../deploy/README.md#guided-setup-recovery). No
  absence result substitutes for rollback evidence.
- **Finished but couldn't verify the installation:** Don't reinstall. Ask
  the operator to review the retained installation and its records.
- **Installed:** Treat previous capture, verification, service or health
  results as historical on any later check. If current relay/feed or health
  is unconfirmed, check [the user services](../deploy/README.md#verifying-the-deployment).
  Without [lingering](../deploy/README.md#user-lingering), they can stop after logout.

If capture needs review, or its report cannot establish what changed, inspect
the [actual startup file](../deploy/README.md#tinyfugue-startup-file) for one
`/load ~/.config/imp/capture.tf` before connection or login. If Imp reports
the line was inserted or already present, the player still needs to check
load order. A successful Managed check means the relay answered at that
moment. After saving, the intended character's changing vitals are the
final check, not the setup result or a waiting status.

## Imp is connected but shows no character

- **Meaning:** **Connected to relay** / **Waiting for game data…** means Imp
  reached the relay but doesn't have a character to show. A relay can be
  available without a working game feed or a character identity.
- **Check and recover:** Log in to your GMCP-enabled MUD and bring the intended
  profile or world to the foreground. For [local Mudlet](quickstart/mudlet-windows.md),
  check that GMCP is enabled, the Imp package is installed in that profile,
  and the desktop uses **Local**. For [remote TinyFugue](quickstart/tinyfugue-remote.md),
  check that the world is connected and ask the operator to verify the capture
  hook and the existing GMCP login setup. Imp doesn't negotiate GMCP for
  TinyFugue; it needs character identity as well as vitals.
- **Stop:** If ordinary play still produces no character, ask the operator to
  check for a producer and snapshot, or [report](#report-a-problem-safely) the
  MUD and client. AVATAR is the currently live-verified GMCP mapping. See
  [operator checks](#operator-checks) for TinyFugue.

## Imp shows the wrong character

- **Meaning:** Imp may be displaying the previous character's retained data,
  following another foreground profile or world, or connected to the wrong node.
- **Check and recover:** Check the status dot and the desktop's connection
  mode. Bring the intended Mudlet profile to the foreground or select the
  intended world in TinyFugue. Watch for its name **and** new vitals as you
  play. If the wrong node is configured, correct the
  [connection settings](#connection-settings-dont-take-effect).
- **Stop:** Don't use Imp actions to test which character is active. If the
  wrong character's data keeps updating after you verify the route and switch
  profiles or worlds, [report](#report-a-problem-safely) what changed and when,
  without including character names.

## Vitals stopped updating

- **Meaning:** **Game feed stalled** means no recent update (which can be
  normal while idle). **No game feed** means the relay has no active feed.
  The last known values can remain visible in either case.
- **Check and recover:** In your MUD client, confirm the intended session is
  connected. Resume normal play and compare when a vital changes in the client.
  If the session had disconnected, reconnect that session normally and bring it
  back to the foreground. If the HUD says **Reconnecting to relay**, follow the
  [connection-loss steps](#the-connection-stopped) instead.
- **Stop:** If your client's vitals change but the HUD's do not, don't rely on
  those values or use Imp actions. Check the profile's package/GMCP or ask the
  TinyFugue operator to check the [feed](#operator-checks).

## The connection stopped

- **Meaning:** **Reconnecting to relay** or **Relay unavailable** concerns
  the path between Imp and the relay, not necessarily your MUD session.
  Imp retries the state connection. Old vitals can stay visible or reappear
  on reconnect, but Imp doesn't resend actions.
- **Check and recover:** Keep playing in your MUD client if it's still
  connected. Check the underlying path: for **Local**, look for a local node
  or port error; for **Managed**, check the network and follow the
  [Managed SSH diagnostics](#server-login-works-but-imp-wont-connect);
  for **External**, restore your own forward if it exited; for **Direct**,
  check public reachability and TLS. After it reconnects, confirm fresh
  updates before relying on the HUD again.
- **Stop:** If it keeps cycling or reports a port conflict, see the
  [Windows connection routes](install-windows.md#configure-the-connection)
  or ask the [server operator](#operator-checks). Don't kill an unknown
  listener or restart your MUD client to try to fix a transport outage.

## The pairing credential is rejected

- **Meaning:** A validation error on **Save** concerns the form. Repeated
  reconnects after a successful save are not by themselves proof of a bad
  token: a wrong endpoint, TLS problem or unavailable gateway can look similar.
- **Check and recover:** Confirm the connection code or the `wss://…/state`
  URL and its current 43-character token came from the intended server.
  Obtain the credential from the operator through a trusted private channel
  and paste it only into Imp, never into a URL or a support report.
  The saved token isn't displayed.
  Leave the field blank to keep the existing token only for the unchanged
  saved URL. When changing endpoints, enter the token for the new one, even
  if the installed version lets you save with a blank field. If the operator
  already rotated the token, enter the replacement. After saving a correction,
  make sure it is [in use](#connection-settings-dont-take-effect).
- **Stop:** If you can't obtain the correct token or the path still fails, ask
  the operator to use [Direct credential recovery](../deploy/operator-reference.md#existing-direct-credentials-and-recovery)
  and [bounded public verification](../deploy/operator-reference.md#bounded-public-verification).
  Don't rotate to diagnose a connection failure. Rotation is a deliberate
  server change that invalidates the old token for all clients using it.
- **Connection code rejected:** The code must be copied
  whole, with no edits, from a server that printed it. A rejection doesn't say
  why, to avoid exposing the secret. Re-copy it; otherwise use the manual
  fallback the server printed beside it, or the URL and token separately. A
  code can't encode some endpoints, and desktops through v0.8.0 don't read
  codes. See the
  [code format](../deploy/direct-wss.md#connection-codes). If the
  code was shared somewhere untrusted, ask the operator to rotate.

## Connection settings don't take effect

- **Meaning:** **In use** is the active route; **Saved for next launch**
  means the saved settings aren't active. In v0.10.0 changes involving
  Managed SSH require a restart. From v0.11.0, use **Save and connect** for
  server-login changes as well. An occupied forwarding port or an
  unconfirmed retirement of the previous tunnel can prevent activation.
  Closing the dialog and **Check connection** do not save changes.
- **Check and recover:** If the intended route is already saved for next
  launch, use **Quit Imp** in the Windows notification area and reopen Imp.
  Otherwise, choose the intended route in **Settings → Connection → Manage**
  and save it: select **Save and connect** where offered, or **Save** and then
  quit and reopen Imp. If Imp says to wait for the current action, let that
  action finish, then save again; nothing was saved. When switching away from
  Direct, confirming removal deletes the locally stored URL and token;
  **Cancel** preserves the saved configuration. Before confirming,
  make sure you can re-enter both if you intend to return to Direct. This
  doesn't revoke the token on the server.
- **Stop:** If a change doesn't save, address the displayed validation or
  write error first. If the settings are unavailable, follow
  [configuration recovery](#connection-settings-are-unavailable). If the correct
  route is in use but isn't live, follow the matching connection or feed steps
  above. A connection that is in use but unreachable stays selected; Imp
  doesn't fall back to the previous one.

## Imp says action delivery is uncertain

- **Meaning:** Imp didn't get a definite result. The command may already have
  run. Even **Forwarded** doesn't confirm final MUD delivery. **Action was not
  forwarded because the game context changed** is a different result: the
  selected session, foreground profile/world, or connection is no longer the
  one for that action.
- **Check and recover:** Look for the effect in the intended MUD client, or
  inspect the resulting game state there. Confirm the intended character is
  live before relying on Imp again. Imp doesn't retry or replay the action
  after reconnecting.
- **Stop:** If you can't tell whether it ran, leave it unresolved rather than
  resending it from Imp or from the MUD client. If this recurs,
  [report](#report-a-problem-safely) the result category and whether the context
  or connection had just changed, not the command or game output.

## Operator checks

Use these only if you administer the affected installation, or pass them to
its operator. Port and health checks show which part is reachable; they don't
prove fresh updates from the intended character.

If the installer reported a failed loopback HTTP probe, check the relay and
feed with the [deployment checks](../deploy/operator-reference.md#verifying-the-deployment).
The probe is a warning only; if you installed with `--no-start`, the installer
didn't start or restart the services or stop ones that were already running.

- **Local Mudlet:** After launching Imp on the Windows PC, check the local
  node from a terminal with
  `curl.exe --fail --silent --show-error http://127.0.0.1:8787/healthz`.
  Once the foreground profile has received character data, look for a
  producer and snapshot. `stale` can be normal while idle.
- **SSH:** Follow the [Managed](../deploy/ssh.md#managed-ssh) or
  [External](../deploy/ssh.md#external-ssh) checks, then have the operator
  verify the server relay is reachable on loopback. Don't expose the relay.
- **Direct:** Have the operator check the loopback gateway and the
  [public TLS/WSS edge](../deploy/operator-reference.md#direct-wss-gateway-advanced).
  For NAT, a successful local TLS check doesn't show that the public hostname
  works from the desktop. Test from outside the router's network without
  bypassing TLS verification. Don't loosen permissions on the private
  configuration or credential file.
- **TinyFugue:** Have the operator check `imp-feed.service` and whether the
  relay sees a producer and snapshot. An `fwrite` error points to a feed or
  spool problem even if TinyFugue keeps running. With a producer but no
  character, confirm the [actual executable and startup file](../integrations/tinyfugue/README.md#prerequisites).
  Verify that the Imp capture hook loads before connection or login commands
  and that [GMCP supplies character identity and vitals](../integrations/tinyfugue/README.md#gmcp-login-and-character-identity).
  Installing the hook doesn't load it into an already-running session.

For server commands and remedies, see [common failure diagnostics](../deploy/operator-reference.md#common-failure-diagnostics)
and [deployment checks](../deploy/operator-reference.md#verifying-the-deployment).

## Report a problem safely

Use the [issue chooser](https://github.com/i-mud/imp/issues/new/choose). Include
Imp's running version (bottom of **Settings**, if it opens), the MUD client and
connection mode, the last checkpoint reached (installed, connected, or live
with the intended character), what you were doing when it stopped working, and
any short status or error text after redaction. If Imp doesn't open, give the
installer version instead. Describe what you expected and what happened.

Don't include raw logs, raw GMCP, captured frames, game text, action commands,
configuration dumps, passwords, SSH keys, pairing tokens or other credentials.
Remove usernames, hostnames, addresses, private paths and character names
from any quoted text or screenshot; when in doubt, summarize rather than
paste. Report suspected vulnerabilities privately via the
[security policy](../SECURITY.md).
