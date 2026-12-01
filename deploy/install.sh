#!/usr/bin/env bash
set -euo pipefail

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'USAGE'
Usage: ./install.sh [options]

Install the Imp server runtime for the current user.

Options:
  --connection MODE  Choose ssh, direct, or none. Existing installs preserve
                     connection state when this option is omitted.
  --hostname HOST    Public DNS hostname for Direct WSS.
  --behind-nat       Direct behind a router forwarding TCP 443 to this host.
  --tf-startup FILE  Add the Imp capture hook to FILE instead of the
                     default ~/.tfrc.
  --no-start         Install files and systemd units without starting or
                     enabling services.
  --fresh-only       Install only where no Imp installation exists. Requires
                     --connection ssh and --tf-startup; never changes Direct
                     WSS state or uses sudo. Refuses anything it cannot verify.
  --report FILE      Write a machine-readable result to FILE, an absolute path
                     under HOME that must not exist yet.
  -h, --help         Show this help.
USAGE
}

TF_STARTUP="$HOME/.tfrc"
TF_STARTUP_EXPLICIT=0
START_SERVICES=1
CONNECTION=""
PUBLIC_HOSTNAME=""
BEHIND_NAT=0
DIRECT_EDGE_OPTIONS=()
PUBLIC_VERIFY_OPTIONS=()
FRESH_ONLY=0
REPORT=""
# Report state; see write_report.
MUTATION=none
ROLLBACK=""
STARTUP_STATE=unchanged
HOOK_CODE=not_reached
VERSION=""

while (($#)); do
  case "$1" in
    --connection)
      (($# >= 2)) || die "--connection requires ssh, direct, or none"
      [[ -z "$CONNECTION" ]] || die "--connection may be supplied only once"
      case "$2" in
        ssh|direct|none) CONNECTION="$2" ;;
        *) die "--connection requires ssh|direct|none" ;;
      esac
      shift 2
      ;;
    --hostname)
      (($# >= 2)) || die "--hostname requires a public DNS hostname"
      [[ -z "$PUBLIC_HOSTNAME" ]] || die "--hostname may be supplied only once"
      PUBLIC_HOSTNAME="$2"
      [[ -n "$PUBLIC_HOSTNAME" ]] || die "--hostname requires a public DNS hostname"
      shift 2
      ;;
    --behind-nat)
      (( ! BEHIND_NAT )) || die "--behind-nat may be supplied only once"
      BEHIND_NAT=1
      shift
      ;;
    --tf-startup)
      (($# >= 2)) || die "--tf-startup requires a path"
      TF_STARTUP="$2"
      TF_STARTUP_EXPLICIT=1
      shift 2
      ;;
    --no-start)
      START_SERVICES=0
      shift
      ;;
    --fresh-only)
      FRESH_ONLY=1
      shift
      ;;
    --report)
      (($# >= 2)) || die "--report requires a file path"
      [[ -z "$REPORT" ]] || die "--report may be supplied only once"
      REPORT="$2"
      [[ -n "$REPORT" ]] || die "--report requires a file path"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown argument: $1"
      ;;
  esac
done

command -v dirname >/dev/null 2>&1 || die "dirname is required"
BUNDLE_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
[[ -f "$BUNDLE_DIR/host-readiness.sh" ]] || die "bundle is missing host-readiness.sh"
# shellcheck source=host-readiness.sh
. "$BUNDLE_DIR/host-readiness.sh"

# One machine-readable result per run, published once by hard link. It records
# what happened; it never changes the installation, and its own failure turns a
# completed installation's status into 4 rather than undoing it.
write_report() {
  local status=$1 transaction=not_completed services=not_reached health=not_reached
  local linger=not_reached rollback=not_needed multiple=0 mode=standard tmp="" body
  set +e
  if ((status == 0)); then
    transaction=completed
    services=not_started
    if ((START_SERVICES)); then
      services=active
      health=${RELAY_HEALTH:-unchecked}
      case "${LINGER-}" in yes | no) linger=$LINGER ;; *) linger=unknown ;; esac
    fi
  elif [[ "$MUTATION" == started ]]; then
    rollback=${ROLLBACK:-incomplete}
  fi
  if ((${TF_DIRECT_HOOKS:-0} + ${TF_NESTED_HOOKS:-0} > 1)); then multiple=1; fi
  if ((FRESH_ONLY)); then mode=fresh_only; fi
  printf -v body '%s\n' \
    format=1 \
    "version=${VERSION:-unknown}" \
    "mode=$mode" \
    "transaction=$transaction" \
    "exit=$status" \
    "mutation=$MUTATION" \
    "rollback=$rollback" \
    "startup=$STARTUP_STATE" \
    "hook=$HOOK_CODE" \
    "hook_bom=${TF_BOM:-0}" \
    "hook_legacy=${TF_LEGACY:-0}" \
    "hook_multiple=$multiple" \
    "services=$services" \
    "relay_health=$health" \
    "linger=$linger"
  if tmp="$(mktemp -- "$REPORT.XXXXXX")" &&
     printf '%s' "$body" > "$tmp" &&
     sync -- "$tmp" &&
     ln -T -- "$tmp" "$REPORT"; then
    rm -f -- "$tmp"
    if sync -- "${REPORT%/*}"; then return 0; fi
    printf 'error: the installation report was published, but its directory could not be flushed: %s\n' "$REPORT" >&2
    return 1
  fi
  [[ -z "$tmp" ]] || rm -f -- "$tmp"
  if ((status == 0)); then
    printf 'error: installed, but the report could not be written: %s\n' "$REPORT" >&2
  else
    printf 'error: the installation report could not be written: %s\n' "$REPORT" >&2
  fi
  return 1
}

if [[ -n "$REPORT" ]]; then
  imp_path_ok report "$REPORT" ||
    die "--report must be an absolute path under HOME that does not exist yet, in an existing directory that is not a link and is not writable by other users"
  trap 'write_report $?' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  trap 'exit 129' HUP
fi

if ((FRESH_ONLY)); then
  [[ "$CONNECTION" == ssh ]] || die "--fresh-only requires --connection ssh"
  ((TF_STARTUP_EXPLICIT)) || die "--fresh-only requires --tf-startup FILE"
  [[ -z "$PUBLIC_HOSTNAME" ]] && ((!BEHIND_NAT && START_SERVICES)) ||
    die "--fresh-only cannot be combined with --hostname, --behind-nat or --no-start"
fi
if ! imp__missing_tools "id uname stat ls readlink mkdir tr"; then
  die "required installation commands missing:$imp__missing"
fi

[[ "$(id -u)" -ne 0 ]] || die "run this as the user who runs TinyFugue, not root or sudo"
[[ "$(uname -s)" == "Linux" ]] || die "this Imp server bundle supports Linux only"
[[ "$(uname -m)" == "x86_64" ]] || die "this Imp server bundle supports x86_64 only"

command -v sha256sum >/dev/null 2>&1 ||
  die "sha256sum is required"
