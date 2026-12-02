# shellcheck shell=sh
# Imp host readiness: the one implementation of installation footprint, path
# safety and fresh-install eligibility. Sourced by install.sh (bash, set -euo
# pipefail) and by guided setup (POSIX sh). Defines functions and constants only.
#
# Eligibility is evaluated only while the caller holds the common install lock
# (imp_fresh_verdict_locked). imp_observed_verdict is advisory and never admits
# a mutation; it never creates the lock file.

IMP_INSTALL_LOCK="$HOME/.local/state/imp-install.lock"
IMP_PROVISION_DIR="$HOME/.imp-provision"
# Needed to evaluate readiness at all; checked first so a missing one never yields a later verdict.
IMP_EVALUATION_TOOLS="uname id stat ls flock readlink getconf systemctl"
# Needed by acquisition, the runner and the installer (including rollback and reports).
IMP_INSTALL_TOOLS="bash curl sha256sum cmp tar gzip mktemp base64 setsid timeout df install dirname mkdir chmod cp cat ln mv rm rmdir sync tr date sleep"

# A matching username and group name say nothing about who can use that group.
# GNU ls marks extended access and default ACLs with '+', and lookup failures with '?'.
imp_owner_mode_ok() {
  imp__om=$(stat -c '%u %a' -- "$1" 2>/dev/null) || return 1
  imp__uid=$(id -u 2>/dev/null) || return 1
  case ${imp__om%% *} in
    "$imp__uid") ;;
    0) [ "${2-}" = root-ok ] || [ "${2-}" = root-ancestor ] || return 1 ;;
    *) return 1 ;;
  esac
  case ${imp__om##* } in
    *[2367]? | *[2367])
      # A root-owned sticky ancestor like /tmp protects existing trusted entries.
      [ "${2-}" = root-ancestor ] && [ "${imp__om%% *}" = 0 ] && [ -k "$1" ] || return 1
      ;;
  esac
  imp__listing=$(LC_ALL=C ls -ld -- "$1" 2>/dev/null) || return 1
  case $imp__listing in ??????????" "* | ??????????." "*) return 0 ;; esac
  return 1
}

# GNU stat uses lstat by default. Only ENOENT is absence, not permission or I/O errors.
imp__entry_state() {
  if [ -L "$1" ] || [ -e "$1" ]; then
    imp__entry=present
  elif imp__error=$(LC_ALL=C stat --printf='' -- "$1" 2>&1); then
    imp__entry=present
  else
    case $imp__error in
      *": No such file or directory") imp__entry=absent ;;
      *) imp__entry=unknown ;;
    esac
  fi
}

