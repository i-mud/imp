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
IMP_EVALUATION_TOOLS="uname id stat flock readlink getconf systemctl"
# Needed by the supported guided installation path (acquisition, runner and installer).
IMP_INSTALL_TOOLS="curl sha256sum cmp tar gzip mktemp base64 setsid timeout getconf df install ln mv sync"

# Owned by the current user (or root when $2 is "root-ok") and not writable by other
# users. Group write is accepted only for the user's own private group (a group named
# after the user that is their primary group), the common umask 002 layout.
imp_owner_mode_ok() {
  imp__om=$(stat -c '%u %g %a' -- "$1" 2>/dev/null) || return 1
  imp__uid=$(id -u 2>/dev/null) || return 1
  case ${imp__om%% *} in
    "$imp__uid") ;;
    0) [ "${2-}" = root-ok ] || return 1 ;;
    *) return 1 ;;
  esac
  imp__perm=${imp__om##* }
  imp__gid=${imp__om#* }
  imp__gid=${imp__gid%% *}
  imp__other=${imp__perm#"${imp__perm%?}"}
  imp__group=${imp__perm%?}
  imp__group=${imp__group#"${imp__group%?}"}
  case $imp__other in [2367]) return 1 ;; esac
  case $imp__group in
    [2367])
      [ "${imp__om%% *}" = "$imp__uid" ] && [ "$imp__gid" = "$(id -g 2>/dev/null)" ] &&
        imp__user=$(id -un 2>/dev/null) && [ -n "$imp__user" ] && [ "$(id -gn 2>/dev/null)" = "$imp__user" ] ||
        return 1
      ;;
  esac
  return 0
}

# Conservative path contract for KIND (workdir, lock, report, startup, preseed):
# every existing component below $HOME (or below / for a startup file outside
# $HOME) must be a real directory, never a symlink, owned by the user (root
# also allowed outside $HOME) with no group/other write bit. Read-only.
imp_path_ok() {
  imp__kind=$1
  imp__path=$2
  case $imp__path in /*) ;; *) return 1 ;; esac
  case $imp__path/ in */./* | */../* | *//*) return 1 ;; esac
  [ -d "$HOME" ] && imp_owner_mode_ok "$HOME" || return 1
  case $imp__path in
    "$HOME"/?*)
      imp__dir=$HOME
      imp__rest=${imp__path#"$HOME"/}
      imp__owners=user
      ;;
    *)
      [ "$imp__kind" = startup ] || return 1
      imp__dir=
      imp__rest=${imp__path#/}
      imp__owners=root-ok
      ;;
  esac
  while :; do
    case $imp__rest in
      */*)
        imp__dir=$imp__dir/${imp__rest%%/*}
        imp__rest=${imp__rest#*/}
        if [ -L "$imp__dir" ]; then return 1; fi
        if [ -e "$imp__dir" ]; then
          [ -d "$imp__dir" ] && imp_owner_mode_ok "$imp__dir" "$imp__owners" || return 1
        elif [ "$imp__kind" != workdir ] && [ "$imp__kind" != lock ]; then
          return 1
        fi
        ;;
      *) break ;;
    esac
  done
  case $imp__kind in
    workdir)
      [ ! -L "$imp__path" ] && [ -d "$imp__path" ] && imp_owner_mode_ok "$imp__path" || return 1
      [ "$(stat -c '%a' -- "$imp__path" 2>/dev/null)" = 700 ]
      ;;
    lock)
      if [ -L "$imp__path" ]; then return 1; fi
      [ ! -e "$imp__path" ] && return 0
      [ -f "$imp__path" ] && imp_owner_mode_ok "$imp__path"
      ;;
    report)
      [ ! -e "$imp__path" ] && [ ! -L "$imp__path" ]
      ;;
    startup)
      [ ! -L "$imp__path" ] && [ -f "$imp__path" ] && [ -O "$imp__path" ] &&
        [ -r "$imp__path" ] && [ -w "$imp__path" ]
      ;;
    preseed)
      [ ! -L "$imp__path" ] && [ -f "$imp__path" ] && [ -O "$imp__path" ]
      ;;
    *) return 1 ;;
  esac
}

# Sets IMP_FOOTPRINT to absent, present or unknown. Unknown is never reported
# as absent: a missing systemctl or a failed unit query leaves it unknown.
imp_footprint() {
  IMP_FOOTPRINT=absent
  for imp__p in "$HOME/.local/share/imp" "$HOME/.config/imp" "$HOME/.local/state/imp" \
    "$HOME/.local/bin/imp-action-consumer" "$HOME/.local/bin/imp-feed-watch" \
    "$HOME/.local/bin/imp-direct-wss" "$HOME/.config/systemd/user/imp-relay.service" \
    "$HOME/.config/systemd/user/imp-feed.service" "$HOME/.config/systemd/user/imp-gateway.service" \
    /etc/imp/direct-edge.json; do
    if [ -e "$imp__p" ] || [ -L "$imp__p" ]; then
      IMP_FOOTPRINT=present
    fi
  done
  [ "$IMP_FOOTPRINT" = present ] && return 0
  if ! command -v systemctl >/dev/null 2>&1; then
    IMP_FOOTPRINT=unknown
    return 0
  fi
  imp__unknown=0
  for imp__unit in imp-relay.service imp-feed.service imp-gateway.service; do
    if systemctl --user is-active --quiet "$imp__unit" 2>/dev/null ||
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
  imp__major=${imp__glibc%%.*}
  imp__minor=${imp__glibc#*.}
  imp__minor=${imp__minor%%.*}
  case $imp__major.$imp__minor in
    *[!0-9.]* | .* | *.) return 1 ;;
  esac
  [ "$imp__major" -gt 2 ] || { [ "$imp__major" -eq 2 ] && [ "$imp__minor" -ge 36 ]; } || return 1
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
  imp__major=${imp__version%%.*}
  imp__minor=${imp__version#"$imp__major"}
  imp__minor=${imp__minor#.}
  case $imp__major in '' | *[!0-9]*) return 1 ;; esac
  case $imp__minor in *[!0-9]*) return 1 ;; esac
  case $imp__id in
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

# Rules 1-8 of the fresh-install verdict. Callers check evaluation tools first.
imp__verdict_rules() {
  imp__uid=$(id -u 2>/dev/null) || imp__uid=
  case $imp__uid in
    '' | *[!0-9]*) echo missing_prerequisites; return 0 ;;
    0) echo unsupported_account; return 0 ;;
  esac
  if ! imp_platform_supported; then echo unsupported_platform; return 0; fi
  if ! imp_path_ok lock "$IMP_INSTALL_LOCK"; then echo unsafe_paths; return 0; fi
  if [ -e "$IMP_PROVISION_DIR" ] || [ -L "$IMP_PROVISION_DIR" ]; then
    if ! imp_path_ok workdir "$IMP_PROVISION_DIR"; then echo unsafe_paths; return 0; fi
  fi
  for imp__backup in "$HOME"/.local/share/imp/.install-backup.*; do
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