command -v flock >/dev/null 2>&1 ||
  die "flock (util-linux) is required"

if ((START_SERVICES)); then
  command -v systemctl >/dev/null 2>&1 ||
    die "systemd user services are required"
fi

# Every installer run, and guided setup, serializes on one lock. An inherited fd 8
# already open on the lock file (guided setup's runner) is reused: flock on that
# open file description acquires or keeps it, while any other holder conflicts.
# fd 8 stays open, and the lock held, until this process and its children exit.
INSTALL_LOCK="$IMP_INSTALL_LOCK"
unsafe_lock() {
  printf 'error: unsafe Imp install lock path: %s\n' "$INSTALL_LOCK" >&2
  exit 76
}
lock_kind=lock-standard
if ((FRESH_ONLY)); then lock_kind=lock; fi
imp_path_ok "$lock_kind" "$INSTALL_LOCK" || unsafe_lock
(umask 077; mkdir -p -m 700 -- "${INSTALL_LOCK%/*}") 2>/dev/null || unsafe_lock
imp_path_ok "$lock_kind" "$INSTALL_LOCK" || unsafe_lock
if [[ ! -e /proc/self/fd/8 || ! /proc/self/fd/8 -ef "$INSTALL_LOCK" ]]; then
  lock_umask="$(umask)"
  umask 077
  { exec 8<>"$INSTALL_LOCK"; } 2>/dev/null || unsafe_lock
  umask "$lock_umask"
fi
[[ /proc/self/fd/8 -ef "$INSTALL_LOCK" ]] && imp_path_ok "$lock_kind" "$INSTALL_LOCK" || unsafe_lock
flock -n 8 || {
  printf 'error: another Imp installation is in progress for this user; wait for it to finish, then retry\n' >&2
  exit 75
}

VERSION_FILE="$BUNDLE_DIR/VERSION"

[[ -f "$VERSION_FILE" ]] || die "bundle is missing VERSION"
[[ -f "$BUNDLE_DIR/SHA256SUMS" ]] || die "bundle is missing SHA256SUMS"
[[ -f "$BUNDLE_DIR/capture.tf" ]] || die "bundle is missing capture.tf"
[[ -f "$BUNDLE_DIR/bin/imp-server" ]] || die "bundle is missing bin/imp-server"

bundle_version="$(tr -d '\r\n' < "$VERSION_FILE")"
[[ "$bundle_version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.+-][0-9A-Za-z.-]+)?$ ]] ||
  die "invalid bundle version: $bundle_version"
VERSION="$bundle_version"

printf 'Imp server %s: verifying the release bundle...\n' "$VERSION"
(
  cd "$BUNDLE_DIR"
  sha256sum --quiet -c SHA256SUMS
)

"$BUNDLE_DIR/bin/imp-server" bundle-check "$BUNDLE_DIR"

BUNDLE_ID=""
read -r BUNDLE_ID _ < <(sha256sum "$BUNDLE_DIR/SHA256SUMS")

[[ "$BUNDLE_ID" =~ ^[0-9a-f]{64}$ ]] ||
  die "could not identify verified server bundle"

DATA_DIR="$HOME/.local/share/imp"
RELEASES_DIR="$DATA_DIR/releases"
RELEASE_DIR="$RELEASES_DIR/$VERSION"
CURRENT_LINK="$DATA_DIR/current"

CONFIG_DIR="$HOME/.config/imp"
STATE_DIR="$HOME/.local/state/imp"
BIN_DIR="$HOME/.local/bin"
SYSTEMD_DIR="$HOME/.config/systemd/user"

ACTION_LINK="$BIN_DIR/imp-action-consumer"
FEED_WATCH_LINK="$BIN_DIR/imp-feed-watch"
DIRECT_WSS_LINK="$BIN_DIR/imp-direct-wss"

# Missing one expected file is not evidence of a fresh installation.
EXISTING_INSTALL=0
SERVICE_STATE_UNKNOWN=0
if ((!FRESH_ONLY)); then
  imp_footprint standard
  case "$IMP_FOOTPRINT" in
    present) EXISTING_INSTALL=1 ;;
    # Standard --no-start without systemd keeps its historical classification.
    unknown) if command -v systemctl >/dev/null 2>&1; then SERVICE_STATE_UNKNOWN=1; fi ;;
  esac

  if ((EXISTING_INSTALL)); then
    printf '\nExisting installation found. For a routine upgrade, keep your current desktop connection; no new pairing is needed.\n'
  elif ((SERVICE_STATE_UNKNOWN)); then
    printf '\nCould not determine whether Imp services already exist.\n'
  else
    printf '\nFresh installation for the current user. Run this from the account that runs TinyFugue.\n'
  fi
fi

if [[ -z "$CONNECTION" ]] && ((!EXISTING_INSTALL)); then
  if ((SERVICE_STATE_UNKNOWN)) || [[ ! -t 0 || ! -t 1 ]]; then
    die "specify --connection ssh|direct|none; a fresh connection mode cannot be chosen non-interactively or with unknown user-service state"
  fi
  printf '\nHow will the Imp desktop connect?\n\n'
  printf '1. SSH (use the server login you already have; no public Imp endpoint)\n'
  printf '2. Direct WSS (requires a public hostname, network setup and sudo for the public edge)\n'
  printf '3. Install only / configure later (do not set up Direct access)\n'
  read -r -p 'Choice [1-3]: ' choice || die "connection selection interrupted"
  case "$choice" in
    1) CONNECTION=ssh ;;
    2) CONNECTION=direct ;;
    3) CONNECTION=none ;;
    *) die "choose 1, 2, or 3, or rerun with --connection ssh|direct|none" ;;
  esac
fi
if [[ "$CONNECTION" == direct ]]; then
  if [[ -e "$CONFIG_DIR/gateway.env" || -L "$CONFIG_DIR/gateway.env" ]]; then
    printf '\nExisting Direct credential found. This run will not pair again or change its public hostname.\n'
  else
    printf '\nDirect setup needs a public DNS hostname you control and may ask for sudo.\n'
  fi
  ((START_SERVICES)) || die "--connection direct cannot be combined with --no-start"
  if [[ -z "$PUBLIC_HOSTNAME" && -t 0 && -t 1 ]]; then
    read -r -p 'Public hostname: ' PUBLIC_HOSTNAME || die "hostname selection interrupted"
  fi
  [[ -n "$PUBLIC_HOSTNAME" ]] || die "--connection direct requires --hostname HOST"
  PUBLIC_HOSTNAME="${PUBLIC_HOSTNAME,,}"
  "$BUNDLE_DIR/bin/imp-server" direct-edge hostname "$PUBLIC_HOSTNAME"
elif [[ -n "$PUBLIC_HOSTNAME" ]]; then
  die "--hostname is supported only with --connection direct"
fi
if ((BEHIND_NAT)) && [[ "$CONNECTION" != direct ]]; then
  die "--behind-nat is supported only with --connection direct"