# Standard installers can follow trusted links to the lock parent. Check the
# directory containing each link and every component of its target, not just
# the final canonical path; that would miss a writable directory along the way.
imp__standard_lock_ok() (
  [ "$1" = "$IMP_INSTALL_LOCK" ] || return 1
  imp__walk=/
  imp__pending=${1#/}
  imp__links=0
  while [ "$imp__pending" != imp-install.lock ]; do
    imp__part=${imp__pending%%/*}
    imp__pending=${imp__pending#*/}
    case $imp__part in
      '' | .) continue ;;
      ..) imp__walk=${imp__walk%/*}; imp__walk=${imp__walk:-/}; continue ;;
    esac
    imp__next=${imp__walk%/}/$imp__part
    if [ -L "$imp__next" ]; then
      imp__owner=$(stat -c %u -- "$imp__next" 2>/dev/null) || return 1
      [ "$imp__owner" = 0 ] || [ "$imp__owner" = "$(id -u)" ] || return 1
      imp__links=$((imp__links + 1))
      [ "$imp__links" -le 40 ] || return 1
      # Preserve trailing newlines in the link target across command substitution.
      imp__target=$(readlink -n -- "$imp__next" && printf .) || return 1
      imp__target=${imp__target%.}
      case $imp__target in /*) imp__walk=/; imp__target=${imp__target#/} ;; esac
      imp__pending=$imp__target/$imp__pending
      continue
    fi
    imp__entry_state "$imp__next"
    case $imp__entry in
      unknown) return 1 ;;
      absent)
        # mkdir -p cannot traverse an unresolved component followed by '..'.
        case /$imp__pending/ in */../*) return 1 ;; esac
        [ -w "$imp__walk" ] && imp_owner_mode_ok "$imp__walk"
        return
        ;;
    esac
    [ -d "$imp__next" ] && [ -r "$imp__next" ] && [ -x "$imp__next" ] &&
      imp_owner_mode_ok "$imp__next" root-ancestor || return 1
    imp__walk=$imp__next
  done
  imp_owner_mode_ok "$imp__walk" && imp__lock_file_ok "$1" "$imp__walk"
)

imp__lock_file_ok() {
  [ ! -L "$1" ] || return 1
  imp__entry_state "$1"
  case $imp__entry in
    absent) [ -w "$2" ] ;;
    present) [ -f "$1" ] && [ -r "$1" ] && [ -w "$1" ] && imp_owner_mode_ok "$1" ;;
    *) return 1 ;;
  esac
}

# Strict walks trust the ancestors above HOME. Below HOME, or from / for an
# external startup file, existing directories must be safe and traversable.
imp_path_ok() {
  imp__kind=$1
  imp__path=$2
  case $HOME in /*) ;; *) return 1 ;; esac
  case $imp__path in /*) ;; *) return 1 ;; esac
  case $HOME/ in */./* | */../* | *//*) return 1 ;; esac
  case $imp__path/ in */./* | */../* | *//*) return 1 ;; esac
  case $imp__kind in directory | lock | lock-standard | workdir | optional-workdir | report | startup | preseed) ;; *) return 1 ;; esac
  [ -d "$HOME" ] && [ -r "$HOME" ] && [ -x "$HOME" ] || return 1
  if [ "$imp__kind" = lock-standard ]; then imp__standard_lock_ok "$imp__path"; return; fi
  [ ! -L "$HOME" ] && imp_owner_mode_ok "$HOME" || return 1
  case $imp__path in
    "$HOME"/?*)
      imp__dir=$HOME
      imp__rest=${imp__path#"$HOME"/}
      imp__owners=user
      ;;
    *)
      [ "$imp__kind" = startup ] || return 1
      imp__dir=/
      imp__rest=${imp__path#/}
      imp__owners=root-ok
      ;;
  esac
  imp__missing_dir=0
  while :; do
    case $imp__rest in
      */*)
        imp__next=${imp__dir%/}/${imp__rest%%/*}
        imp__rest=${imp__rest#*/}
        if [ "$imp__missing_dir" = 0 ]; then
          imp__entry_state "$imp__next"
          case $imp__entry in
            present)
              [ ! -L "$imp__next" ] && [ -d "$imp__next" ] && [ -r "$imp__next" ] &&
                [ -x "$imp__next" ] && imp_owner_mode_ok "$imp__next" "$imp__owners" || return 1
              ;;
            absent)
              case $imp__kind in directory | lock | optional-workdir) ;; *) return 1 ;; esac
              [ -w "$imp__dir" ] || return 1
              imp__missing_dir=1
              ;;
            *) return 1 ;;
          esac
        fi
        imp__dir=$imp__next
        ;;
      *) break ;;
    esac
  done
  if [ "$imp__missing_dir" = 1 ]; then return 0; fi
  imp__entry_state "$imp__path"
  [ "$imp__entry" != unknown ] && [ ! -L "$imp__path" ] || return 1
  case $imp__kind in
    workdir | optional-workdir | directory)
      if [ "$imp__entry" = absent ]; then
        [ "$imp__kind" != workdir ] && [ -w "$imp__dir" ]
      else
        [ -d "$imp__path" ] && [ -r "$imp__path" ] && [ -w "$imp__path" ] && [ -x "$imp__path" ] &&
          imp_owner_mode_ok "$imp__path" || return 1
        [ "$imp__kind" = directory ] || [ "${imp__om##* }" = 700 ]
      fi
      ;;
    lock) imp__lock_file_ok "$imp__path" "$imp__dir" ;;
    report) [ "$imp__entry" = absent ] ;;
    startup)
      [ -f "$imp__path" ] && [ -r "$imp__path" ] && [ -w "$imp__path" ] && [ -w "$imp__dir" ] &&
        imp_owner_mode_ok "$imp__path"
      ;;
    preseed) [ -f "$imp__path" ] && [ -r "$imp__path" ] && imp_owner_mode_ok "$imp__path" ;;
    *) return 1 ;;
  esac
}

