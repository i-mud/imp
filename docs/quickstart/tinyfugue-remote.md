# Quick start: TinyFugue on a Linux server

Use this route when you play in TinyFugue on Linux and want the HUD on your
Windows x64 PC. Use Imp only where you trust the other users and programs on
**both** computers. SSH does not make Imp safe on an untrusted shared host.
AVATAR is the only MUD whose GMCP mapping has been verified in live play.

This quick start uses SSH. If you have a public WSS endpoint or plan to host
one, use the [Direct WSS guide](../../deploy/direct-wss.md) instead of installing
for SSH. Direct WSS is outside initial alpha recruitment.

For published builds without guided server setup, use the [manual installer below](#on-the-linux-server).
Pick a stable tag (`vX.Y.Z`) from the [official Imp releases](https://github.com/i-mud/imp/releases)
and use that same release for the Windows installer and Linux server bundle.

## Guided server setup (unreleased candidate)

This section describes the candidate flow, not a feature available from the
published download link. Use it only with the Windows installer and the exact
server archive paired in the same candidate workflow. The candidate archive
must be [placed on the server first](../../deploy/README.md#preseed-the-candidate-archive).
Do not substitute a published bundle with the same version number.
Once the candidate archive and prerequisites are in place, an eligible
fresh setup can proceed without running Linux terminal commands yourself.

1. On a trusted Windows PC, establish
   [verified, noninteractive Windows OpenSSH access](../../deploy/ssh.md#managed-ssh)
   to the trusted Linux host, as the non-root user who runs TinyFugue. Guided
   setup is only for a fresh Imp installation on Debian 12+ or Ubuntu 24.04+,
   x86_64 with glibc 2.36+, working user systemd and the required tools. Setup
   also needs permission to run a noninteractive command on that account.
2. In Imp, select **Set up connection** (or **Settings → Connection → Manage**),
   then **On another computer or server → Use my server login**. Enter the
   server, username and optional SSH port, or choose your verified SSH alias.
   Select **Set up Imp on this server → Check this server**. This read-only
   check signs in but doesn't install, save settings or change your running
   connection. If Imp is already installed, use **Check connection** instead.
3. If the server is eligible, confirm these six things separately. Imp cannot
   check them for you. See the [TinyFugue prerequisites](../../integrations/tinyfugue/README.md#prerequisites).

   1. You identified the executable your usual TinyFugue launcher starts.
   2. That executable is TinyFugue 5.2.4 or later.
   3. That build supports GMCP.
   4. It includes the quote-readiness correction. The upstream 5.2.4 release
      includes it; check the source of a custom build, not just its version.
   5. Your GMCP login works in that executable now.
   6. You know which startup file that launcher loads.

   An Imp capture line isn't a prerequisite; installing it is part of setup.

4. Choose the actual existing startup file; nothing is selected for you.
   If your launcher uses `-fFILE`, select that file. Without `-f`, TinyFugue
   tries `~/.tfrc`, then `~/tfrc`, before the working-directory fallbacks.
   For **Another file**, enter an absolute path or a path starting with `~/`,
   up to 1024 UTF-8 bytes with no control characters.
   Use the real target of a link only if it's the file your launcher actually
   reads. The file must be owned by your login and readable and writable.
5. In **Review and approve**, check the shown destination, exact startup
   path and changes. Tick the approval for that destination and file, then
   select **Install on server**. If the panel asks you to check an edited
   startup selection again, do that before re-approving. Imp installs the
   matching server version for that login only, under `~/.local/share/imp`,
   `~/.config/imp`, `~/.local/state/imp`,
   `~/.local/bin` and `~/.config/systemd/user`. It enables and starts the
   `imp-relay` and `imp-feed` user services and keeps setup records in
   `~/.imp-provision`. It does not use sudo, install system packages or
   TinyFugue, enable lingering, change SSH settings, or touch an existing
   deployment. The archive is checked against the digest built into Imp;
   this is not an independent publisher signature.
6. When safe, the installer backs up your selected file and prepends
   `/load ~/.config/imp/capture.tf`. If the line is already present, it
   doesn't add a duplicate. If inspection needs review, it leaves the
   startup file alone; if the report is missing or invalid, don't assume
   whether it changed. In all cases make sure the actual startup file loads
   capture **once, before connecting or logging in**. Imp cannot verify that
   order. When **Continue** is offered, it returns to
   Managed SSH and runs **Check connection**. Check the result and explicitly
   select **Save and connect**. Then follow [In TinyFugue](#in-tinyfugue).

**Stop waiting** stops the local wait, not necessarily the remote install.
Imp checks what the server recorded without starting another install. See
[guided setup troubleshooting](../troubleshooting.md#guided-server-setup-candidate)
if the result is unclear. First-time SSH trust or keys, missing tools, startup
review and recovery may need a terminal or the server operator. For a login
that needs prompts, use the manual installer and
[External SSH](../../deploy/ssh.md#external-ssh). For an unsupported host,
check the [manual installer requirements](../../deploy/README.md#install-from-a-release-bundle);
the manual route does not make every host supported.

## On the Linux server

Use this manual route for published releases without guided setup and for
supported deployments where guided setup cannot be used. If a guided attempt
needs recovery, [review it first](../../deploy/README.md#guided-setup-recovery);
do not use the manual installer to bypass an unresolved attempt.

Use Debian 12+ or Ubuntu 24.04+ on x86_64 with systemd user services and
`curl`. You need a GMCP-capable TinyFugue 5.2.4+ build and a working GMCP
login; Imp doesn't install TinyFugue or negotiate GMCP. See the
[prerequisites](../../deploy/README.md#install-from-a-release-bundle) for details.

Identify the existing file your TinyFugue launcher loads. If the launcher
uses `-fFILE`, use that file. If the actual file is not `~/.tfrc`, add
`--tf-startup` and the quoted absolute path to the installer command below
before pasting. [How to identify the file](../../deploy/README.md#tinyfugue-startup-file).

Open Bash as the user who runs TinyFugue, not root. Paste the block and enter
your chosen tag. It verifies the archive before extracting it and runs the
installer in your terminal. If installation fails, it keeps the verified
bundle and shows its location for recovery. Keep it and any rollback
backups if restoration was incomplete; for Direct, follow the
[edge recovery steps](../../deploy/operator-reference.md#existing-direct-credentials-and-recovery).
On success, the block removes its temporary directory.
The checksum detects a wrong or damaged download; it is not a signature
independent of the official GitHub release.

```bash
(
  set -eu
  IFS= read -r -p 'Enter the matching official release tag (vX.Y.Z): ' tag
  if [[ ! $tag =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
    printf 'Enter an official release tag in the form vX.Y.Z.\n' >&2
    exit 1
  fi

  version=${tag#v}
  archive="imp-server-$version-linux-x86_64.tar.gz"
  base="https://github.com/i-mud/imp/releases/download/$tag"
  work_dir="$(mktemp -d -- "$HOME/.imp-server.XXXXXXXX")"
  installing=0
  trap '
    if ((installing)); then
      printf "Verified bundle retained at %s/imp-server-%s for recovery.\n" "$work_dir" "$version" >&2
    else
      rm -rf -- "$work_dir"
    fi
  ' EXIT
  cd -- "$work_dir"

  for asset in "$archive" "$archive.sha256"; do
    curl -q --fail --silent --show-error --location \
      --proto '=https' --proto-redir '=https' --output "$asset" "$base/$asset"
  done

  checksum="$(sha256sum -- "$archive")"
  if ! cmp -s -- "$archive.sha256" <(printf '%s\n' "$checksum"); then
    printf 'Release checksum does not match %s. Nothing was extracted.\n' "$archive" >&2
    exit 1
  fi

  tar -xzf "$archive"
  cd -- "$work_dir/imp-server-$version"
  installing=1
  ./install.sh
  installing=0
)
```

Choose **1 (SSH)** on a fresh install. Before logging in, confirm that the
startup file your launcher actually uses loads Imp capture
before connection or login commands. If the installer cannot establish load
order, follow the [startup-file instructions](../../deploy/README.md#tinyfugue-startup-file).
For separate downloads and verification, use the
[manual instructions](../../deploy/README.md#manual-download-and-verification).

The block works unchanged for the published `v0.11.0` bundle. That bundle's
installer may tell you to restart the desktop; the `v0.11.0` desktop already
supports **Save and connect** without normally restarting.

## On the Windows computer

From the same release, download `Imp_<version>_x64-setup.exe` under
**Assets**. Run it and open Imp. The alpha installer is unsigned; Windows may
show a SmartScreen warning.

1. For a verified Windows OpenSSH login that works without prompts, select
   **Set up connection** (or **Settings → Connection → Manage** if dismissed),
   then **On another computer or server → Use my server login**. Enter your
   server, username and optional SSH port, or choose your existing SSH alias.
   If you haven't verified the server's host key, follow
   [Managed SSH setup](../../deploy/ssh.md#managed-ssh) first.
2. Select **Check connection**, then **Save and connect** in v0.11.0 or
   later. If another tunnel owns port `8789`, stop it in its own terminal
   first. A successful check does not prove the running HUD reaches the
   intended relay or character.

If your login needs prompts, or you already run your own tunnel, choose
**Advanced → Use my own SSH tunnel** instead and follow
[External SSH](../../deploy/ssh.md#external-ssh). For older releases, see the
[version-specific connection steps](../install-windows.md#configure-the-connection).

## In TinyFugue

Start TinyFugue using the verified executable and startup file, log in with
GMCP working, and select the intended world. If TinyFugue is already running,
see [how to load capture safely](../../integrations/tinyfugue/README.md#running-normal-production-path);
the installer doesn't reload it for you.

Check that Imp shows your character and the vitals visibly update as you play.
**Waiting for game data** means Imp connected, not that data is live. If no
fresh vitals appear, use [troubleshooting](../troubleshooting.md).

Once you see live vitals, see the [first-use guide](../first-use.md) for HUD
layouts and optional alerts and actions.