fi

if [[ ! -e "$TF_STARTUP" && ! -L "$TF_STARTUP" ]] && ((!TF_STARTUP_EXPLICIT)); then
  if [[ -t 0 && -t 1 ]]; then
    printf '\nDefault TinyFugue startup file does not exist: %s\n' "$TF_STARTUP"
    printf 'Check how you normally launch TinyFugue; if it uses -fFILE, enter that file.\n'
    read -r -p 'Enter an existing TinyFugue startup file: ' TF_STARTUP ||
      die "TinyFugue startup selection interrupted"
    case "$TF_STARTUP" in '~/'*) TF_STARTUP="$HOME/${TF_STARTUP:2}" ;; esac
  else
    die "default TinyFugue startup file does not exist: $TF_STARTUP; use --tf-startup FILE for an existing startup file"
  fi
fi
[[ -f "$TF_STARTUP" ]] || die "TinyFugue startup must be an existing regular file: $TF_STARTUP"
[[ -O "$TF_STARTUP" && -r "$TF_STARTUP" && -w "$TF_STARTUP" ]] ||
  die "TinyFugue startup must be owned by the current user, readable and writable: $TF_STARTUP"
if ((FRESH_ONLY)); then
  [[ ! -L "$TF_STARTUP" ]] ||
    die "TinyFugue startup path is a symbolic link; choose the file it points to: $TF_STARTUP"
  imp_path_ok startup "$TF_STARTUP" ||
    die "TinyFugue startup must be an absolute path whose directories are not links and are not writable by other users: $TF_STARTUP"
  # Re-evaluated here, under the lock held on fd 8, independently of any earlier check.
  fresh_verdict="$(imp_fresh_verdict_locked 8)"
  if [[ "$fresh_verdict" != eligible ]]; then
    printf 'error: fresh-only installation refused: %s\n' "$fresh_verdict" >&2
    if [[ "$fresh_verdict" == lock_not_held ]]; then exit 75; fi
    exit 3
  fi
  printf '\nFresh installation for the current user. Run this from the account that runs TinyFugue.\n'
elif [[ -L "$TF_STARTUP" ]]; then
  printf '\nTinyFugue startup file is a link; Imp will edit: %q\n' "$(readlink -f -- "$TF_STARTUP")"
fi

printf '\nTinyFugue startup file: %q\n' "$TF_STARTUP"
printf 'Imp will check where its capture hook belongs. Only your normal TinyFugue launcher determines which file it actually loads.\n'

LOAD_LINE='/load ~/.config/imp/capture.tf'
TF_DIRECT_HOOKS=0
TF_EXACT_HOOK=0
TF_NESTED_HOOKS=0
TF_UNCERTAIN=0
TF_BOM=0
TF_LEGACY=0
TF_INCLUDES=()
TF_NEWLINE=$'\n'
# shortcut: inspect only one level of literal /load paths; complex TF programs need operator review.
inspect_tf_startup() {
  local file="$1" depth="$2" line first=1 include
  while IFS= read -r line || [[ -n "$line" ]]; do
    if ((!depth)) && [[ "${line%$'\r'}" == "$LOAD_LINE" ]]; then TF_EXACT_HOOK=1; fi
    if ((first)); then
      if [[ "$line" == $'\xef\xbb\xbf'* ]]; then TF_BOM=1; TF_UNCERTAIN=1; fi
      if ((!depth)) && [[ "$line" == *$'\r' ]]; then TF_NEWLINE=$'\r\n'; fi
      line="${line#$'\xef\xbb\xbf'}"
      first=0
    fi
    line="${line%$'\r'}"
    # TF checks column-zero comments before stripping whitespace (src/command.c).
    case "$line" in ';'*|'#'*) continue ;; esac
    line="${line#"${line%%[![:space:]]*}"}"
    case "$line" in
      '') continue ;;
      /eval|/eval[[:space:]]*|/require|/require[[:space:]]*) TF_UNCERTAIN=1; continue ;;
      /*) ;;
      *) TF_LEGACY=1; TF_UNCERTAIN=1; continue ;;
    esac
    if [[ "$line" == /load[[:space:]]* ]]; then
      include="${line#/load}"
      include="${include#"${include%%[![:space:]]*}"}"
      case "$include" in
        '~/'*) include="$HOME/${include:2}" ;;
        /*) ;;
        *) TF_UNCERTAIN=1; continue ;;
      esac
      if [[ "$include" == "$CONFIG_DIR/capture.tf" || "$include" -ef "$CONFIG_DIR/capture.tf" ]]; then
        if ((depth)); then
          TF_NESTED_HOOKS=$((TF_NESTED_HOOKS + 1))
        else
          TF_DIRECT_HOOKS=$((TF_DIRECT_HOOKS + 1))
        fi
      elif ((depth)) || [[ ! -f "$include" || ! -r "$include" ]]; then
        TF_UNCERTAIN=1
      else
        TF_INCLUDES+=("$include")
      fi
    fi
  done < "$file"
}
inspect_tf_startup "$TF_STARTUP" 0
for include in "${TF_INCLUDES[@]}"; do inspect_tf_startup "$include" 1; done

DIRECT_HAS_CREDENTIAL=0
if [[ -e "$CONFIG_DIR/gateway.env" || -L "$CONFIG_DIR/gateway.env" ]]; then
  DIRECT_HAS_CREDENTIAL=1
fi
if [[ "$CONNECTION" == direct ]] && ((!DIRECT_HAS_CREDENTIAL)); then
  if ((BEHIND_NAT)); then
    DIRECT_EDGE_OPTIONS=(--behind-nat)
    "$BUNDLE_DIR/bin/imp-server" direct-edge dns "$PUBLIC_HOSTNAME" "${DIRECT_EDGE_OPTIONS[@]}"
  elif preflight="$("$BUNDLE_DIR/bin/imp-server" direct-edge preflight "$PUBLIC_HOSTNAME")"; then
    case "$preflight" in
      direct) ;;
      nat-mismatch\ *|nat-no-public\ *)
        nat_address="${preflight#* }"
        if [[ "$preflight" == nat-mismatch\ * ]]; then
          printf '\n%s resolves to %s, but that address is not assigned\ndirectly to this machine.\n' "$PUBLIC_HOSTNAME" "$nat_address"
        else
          printf '\n%s resolves to %s; this machine has no public interface address.\n' "$PUBLIC_HOSTNAME" "$nat_address"
        fi
        [[ -t 0 && -t 1 ]] ||
          die "Direct preflight requires an interactive topology decision; rerun from a terminal"
        printf '\nA router/NAT or another external network topology may explain this.\nIs TCP port 443 forwarded to this machine?\n\n1. Yes, TCP 443 is forwarded here; use NAT / port-forwarded Direct\n2. No, stop and check DNS/network configuration\n'
        read -r -p 'Choice [2]: ' nat_choice || die "NAT selection interrupted"
        [[ "$nat_choice" == 1 ]] || die "Direct stopped; check DNS/network configuration and TCP 443 forwarding"
        BEHIND_NAT=1
        DIRECT_EDGE_OPTIONS=(--behind-nat)
        "$BUNDLE_DIR/bin/imp-server" direct-edge dns "$PUBLIC_HOSTNAME" "${DIRECT_EDGE_OPTIONS[@]}"
        ;;
      *) die "unexpected Direct preflight result; check the server bundle and rerun" ;;
    esac
  else
    die "Direct preflight failed; verify DNS and iproute2 ('ip -j address show scope global'), correct the reported error, and rerun"
  fi
  [[ -t 0 && -t 1 ]] || die "new Direct provisioning requires interactive stdin and stdout; rerun from a terminal"
  if ((BEHIND_NAT)); then
    PUBLIC_VERIFY_OPTIONS=(--verify-via-loopback)
  fi
fi

if [[ -e "$CURRENT_LINK" && ! -L "$CURRENT_LINK" ]]; then
  die "$CURRENT_LINK exists but is not a symlink"
fi

# Only this install's runtime, or its previous .venv layout, may be migrated.
for link in "$ACTION_LINK" "$FEED_WATCH_LINK" "$DIRECT_WSS_LINK"; do
  name="${link##*/}"
  if [[ -e "$link" && ! -L "$link" ]]; then
    die "$link exists but is not a symlink"
  fi
  if [[ -L "$link" ]]; then
    target="$(readlink "$link")"
    [[ "$target" == "$CURRENT_LINK/bin/$name" || "$target" == "$CURRENT_LINK/.venv/bin/$name" ]] ||
      die "$link points somewhere other than this install's runtime"
  fi