imp__fresh_paths_ok() {
  for imp__dest in .local/share/imp .local/state/imp .local/bin .config/imp .config/systemd/user/default.target.wants; do
    imp_path_ok directory "$HOME/$imp__dest" || return 1
  done
}

# Read-only observation of the root-managed Direct marker. Failure to see
# inside /etc/imp does not prove that the marker is absent.
imp__direct_entry() {
  if [ ! -x /etc ]; then imp__entry=unknown; return; fi
  imp__entry_state /etc/imp
  [ "$imp__entry" = present ] || return 0
  if [ -L /etc/imp ] || [ ! -d /etc/imp ] || [ ! -x /etc/imp ]; then
    imp__entry=unknown
    return
  fi
  imp__entry_state /etc/imp/direct-edge.json
}

# Only the successful, complete missing-unit response is evidence of absence.
# The caller separately checks that the user manager answers show-environment.
imp_fresh_unit_state() {
  if ! imp__properties=$(systemctl --user show "$1" --property=LoadState,ActiveState,UnitFileState 2>/dev/null); then
    echo unknown
    return
  fi
  imp__load= imp__active= imp__enabled=unset
  while IFS= read -r imp__property; do
    case $imp__property in
      LoadState=stub | LoadState=loaded | LoadState=not-found | LoadState=bad-setting | LoadState=error | LoadState=merged | LoadState=masked)
        [ -z "$imp__load" ] || { echo unknown; return; }
        imp__load=${imp__property#*=}
        ;;
      ActiveState=active | ActiveState=reloading | ActiveState=inactive | ActiveState=failed | ActiveState=activating | ActiveState=deactivating | ActiveState=maintenance | ActiveState=refreshing)
        [ -z "$imp__active" ] || { echo unknown; return; }
        imp__active=${imp__property#*=}
        ;;
      UnitFileState= | UnitFileState=enabled | UnitFileState=enabled-runtime | UnitFileState=linked | UnitFileState=linked-runtime | UnitFileState=alias | UnitFileState=masked | UnitFileState=masked-runtime | UnitFileState=static | UnitFileState=disabled | UnitFileState=indirect | UnitFileState=generated | UnitFileState=transient | UnitFileState=bad)
        [ "$imp__enabled" = unset ] || { echo unknown; return; }
        imp__enabled=${imp__property#*=}
        ;;
      *) echo unknown; return ;;
    esac
  done <<EOF
$imp__properties
EOF
  case $imp__load:$imp__active:$imp__enabled in
    :* | *::* | *:unset) echo unknown ;;
    not-found:inactive:) echo absent ;;
    *) echo present ;;
  esac
}

# No argument means fresh-only evidence. Standard mode preserves the legacy
# file tests and systemctl semantics, including empty LoadState.
imp_footprint() {
  IMP_FOOTPRINT=absent
  imp__mode=${1-}
  case $imp__mode in
    standard)
      set -- /etc/imp/direct-edge.json
      ;;
    '')
      if ! imp__fresh_paths_ok; then IMP_FOOTPRINT=unknown; return 0; fi
      imp__direct_entry
      IMP_FOOTPRINT=$imp__entry
      set -- "$HOME/.config/systemd/user/default.target.wants/imp-relay.service" \
        "$HOME/.config/systemd/user/default.target.wants/imp-feed.service" \
        "$HOME/.config/systemd/user/default.target.wants/imp-gateway.service"
      ;;
    *) IMP_FOOTPRINT=unknown; return 0 ;;
  esac
  for imp__p in "$HOME/.local/share/imp" "$HOME/.config/imp" "$HOME/.local/state/imp" \
    "$HOME/.local/bin/imp-action-consumer" "$HOME/.local/bin/imp-feed-watch" \
    "$HOME/.local/bin/imp-direct-wss" "$HOME/.config/systemd/user/imp-relay.service" \
    "$HOME/.config/systemd/user/imp-feed.service" "$HOME/.config/systemd/user/imp-gateway.service" "$@"; do
    if [ -e "$imp__p" ] || [ -L "$imp__p" ]; then
      IMP_FOOTPRINT=present
    elif [ "$imp__mode" != standard ] && [ "$IMP_FOOTPRINT" != present ]; then
      imp__entry_state "$imp__p"
      [ "$imp__entry" = absent ] || IMP_FOOTPRINT=$imp__entry
    fi
  done
  [ "$IMP_FOOTPRINT" = present ] && return 0
  if ! command -v systemctl >/dev/null 2>&1; then
    IMP_FOOTPRINT=unknown
    return 0
  fi
  imp__unknown=0
  [ "$IMP_FOOTPRINT" != unknown ] || imp__unknown=1
  for imp__unit in imp-relay.service imp-feed.service imp-gateway.service; do
    if [ "$imp__mode" != standard ]; then
      case $(imp_fresh_unit_state "$imp__unit") in
        present) IMP_FOOTPRINT=present ;;
        unknown) imp__unknown=1 ;;
      esac
    elif systemctl --user is-active --quiet "$imp__unit" 2>/dev/null ||
      systemctl --user is-enabled --quiet "$imp__unit" 2>/dev/null; then
      IMP_FOOTPRINT=present
    elif imp__loaded=$(systemctl --user show "$imp__unit" --property=LoadState --value 2>/dev/null); then
      if [ -n "$imp__loaded" ] && [ "$imp__loaded" != not-found ]; then
        IMP_FOOTPRINT=present
      fi
    else
      imp__unknown=1
    fi
  done
  if [ "$IMP_FOOTPRINT" != present ] && [ "$imp__unknown" = 1 ]; then
    IMP_FOOTPRINT=unknown
  fi
  return 0
}