done

# Fresh-only rollback evidence: which directories this run creates (deepest first,
# so rollback can remove them in order) and the startup file's exact content.
FRESH_CREATED=()
FRESH_EVIDENCE=""
FRESH_WANTS_EXISTED=0
STARTUP_PRE_SHA=""
NEXT_LINK=""
STANDARD_RETAINED=0
EDGE_RESTORATION_UNCERTAIN=0
if ((FRESH_ONLY)); then
  if [[ -d "$SYSTEMD_DIR/default.target.wants" ]]; then FRESH_WANTS_EXISTED=1; fi
  for dir in "$RELEASES_DIR" "$DATA_DIR" "$HOME/.local/share" \
    "$SYSTEMD_DIR/default.target.wants" "$SYSTEMD_DIR" "$HOME/.config/systemd" \
    "$CONFIG_DIR" "$HOME/.config" "$STATE_DIR" "$BIN_DIR"; do
    if [[ ! -e "$dir" && ! -L "$dir" ]]; then FRESH_CREATED+=("$dir"); fi
  done
  STARTUP_PRE_SHA="$(sha256sum < "$TF_STARTUP")" ||
    die "could not record the TinyFugue startup file before installation"
elif [[ -n "$REPORT" ]]; then
  for dir in "$RELEASES_DIR" "$CONFIG_DIR" "$STATE_DIR" "$BIN_DIR" "$SYSTEMD_DIR"; do
    if [[ ! -d "$dir" ]]; then STANDARD_RETAINED=1; fi
  done
  for dir in "$CONFIG_DIR" "$STATE_DIR"; do
    if [[ -d "$dir" && "$(stat -Lc '%a' -- "$dir")" != 700 ]]; then STANDARD_RETAINED=1; fi
  done
fi

install_directories() {
  MUTATION=started
  mkdir -p "$RELEASES_DIR" "$CONFIG_DIR" "$STATE_DIR" "$BIN_DIR" "$SYSTEMD_DIR"
  chmod 700 "$CONFIG_DIR" "$STATE_DIR"
}
if ((!FRESH_ONLY)); then install_directories; fi

FILES_BACKUP_DIR="$DATA_DIR/.install-backup.$$"
OLD_CURRENT=""
RELEASE_PLACED=0
RELEASE_CREATING=0
CURRENT_SWITCHED=0
FILES_BACKUP_READY=0
TF_STARTUP_CHANGED=0
TF_STARTUP_BACKUP=""

RELAY_WAS_ACTIVE=0
FEED_WAS_ACTIVE=0
GATEWAY_WAS_ACTIVE=0
RELAY_WAS_ENABLED=0
FEED_WAS_ENABLED=0
GATEWAY_WAS_ENABLED=0
GATEWAY_CONNECTION_CHANGED=0
SSH_CONNECTION_COMMITTED=0
FRESH_SERVICES_TOUCHED=0
commit_status=0
EDGE_PENDING=0
EDGE_TRANSACTION_OPTIONS=()
DIRECT_PROVISIONING_STARTED=0
TARGET_UID="$(id -u)"

backup_path() {
  local source="$1"
  local key="$2"

  if [[ -e "$source" || -L "$source" ]]; then
    cp -a -- "$source" "$FILES_BACKUP_DIR/$key"
  fi
}

restore_path() {
  local target="$1"
  local key="$2"

  rm -f -- "$target" || return

  if [[ -e "$FILES_BACKUP_DIR/$key" ||
        -L "$FILES_BACKUP_DIR/$key" ]]; then
    cp -a -- "$FILES_BACKUP_DIR/$key" "$target"
  fi
}

verify_release_runtime() {
  local release="$1"
  local expected_bundle_id="$2"
  local actual_bundle_id=""

  [[ -f "$release/BUNDLE_SHA256" ]] ||
    die "existing Imp release is missing its bundle identity: $release"

  actual_bundle_id="$(tr -d '\r\n' < "$release/BUNDLE_SHA256")"

  [[ "$actual_bundle_id" == "$expected_bundle_id" ]] ||
    die "Imp release $VERSION already exists from a different bundle"

  [[ -x "$release/bin/imp-server" ]] ||
    die "Imp release is missing its runtime: $release"

  "$release/bin/imp-server" runtime-check "$VERSION"
}

if [[ -L "$CURRENT_LINK" ]]; then
  OLD_CURRENT="$(readlink "$CURRENT_LINK")"
fi

# --no-start still needs the incoming gateway state to select retained Direct migration.
if ((!FRESH_ONLY)) && command -v systemctl >/dev/null 2>&1; then
  if systemctl --user is-active --quiet imp-relay.service; then
    RELAY_WAS_ACTIVE=1
  fi

  if systemctl --user is-active --quiet imp-feed.service; then
    FEED_WAS_ACTIVE=1
  fi

  if systemctl --user is-active --quiet imp-gateway.service; then
    GATEWAY_WAS_ACTIVE=1
  fi

  if systemctl --user is-enabled --quiet imp-relay.service; then
    RELAY_WAS_ENABLED=1
  fi

  if systemctl --user is-enabled --quiet imp-feed.service; then
    FEED_WAS_ENABLED=1
  fi

  if systemctl --user is-enabled --quiet imp-gateway.service; then
    GATEWAY_WAS_ENABLED=1
  fi
fi

# Fresh-only: the startup file must hold exactly its pre-install bytes.
startup_matches_pre() {
  local actual
  imp_path_ok startup "$TF_STARTUP" &&
    actual="$(sha256sum < "$TF_STARTUP" 2>/dev/null)" && [[ "$actual" == "$STARTUP_PRE_SHA" ]]
}

# Fresh-only: every unit must be gone from the user manager after the unit files were removed.
fresh_units_absent() {
  local unit
  systemctl --user daemon-reload && systemctl --user show-environment >/dev/null || return 1
  for unit in imp-relay.service imp-feed.service imp-gateway.service; do
    [[ "$(imp_fresh_unit_state "$unit")" == absent ]] || return 1
  done
}

verify_fresh_rollback() {
  local dir
  # The release and both backups must survive a failed final proof.
  if ((RELEASE_PLACED)) && [[ -e "$RELEASE_DIR" || -L "$RELEASE_DIR" ]]; then
    mv -T -- "$RELEASE_DIR" "$FRESH_EVIDENCE/release" || return 1
  fi
  if ((FRESH_WANTS_EXISTED)) && [[ ! -d "$SYSTEMD_DIR/default.target.wants" ]]; then return 1; fi
  for dir in "${FRESH_CREATED[@]}"; do
    if [[ -e "$dir" || -L "$dir" ]]; then rmdir -- "$dir" || return 1; fi
  done
  imp_footprint
  [[ "$IMP_FOOTPRINT" == absent ]] || return 1

  if [[ -n "$TF_STARTUP_BACKUP" ]]; then rm -f -- "$TF_STARTUP_BACKUP" || return 1; fi
  if [[ -n "$FRESH_EVIDENCE" ]]; then rm -rf -- "$FRESH_EVIDENCE" || return 1; fi
}

# Publish the report (if requested) exactly once, then exit. A report failure after a
# completed installation exits 4; it never undoes the installation.
finish() {
  if [[ -n "$REPORT" ]] && ! write_report "$1" && (($1 == 0)); then
    exit 4
  fi
  exit "$1"
}