# Debian 12+ or Ubuntu 24.04+, Linux x86_64, glibc 2.36+. Anything unreadable is unsupported.
imp_platform_supported() {
  [ "$(uname -s 2>/dev/null)" = Linux ] && [ "$(uname -m 2>/dev/null)" = x86_64 ] || return 1
  imp__glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null) || return 1
  imp__glibc=${imp__glibc#glibc }
  imp_glibc_supported "$imp__glibc" || return 1
  imp__id=
  imp__version=
  [ -r /etc/os-release ] || return 1
  while IFS='=' read -r imp__key imp__value || [ -n "$imp__key" ]; do
    imp__value=${imp__value#[\"\']}
    imp__value=${imp__value%[\"\']}
    case $imp__key in
      ID) imp__id=$imp__value ;;
      VERSION_ID) imp__version=$imp__value ;;
    esac
  done < /etc/os-release
  imp_distro_supported "$imp__id" "$imp__version"
}

imp_glibc_supported() {
  imp__major=${1%%.*}
  imp__minor=${1#*.}
  imp__minor=${imp__minor%%.*}
  case $imp__major.$imp__minor in
    *[!0-9.]* | .* | *.) return 1 ;;
  esac
  [ "$imp__major" -gt 2 ] || { [ "$imp__major" -eq 2 ] && [ "$imp__minor" -ge 36 ]; }
}

imp_distro_supported() {
  imp__version=$2
  imp__major=${imp__version%%.*}
  imp__minor=${imp__version#"$imp__major"}
  imp__minor=${imp__minor#.}
  case $imp__major in '' | *[!0-9]*) return 1 ;; esac
  case $imp__minor in *[!0-9]*) return 1 ;; esac
  case $1 in
    debian) [ "$imp__major" -ge 12 ] ;;
    ubuntu) [ "$imp__major" -gt 24 ] || { [ "$imp__major" -eq 24 ] && [ "${imp__minor:-0}" -ge 4 ]; } ;;
    *) return 1 ;;
  esac
}

imp__missing_tools() {
  imp__missing=
  for imp__tool in $1; do
    command -v "$imp__tool" >/dev/null 2>&1 || imp__missing="$imp__missing $imp__tool"
  done
  [ -z "$imp__missing" ]
}

# systemctl --user enable writes into the manager's persistent config directory,
# derived from the manager's own XDG_CONFIG_HOME/HOME, not into every lookup path.
# UnitPath lists it right after the control and runtime override directories, which
# are derived from the same settings. Accept only that stock order (or the same
# without a runtime directory); anything redirected or ambiguous is refused.
imp__default_unit_path() (
  case ${XDG_CONFIG_HOME:-$HOME/.config} in "$HOME/.config") ;; *) return 1 ;; esac
  [ -z "${SYSTEMD_UNIT_PATH-}" ] || return 1
  imp__unit_path=$(systemctl --user show --property=UnitPath --value 2>/dev/null) || return 1
  case $imp__unit_path in '' | *'