cleanup() {
  status=$?
  set +e
  # A recorded SSH commit interruption remains authoritative through trap restoration.
  if ((commit_status != 0)); then status=$commit_status; fi
  trap - EXIT
  trap '' INT TERM HUP PIPE
  if ((FRESH_ONLY)) && [[ "$MUTATION" == none ]]; then finish "$status"; fi
  restoration_failed=0
  service_restoration_failed=0
  edge_restoration_failed=0

  if ((status != 0)); then
    if ((EDGE_PENDING)); then
      if ! "$BUNDLE_DIR/bin/imp-server" direct-edge rollback "$TARGET_UID" "${EDGE_TRANSACTION_OPTIONS[@]}"; then
        edge_restoration_failed=1
        printf 'error: public-edge restoration failed; inspect imp-caddy.service before retrying\n' >&2 || true
      fi
    fi
    # The child may have handed off its token before a pending parent signal runs.
    # Presence also retains malformed/incomplete state for recovery; never inspect its contents here.
    if ((DIRECT_PROVISIONING_STARTED)) &&
       [[ -e "$CONFIG_DIR/gateway.env" || -L "$CONFIG_DIR/gateway.env" ]]; then
      printf 'error: Direct provisioning may have handed off a credential; local installation retained, public-edge recovery required\n' >&2 || true
      printf 'Inspect imp-direct-wss status and the public edge before retrying; do not rotate implicitly.\n' >&2 || true
      ROLLBACK=retained
      if ((edge_restoration_failed)); then ROLLBACK=incomplete; fi
      if ! rm -rf -- "$FILES_BACKUP_DIR"; then
        ROLLBACK=incomplete
        printf 'warning: could not remove installer backups at %s\n' "$FILES_BACKUP_DIR" >&2 || true
      fi
      finish "$status"
    fi
    if ((FRESH_SERVICES_TOUCHED)); then
      for unit in imp-relay.service imp-feed.service; do
        systemctl --user disable "$unit" || service_restoration_failed=1
        systemctl --user stop "$unit" || service_restoration_failed=1
      done
      systemctl --user reset-failed imp-relay.service imp-feed.service || true
    fi
    if ((CURRENT_SWITCHED)); then
      if [[ -n "$OLD_CURRENT" ]]; then
        rollback_link="$DATA_DIR/.current.rollback.$$"
        rm -f -- "$rollback_link" &&
          ln -s "$OLD_CURRENT" "$rollback_link" &&
          mv -Tf -- "$rollback_link" "$CURRENT_LINK" || restoration_failed=1
      else
        rm -f -- "$CURRENT_LINK" || restoration_failed=1
      fi
    fi

    if ((RELEASE_PLACED && !FRESH_ONLY && !restoration_failed)); then
      rm -rf -- "$RELEASE_DIR" || restoration_failed=1
    fi

    if ((FRESH_ONLY)); then
      if [[ -n "$NEXT_LINK" ]]; then rm -f -- "$NEXT_LINK" || restoration_failed=1; fi
    elif { ((RELEASE_CREATING && !RELEASE_PLACED)) && [[ -e "$RELEASE_DIR" ]]; } ||
         { [[ -n "$NEXT_LINK" ]] &&
           { [[ -L "$NEXT_LINK" ]] ||
             [[ "$OLD_CURRENT" != "$RELEASE_DIR" && -L "$CURRENT_LINK" &&
                "$(readlink -- "$CURRENT_LINK")" == "$RELEASE_DIR" ]]; }; }; then
      restoration_failed=1
    fi

    if ((FILES_BACKUP_READY)); then
      restore_path "$ACTION_LINK" action-consumer || restoration_failed=1
      restore_path "$FEED_WATCH_LINK" feed-watch || restoration_failed=1
      restore_path "$CONFIG_DIR/capture.tf" capture.tf || restoration_failed=1
      restore_path "$SYSTEMD_DIR/imp-relay.service" imp-relay.service || restoration_failed=1
      restore_path "$SYSTEMD_DIR/imp-feed.service" imp-feed.service || restoration_failed=1
      restore_path "$SYSTEMD_DIR/imp-gateway.service" imp-gateway.service || restoration_failed=1
      restore_path "$DIRECT_WSS_LINK" direct-wss || restoration_failed=1
    fi

    if ((TF_STARTUP_CHANGED)); then
      STARTUP_STATE=unknown
      if [[ -n "$TF_STARTUP_BACKUP" && -f "$TF_STARTUP_BACKUP" ]] &&
         { ((!FRESH_ONLY)) || imp_path_ok startup "$TF_STARTUP"; } &&
         cp -p -- "$TF_STARTUP_BACKUP" "$TF_STARTUP"; then
        if ((FRESH_ONLY)); then
          if startup_matches_pre; then STARTUP_STATE=restored; else restoration_failed=1; fi
        elif rm -f -- "$TF_STARTUP_BACKUP"; then
          STARTUP_STATE=restored
        else
          restoration_failed=1
        fi
      else
        restoration_failed=1
      fi
    elif ((FRESH_ONLY)) && ! startup_matches_pre; then
      STARTUP_STATE=unknown
      restoration_failed=1
    elif ((!FRESH_ONLY)) && [[ -n "$TF_STARTUP_BACKUP" && -e "$TF_STARTUP_BACKUP" ]]; then
      restoration_failed=1
    fi

    if ((!FRESH_ONLY && CURRENT_SWITCHED && START_SERVICES)); then
      printf 'Restoring previous Imp installation after failed activation...\n' >&2 || true

      systemctl --user daemon-reload || service_restoration_failed=1
      systemctl --user reset-failed \
        imp-relay.service \
        imp-feed.service \
        imp-gateway.service || true

      if ((RELAY_WAS_ENABLED)); then
        systemctl --user enable imp-relay.service || service_restoration_failed=1
      else
        systemctl --user disable imp-relay.service || service_restoration_failed=1
      fi

      if ((FEED_WAS_ENABLED)); then
        systemctl --user enable imp-feed.service || service_restoration_failed=1
      else
        systemctl --user disable imp-feed.service || service_restoration_failed=1
      fi

      if ((RELAY_WAS_ACTIVE)); then
        systemctl --user restart imp-relay.service || service_restoration_failed=1
      else
        systemctl --user stop imp-relay.service || service_restoration_failed=1
      fi

      if ((FEED_WAS_ACTIVE)); then
        systemctl --user restart imp-feed.service || service_restoration_failed=1
      else
        systemctl --user stop imp-feed.service || service_restoration_failed=1
      fi

      if ((GATEWAY_CONNECTION_CHANGED && !SSH_CONNECTION_COMMITTED)); then
        if ((GATEWAY_WAS_ENABLED)); then
          systemctl --user enable imp-gateway.service || service_restoration_failed=1
        else
          systemctl --user disable imp-gateway.service || service_restoration_failed=1
        fi
        if ((GATEWAY_WAS_ACTIVE)); then
          systemctl --user restart imp-gateway.service || service_restoration_failed=1
        else
          systemctl --user stop imp-gateway.service || service_restoration_failed=1
        fi
      elif ((GATEWAY_WAS_ACTIVE && !SSH_CONNECTION_COMMITTED)); then
        systemctl --user restart imp-gateway.service || service_restoration_failed=1
      fi
    fi
    if ((FRESH_ONLY && !restoration_failed && !service_restoration_failed)); then
      if ! fresh_units_absent; then
        service_restoration_failed=1
      elif ! verify_fresh_rollback; then
        restoration_failed=1
      fi
    fi
  elif ((FRESH_ONLY)) && [[ -n "$FRESH_EVIDENCE" ]]; then
    rm -rf -- "$FRESH_EVIDENCE" ||
      printf 'warning: could not remove installer backups at %s\n' "$FRESH_EVIDENCE" >&2 || true
  fi

  if ((restoration_failed)); then
    printf 'error: filesystem restoration incomplete; rollback backups retained at %s\n' "$FILES_BACKUP_DIR" >&2 || true
  elif ((service_restoration_failed)); then
    printf 'error: could not confirm previous user-service state; check the units before retrying. Rollback backups retained at %s\n' "$FILES_BACKUP_DIR" >&2 || true
  elif ((!FRESH_ONLY)) && [[ -d "$FILES_BACKUP_DIR" ]]; then
    rm -rf -- "$FILES_BACKUP_DIR" || {
      restoration_failed=1
      printf 'warning: could not remove installer backups at %s\n' "$FILES_BACKUP_DIR" >&2 || true
    }
  fi

  if ((status != 0)); then
    if ((restoration_failed || edge_restoration_failed)); then
      ROLLBACK=incomplete
    elif ((service_restoration_failed)); then
      ROLLBACK=services_unconfirmed
    elif ((STANDARD_RETAINED || SSH_CONNECTION_COMMITTED)); then
      ROLLBACK=retained
    elif ((EDGE_RESTORATION_UNCERTAIN)); then
      ROLLBACK=incomplete
    else
      ROLLBACK=complete
    fi
    if ((FRESH_ONLY)) && [[ "$ROLLBACK" != complete && -n "$FRESH_EVIDENCE" ]]; then
      printf 'error: fresh installation rollback could not be verified; evidence retained at %s\n' "$FRESH_EVIDENCE" >&2 || true
    fi
  fi

  finish "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

if ((FRESH_ONLY)); then
  MUTATION=started
  FRESH_EVIDENCE="$(mktemp -d -- "$HOME/.imp-install-rollback.XXXXXXXX")"
  FILES_BACKUP_DIR="$FRESH_EVIDENCE/files"
  umask 077
  install_directories
  mkdir -p -- "$SYSTEMD_DIR/default.target.wants"
fi

if [[ -e "$RELEASE_DIR" ]]; then
  [[ -d "$RELEASE_DIR" ]] ||
    die "Imp release path exists but is not a directory: $RELEASE_DIR"

  printf 'Reusing existing Imp server runtime at %s...\n' "$RELEASE_DIR"
  verify_release_runtime "$RELEASE_DIR" "$BUNDLE_ID"
else
  printf 'Installing Imp server runtime at %s...\n' "$RELEASE_DIR"

  RELEASE_CREATING=1
  if ((FRESH_ONLY)); then RELEASE_PLACED=1; fi
  mkdir -p "$RELEASE_DIR"
  RELEASE_PLACED=1

  # cp -a preserves the hardlinked role aliases; validation runs on the installed copy.
  cp -a -- "$BUNDLE_DIR/bin" "$RELEASE_DIR/bin"
  cp "$VERSION_FILE" "$RELEASE_DIR/VERSION"
  printf '%s\n' "$BUNDLE_ID" > "$RELEASE_DIR/BUNDLE_SHA256"

  verify_release_runtime "$RELEASE_DIR" "$BUNDLE_ID"
  printf 'Imp runtime verified at %s\n' "$VERSION"
fi

NEXT_LINK="$DATA_DIR/.current.$$"
rm -f -- "$NEXT_LINK"
ln -s "$RELEASE_DIR" "$NEXT_LINK"
if ((FRESH_ONLY)); then CURRENT_SWITCHED=1; fi
mv -Tf -- "$NEXT_LINK" "$CURRENT_LINK"
CURRENT_SWITCHED=1
NEXT_LINK=""

rm -rf -- "$FILES_BACKUP_DIR"
mkdir -p "$FILES_BACKUP_DIR"

backup_path "$ACTION_LINK" action-consumer
backup_path "$FEED_WATCH_LINK" feed-watch
backup_path "$DIRECT_WSS_LINK" direct-wss

backup_path "$CONFIG_DIR/capture.tf" capture.tf
backup_path "$SYSTEMD_DIR/imp-relay.service" imp-relay.service
backup_path "$SYSTEMD_DIR/imp-feed.service" imp-feed.service
backup_path "$SYSTEMD_DIR/imp-gateway.service" imp-gateway.service

FILES_BACKUP_READY=1

ln -sfn \
  "$CURRENT_LINK/bin/imp-action-consumer" \
  "$ACTION_LINK"
ln -sfn \
  "$CURRENT_LINK/bin/imp-feed-watch" \
  "$FEED_WATCH_LINK"
ln -sfn \
  "$CURRENT_LINK/bin/imp-direct-wss" \
  "$DIRECT_WSS_LINK"

install -m 600 \
  "$BUNDLE_DIR/capture.tf" \
  "$CONFIG_DIR/capture.tf"

for unit in imp-relay.service imp-feed.service imp-gateway.service; do
  install -m 644 \
    "$BUNDLE_DIR/systemd/$unit" \
    "$SYSTEMD_DIR/$unit"
done

if ((TF_EXACT_HOOK)); then
  TF_STATUS='already exact; preserved without moving or rewriting'
  HOOK_CODE=exact
elif ((TF_DIRECT_HOOKS)); then
  TF_STATUS='existing hook preserved; no duplicate added'
  HOOK_CODE=existing
elif ((TF_NESTED_HOOKS)); then
  TF_STATUS='nested hook preserved; no duplicate added'
  HOOK_CODE=nested
elif ((TF_UNCERTAIN)); then
  TF_STATUS='load order not established; manual integration required'
  HOOK_CODE=review
else
  TF_STARTUP_BACKUP="$(mktemp "${TF_STARTUP}.imp-backup.XXXXXXXX")"
  cp -p -- "$TF_STARTUP" "$TF_STARTUP_BACKUP"
  TF_STARTUP_CHANGED=1
  STARTUP_STATE=modified
  { printf '%s%s' "$LOAD_LINE" "$TF_NEWLINE"; cat -- "$TF_STARTUP_BACKUP"; } > "$TF_STARTUP"
  chmod --reference="$TF_STARTUP_BACKUP" -- "$TF_STARTUP"
  TF_STATUS='inserted before original startup commands'
  HOOK_CODE=inserted
  printf 'Backup: %s\n' "$TF_STARTUP_BACKUP"
fi

if ((START_SERVICES)); then
  printf 'Installing Imp systemd user services...\n'

  systemctl --user daemon-reload
  if ((FRESH_ONLY)); then
    FRESH_SERVICES_TOUCHED=1
    systemctl --user reset-failed imp-relay.service imp-feed.service || true
  else
    systemctl --user reset-failed imp-relay.service imp-feed.service imp-gateway.service || true
  fi

  systemctl --user enable \
    imp-relay.service \
    imp-feed.service

  # restart also starts inactive units, and guarantees an upgrade actually
  # begins using the runtime selected by the new current symlink.
  systemctl --user restart imp-relay.service
  systemctl --user restart imp-feed.service

  if ((GATEWAY_WAS_ACTIVE)) && [[ "$CONNECTION" != ssh ]]; then
    systemctl --user restart imp-gateway.service
  fi

  systemctl --user is-active --quiet imp-relay.service ||
    die "imp-relay.service did not become active"

  systemctl --user is-active --quiet imp-feed.service ||
    die "imp-feed.service did not become active"

  if ((GATEWAY_WAS_ACTIVE)) && [[ "$CONNECTION" != ssh ]]; then
    systemctl --user is-active --quiet imp-gateway.service ||
      die "imp-gateway.service did not become active"
  fi

  RELAY_HEALTH=unchecked
  if command -v curl >/dev/null 2>&1; then
    if relay_http="$(curl -q --noproxy '*' --max-time 2 --silent --output /dev/null \
      --write-out '%{http_code}' http://127.0.0.1:8787/healthz)" && [[ "$relay_http" == 200 ]]; then
      RELAY_HEALTH=answered
    else
      RELAY_HEALTH=unavailable
    fi
  fi

  LINGER=unknown
  if command -v loginctl >/dev/null 2>&1; then
    LINGER="$(loginctl show-user "$TARGET_UID" -p Linger --value 2>/dev/null || true)"
  fi
fi

# Fresh-only proved under the lock that no gateway unit or Direct edge exists, so it
# runs no gateway retirement and no direct-edge helper (which may use sudo).
if [[ "$CONNECTION" == ssh ]] && ((START_SERVICES && !FRESH_ONLY)); then
  GATEWAY_CONNECTION_CHANGED=1
  systemctl --user stop imp-gateway.service
  systemctl --user disable imp-gateway.service
  edge_hostname="$("$BUNDLE_DIR/bin/imp-server" direct-edge owned-hostname "$TARGET_UID")"
  if [[ -n "$edge_hostname" ]]; then
    printf 'Switching to SSH may ask for sudo to turn off the existing Imp public edge; its credential is kept.\n'
  fi
  EDGE_PENDING=1
  "$BUNDLE_DIR/bin/imp-server" direct-edge disable "$TARGET_UID"
  # Defer interruptions through child-result reconciliation against durable owned state.
  commit_signal=0
  trap '((commit_signal != 0)) || commit_signal=$((commit_status != 0 ? commit_status : 130))' INT
  trap '((commit_signal != 0)) || commit_signal=$((commit_status != 0 ? commit_status : 143))' TERM
  trap '((commit_signal != 0)) || commit_signal=$((commit_status != 0 ? commit_status : 129))' HUP
  "$BUNDLE_DIR/bin/imp-server" direct-edge commit "$TARGET_UID" || commit_status=$?
  if ((commit_status != 0)); then
    # Establish inherited protection before creating any reconciliation process.
    trap '' INT TERM HUP
    ((commit_signal != 0)) || commit_signal=$commit_status
  fi
  if ((commit_status == 0)) ||
     { [[ -n "$edge_hostname" ]] &&
       "$BUNDLE_DIR/bin/imp-server" direct-edge ssh-committed "$edge_hostname" "$TARGET_UID"; }; then
    SSH_CONNECTION_COMMITTED=1
    EDGE_PENDING=0
  fi
  ((commit_signal == 0)) || commit_status=$commit_signal
  trap 'exit 130' INT
  trap 'exit 143' TERM
  trap 'exit 129' HUP
  ((commit_status == 0)) || exit "$commit_status"
elif [[ "$CONNECTION" == direct ]] && ((!DIRECT_HAS_CREDENTIAL)); then
  IFS= read -r edge_transaction < /proc/sys/kernel/random/uuid ||
    die "could not obtain a Direct installer transaction identity"
  EDGE_TRANSACTION_OPTIONS=(--transaction "$edge_transaction")
  EDGE_PENDING=1
  # A successful rollback does not attest that package/stock-unit state was restored.
  EDGE_RESTORATION_UNCERTAIN=1
  "$BUNDLE_DIR/bin/imp-server" direct-edge enable "$PUBLIC_HOSTNAME" "$TARGET_UID" "${DIRECT_EDGE_OPTIONS[@]}" "${EDGE_TRANSACTION_OPTIONS[@]}"
  if [[ -e "$CONFIG_DIR/gateway.env" || -L "$CONFIG_DIR/gateway.env" ]]; then
    die "a Direct credential appeared during edge preparation; preserved without a verified token handoff"
  fi
  # Credentials and their one-time terminal output belong exclusively to this command.
  DIRECT_PROVISIONING_STARTED=1
  "$DIRECT_WSS_LINK" setup --public-url "wss://$PUBLIC_HOSTNAME/state" "${PUBLIC_VERIFY_OPTIONS[@]}"
  "$BUNDLE_DIR/bin/imp-server" direct-edge commit "$TARGET_UID" "${EDGE_TRANSACTION_OPTIONS[@]}"
  EDGE_PENDING=0
elif [[ "$CONNECTION" != ssh ]] && ((EXISTING_INSTALL)) &&
     { [[ "$CONNECTION" == direct ]] || ((GATEWAY_WAS_ENABLED || GATEWAY_WAS_ACTIVE)); }; then
  # Keep assignment outside a condition so ownership/query failures abort the install.
  edge_migration="$("$BUNDLE_DIR/bin/imp-server" direct-edge migration-needed "$TARGET_UID")"
  case "$edge_migration" in
    yes)
      printf 'Updating the existing Direct edge policy may ask for sudo; its hostname, topology and credential are kept.\n'
      EDGE_PENDING=1
      "$BUNDLE_DIR/bin/imp-server" direct-edge migrate "$TARGET_UID"
      # On interruption, rollback may find an already-committed policy it cannot undo.
      EDGE_RESTORATION_UNCERTAIN=1
      "$BUNDLE_DIR/bin/imp-server" direct-edge commit "$TARGET_UID"
      EDGE_PENDING=0
      ;;
    no) ;;
    *) die "unexpected public-edge migration status" ;;
  esac
fi

printf '\nImp server %s installed.\n' "$VERSION"
printf 'Installed files: server runtime, TinyFugue hook and user service units.\n'
if ((START_SERVICES)); then
  printf 'Relay and TinyFugue feed: enabled for user startup; both checked active.\n'
  if ((GATEWAY_WAS_ACTIVE)) && [[ "$CONNECTION" != ssh ]]; then
    printf 'Direct gateway: checked active after restart.\n'
  fi
  case "$RELAY_HEALTH" in
    answered) printf 'Local relay answered its health check.\n' ;;
    unavailable)
      printf 'warning: Local relay health check did not return HTTP 200; check imp-relay.service if the desktop cannot connect.\n'
      ;;
    unchecked) printf 'Local relay reachability was not checked (curl not installed).\n' ;;
  esac
  case "$LINGER" in
    yes) ;;
    no)
      printf 'Keep Imp running after logout and reboot (optional): run loginctl enable-linger %s.\n' "$TARGET_UID"
      printf 'If permission is denied, ask your server administrator.\n'
      ;;
    *) printf 'Could not check whether Imp will keep running after logout; see user lingering in the server deployment guide.\n' ;;
  esac
else
  printf 'No user services were enabled, started, or restarted by this run (--no-start).\n'
  printf 'This does not stop previously running services.\n'