'*) return 1 ;; esac
  imp__uid=$(id -u 2>/dev/null) || return 1
  imp__config=$HOME/.config/systemd
  imp__runtime=/run/user/$imp__uid/systemd
  set -f
  # shellcheck disable=SC2086
  set -- $imp__unit_path
  set +f
  [ "${1-}" = "$imp__config/user.control" ] || return 1
  if [ "${2-}" = "$imp__runtime/user.control" ]; then
    [ "${3-}" = "$imp__runtime/transient" ] && [ "${4-}" = "$imp__runtime/generator.early" ] &&
      [ "${5-}" = "$imp__config/user" ]
  else
    [ "${2-}" = "$imp__config/user" ]
  fi
)

# Rules 1-8 of the fresh-install verdict. Callers check evaluation tools first.
imp__verdict_rules() {
  imp__uid=$(id -u 2>/dev/null) || imp__uid=
  case $imp__uid in
    '' | *[!0-9]*) echo missing_prerequisites; return 0 ;;
    0) echo unsupported_account; return 0 ;;
  esac
  if ! imp_platform_supported; then echo unsupported_platform; return 0; fi
  if ! imp_path_ok lock "$IMP_INSTALL_LOCK" || ! imp__fresh_paths_ok; then echo unsafe_paths; return 0; fi
  for imp__workdir in "$IMP_PROVISION_DIR" "$IMP_PROVISION_DIR/attempts" "$IMP_PROVISION_DIR/incoming"; do
    if ! imp_path_ok optional-workdir "$imp__workdir"; then echo unsafe_paths; return 0; fi
  done
  for imp__backup in "$HOME"/.local/share/imp/.install-backup.* "$HOME"/.imp-install-rollback.*; do
    if [ -e "$imp__backup" ] || [ -L "$imp__backup" ]; then echo needs_recovery; return 0; fi
  done
  imp_footprint
  case $IMP_FOOTPRINT in
    unknown) echo indeterminate; return 0 ;;
    present) echo existing_installation; return 0 ;;
  esac
  if ! imp__missing_tools "$IMP_INSTALL_TOOLS" ||
    ! systemctl --user show-environment >/dev/null 2>&1; then
    echo missing_prerequisites
    return 0
  fi
  if ! imp__default_unit_path; then echo unsafe_paths; return 0; fi
  echo eligible
}

# The only eligibility evaluator. Acquires (or, for a description that already
# holds it, keeps) the exclusive common install lock on the caller's FD, then
# evaluates. The caller keeps FD open for the whole protected operation; that,
# not any earlier ownership, is what serializes it. Prints lock_not_held if FD
# is not open on the lock file or another open file description holds the lock.
imp_fresh_verdict_locked() {
  if ! imp__missing_tools "$IMP_EVALUATION_TOOLS"; then echo missing_prerequisites; return 0; fi
  case $1 in [3-9]) ;; *) echo lock_not_held; return 0 ;; esac
  if [ -e "/proc/self/fd/$1" ] && [ "/proc/self/fd/$1" -ef "$IMP_INSTALL_LOCK" ] &&
    flock -n "$1" 2>/dev/null; then
    imp__verdict_rules
  else
    echo lock_not_held
  fi
}

# External observation of the common lock: absent, free, held or unsafe.
# Opens read-only without O_CREAT, so it never creates the lock file.
imp_observe_lock() {
  if ! imp_path_ok lock "$IMP_INSTALL_LOCK"; then echo unsafe; return 0; fi
  if [ ! -e "$IMP_INSTALL_LOCK" ]; then echo absent; return 0; fi
  if (exec 9<"$IMP_INSTALL_LOCK" && flock -n 9) 2>/dev/null; then echo free; else echo held; fi
}

# Advisory verdict for read-only checks; never used to admit a mutation.
imp_observed_verdict() {
  if ! imp__missing_tools "$IMP_EVALUATION_TOOLS"; then echo missing_prerequisites; return 0; fi
  case $(imp_observe_lock) in
    held) echo install_in_progress; return 0 ;;
    unsafe) echo unsafe_paths; return 0 ;;
  esac
  imp__verdict_rules
}