fi

printf '\nTinyFugue hook: %s.\n' "$TF_STATUS"
if ((TF_DIRECT_HOOKS || TF_NESTED_HOOKS || TF_UNCERTAIN)); then
  printf 'warning: TinyFugue load order not established; inspect startup commands and nested loads.\n'
fi
if ((TF_BOM)); then
  printf 'warning: BOM-prefixed startup preserved; native TinyFugue BOM handling is not established. Review encoding and hook execution manually.\n'
fi
if ((TF_DIRECT_HOOKS + TF_NESTED_HOOKS > 1)); then
  printf 'warning: multiple Imp hook loads found; duplicate loading is possible; preserved unchanged.\n'
fi
if [[ "$TF_STATUS" == 'load order not established; manual integration required' ]]; then
  printf 'No new hook inserted: legacy syntax, unsupported loads, or a BOM require manual review; preserve existing file encoding when editing.\n'
  printf 'Manually arrange this before connection/login commands: %s\n' "$LOAD_LINE"
fi
if ((TF_LEGACY)); then
  printf 'Possible legacy world-list startup preserved: place the hook after legacy world definitions but before the first connection/login command, or convert world definitions to /addworld before using an early /load. Do not blindly prepend the hook.\n'
fi
printf 'Confirm your normal TinyFugue launcher loads %q and the hook before connection or login.\n' "$TF_STARTUP"
printf 'If TinyFugue is already running, the installer did not reload it. See the TinyFugue guide for loading capture in that session.\n'
printf 'Live TinyFugue data has not been verified. During play, check that the intended character and changing vitals appear in Imp.\n'

printf '\n'
case "$CONNECTION" in
  ssh)
    if ((!START_SERVICES)); then
      printf 'Existing gateway and public-edge state is preserved. Start the relay and feed before connecting if they are not already running.\n'
    fi
    printf 'Desktop: Set up connection -> On another computer or server.\n'
    printf 'SSH: Select Use my server login.\n'
    printf 'Enter the address, username and optional port you use from this desktop, or an existing SSH alias.\n'
    printf 'Use a trusted OpenSSH login that works without prompts. Select Check connection, then Save and connect.\n'
    printf 'If you need SSH prompts or run your own tunnel, select Advanced -> Use my own SSH tunnel.\n'
    ;;
  direct)
    if ((DIRECT_HAS_CREDENTIAL)); then
      printf 'Existing Direct credential kept; this run did not apply the requested hostname or change edge topology.\n'
      printf 'No new code or token was issued; public authentication was not verified.\n'
      printf 'Keep your working desktop settings. For recovery or deliberate rotation, see the Direct WSS guide.\n'
    else
      printf 'Direct WSS: Public edge setup completed. See the provisioning verification result above.\n'
      if ((BEHIND_NAT)); then
        printf "Verify from outside your router's network before relying on this connection.\n"
      fi
      printf 'Desktop: Set up connection -> On another computer or server -> Use remote Imp credentials.\n'
      printf 'Use the private connection code if shown above, or enter the state URL and pairing token manually.\n'
      printf 'Review the endpoint, then select Save and connect. Never share the code or token.\n'
    fi
    ;;
  *)
    if ((EXISTING_INSTALL)); then
      printf 'Existing connection settings preserved. Keep your current desktop connection.\n'
      if ((DIRECT_HAS_CREDENTIAL || GATEWAY_WAS_ENABLED || GATEWAY_WAS_ACTIVE)); then
        printf 'No new code or token was issued; public authentication was not verified.\n'
      fi
    else
      printf 'Install only: No Direct connection was configured.\n'
      printf 'When ready, use the SSH desktop setup or follow the Direct WSS guide to configure a public endpoint explicitly.\n'
    fi
    ;;
esac
