# shellcheck shell=sh
# The foreground receives the compiled payload as an argument so the detached
# shell can run the exact same readiness and record validators.

imp_wire() { printf 'IMP1 %s=%s\n' "$1" "$2"; }

imp_phase_ok() {
  case $1 in download | verify | extract | install | post_verify) return 0 ;; *) return 1 ;; esac
}

imp_attempt_phase() {
  if [ ! -L "$1/phase" ] && [ -f "$1/phase" ] &&
    IFS= read -r phase_value < "$1/phase" && imp_phase_ok "$phase_value"; then
    printf '%s\n' "$phase_value"
  else
    echo none
  fi
}

imp_confirm_file() {
  [ ! -L "$1" ] && [ -f "$1" ] && sync -- "$1" "${1%/*}"
}

# Scan every attempt, not only the most recent. An older unresolved attempt
# still blocks admission even if a newer record says no changes were made.
imp_scan_attempts() {
  attempt_id=none attempt_state=none attempt_phase=none attempt_resolved=none attempt_evidence=
  recovery=0 unsafe_attempts=0
  attempts=$IMP_PROVISION_DIR/attempts
  if ! imp_path_ok optional-workdir "$IMP_PROVISION_DIR" || ! imp_path_ok optional-workdir "$attempts"; then
    unsafe_attempts=1
    return
  fi
  [ -d "$attempts" ] || return 0
  for historical in "$attempts"/* "$attempts"/.[!.]* "$attempts"/..?*; do
    [ -e "$historical" ] || [ -L "$historical" ] || continue
    historical_id=${historical##*/}
    if ! imp_attempt_id_ok "$historical_id" || ! imp_path_ok workdir "$historical"; then
      unsafe_attempts=1
      continue
    fi
    # The common lock does not identify which attempt (if any) owns it.
    historical_state=unresolved historical_outcome=invalid
    if imp_read_outcome "$historical/outcome" "$historical_id"; then
      historical_outcome=valid
      historical_state=$o_disposition
      case $1:$historical_state in
        locked:failed_no_changes | locked:failed_rolled_back)
          if ! imp_confirm_file "$historical/outcome" ||
            { [ "$o_report" = ok ] && ! imp_confirm_file "$historical/report"; } ||
            ! imp_read_outcome "$historical/outcome" "$historical_id"; then
            historical_state=unresolved
            historical_outcome=invalid
          fi
          ;;
      esac
    fi
    historical_resolved=no historical_blocks=0
    case $historical_state in
      unresolved | installed_unverified)
        if [ ! -L "$historical/resolved" ] && [ -f "$historical/resolved" ] &&
          imp_owner_mode_ok "$historical/resolved"; then
          historical_resolved=yes
        else
          historical_blocks=1
        fi
        ;;
    esac
    if [ "$historical_blocks" = 1 ] || [ "$recovery" = 0 ]; then
      attempt_id=$historical_id attempt_state=$historical_state
      attempt_phase=$(imp_attempt_phase "$historical")
      attempt_resolved=$historical_resolved
      if [ "$IMP_OP" = probe ]; then
        attempt_evidence=
        if [ "$historical_outcome" = valid ]; then
          attempt_evidence=$(imp_attempt_evidence)
        fi
      fi
    fi
    if [ "$historical_blocks" = 1 ]; then recovery=1; fi
  done
}

imp_attempt_verdict() {
  case $verdict in
    eligible | existing_installation | indeterminate | missing_prerequisites)
      if [ "$unsafe_attempts" = 1 ]; then
        verdict=unsafe_paths
      elif [ "$recovery" = 1 ]; then
        verdict=needs_recovery
      fi
      ;;
  esac
}

imp_release_version() {
  imp_v_data=$HOME/.local/share/imp
  imp_v_link=$(readlink -- "$imp_v_data/current" 2>/dev/null) || return 1
  case $imp_v_link in "$imp_v_data/releases/"*) ;; *) return 1 ;; esac
  imp_v=${imp_v_link##*/}
  imp_version_ok "$imp_v" && [ "$imp_v_link" = "$imp_v_data/releases/$imp_v" ] &&
    imp_path_ok directory "$imp_v_link" && [ -f "$imp_v_link/VERSION" ] && [ ! -L "$imp_v_link/VERSION" ] || return 1
  IFS= read -r imp_v_file < "$imp_v_link/VERSION" && [ "$imp_v_file" = "$imp_v" ] || return 1
  printf '%s\n' "$imp_v"
}

imp_health() {
  if ! command -v curl >/dev/null 2>&1; then echo unchecked; return; fi
  if http_code=$(curl -q --silent --show-error --noproxy '*' --max-time 1 --output /dev/null \
    --write-out '%{http_code}' http://127.0.0.1:8787/healthz 2>/dev/null) && [ "$http_code" = 200 ]; then
    echo ok
  else
    echo failed
  fi
}

imp_service() {
  if command -v timeout >/dev/null 2>&1; then
    set -- timeout --kill-after=1 2 systemctl --user show "$1" --property=ActiveState --value
  else
    set -- systemctl --user show "$1" --property=ActiveState --value
  fi
  service_state=$("$@" 2>/dev/null) || service_state=unknown
  case $service_state in
    active) echo active ;;
    inactive | failed | activating | deactivating | reloading | maintenance | refreshing) echo inactive ;;
    *) echo unknown ;;
  esac
}

# The installer ships this unit even for SSH; only a stock, inert unit is exempt.
imp_stock_gateway_state() {
  stock_unit=$1
  set -- systemctl --user show imp-gateway.service \
    --property=LoadState,ActiveState,UnitFileState,FragmentPath,DropInPaths --all
  if command -v timeout >/dev/null 2>&1; then set -- timeout --kill-after=1 2 "$@"; fi
  stock_properties=$("$@" 2>/dev/null) || { echo unknown; return; }
  stock_load= stock_active= stock_file=unset stock_fragment=unset stock_dropins=unset
  stock_fields=0
  while IFS= read -r stock_property; do
    stock_fields=$((stock_fields + 1))
    case $stock_property in
      LoadState=stub | LoadState=loaded | LoadState=not-found | LoadState=bad-setting | LoadState=error | LoadState=merged | LoadState=masked)
        stock_load=${stock_property#*=} ;;
      ActiveState=active | ActiveState=reloading | ActiveState=inactive | ActiveState=failed | ActiveState=activating | ActiveState=deactivating | ActiveState=maintenance | ActiveState=refreshing)
        stock_active=${stock_property#*=} ;;
      UnitFileState= | UnitFileState=enabled | UnitFileState=enabled-runtime | UnitFileState=linked | UnitFileState=linked-runtime | UnitFileState=alias | UnitFileState=masked | UnitFileState=masked-runtime | UnitFileState=static | UnitFileState=disabled | UnitFileState=indirect | UnitFileState=generated | UnitFileState=transient | UnitFileState=bad)
        stock_file=${stock_property#*=} ;;
      FragmentPath=*) stock_fragment=${stock_property#*=} ;;
      DropInPaths=*) stock_dropins=${stock_property#*=} ;;
      *) echo unknown; return ;;
    esac
  done <<EOF
$stock_properties
EOF
  if [ "$stock_fields" -ne 5 ] || [ -z "$stock_load" ] || [ -z "$stock_active" ] || [ "$stock_file" = unset ] ||
    [ "$stock_fragment" = unset ] || [ "$stock_dropins" = unset ]; then
    echo unknown
    return
  fi
  case $stock_load:$stock_active:$stock_file:$stock_fragment:$stock_dropins in
    not-found:inactive::: | loaded:inactive:disabled:"$stock_unit":) echo no ;;
    loaded:inactive:disabled::) echo unknown ;;
    *) echo yes ;;
  esac
}

# Direct-related local state, not evidence that a public endpoint works.
imp_direct_state() {
  direct_if_unit_absent=no
  for direct_path in "$HOME/.config/imp/gateway.env" \
    "$HOME/.config/systemd/user/default.target.wants/imp-gateway.service"; do
    imp__entry_state "$direct_path"
    case $imp__entry in
      present) echo yes; return ;;
      unknown) direct_if_unit_absent=unknown ;;
    esac
  done
  imp__direct_entry
  case $imp__entry in
    present) echo yes; return ;;
    unknown) direct_if_unit_absent=unknown ;;
  esac
  direct_gateway_unit=$HOME/.config/systemd/user/imp-gateway.service
  imp__entry_state "$direct_gateway_unit"
  case $imp__entry in
    present)
      if [ -L "$direct_gateway_unit" ] || [ ! -f "$direct_gateway_unit" ]; then echo yes; return; fi
      imp_stock_gateway_cmp "$direct_gateway_unit" || case $? in
        1) echo yes; return ;;
        *) direct_if_unit_absent=unknown ;;
      esac
      case $(imp_stock_gateway_state "$direct_gateway_unit") in
        no) echo "$direct_if_unit_absent" ;;
        yes) echo yes ;;
        *) echo unknown ;;
      esac
      return ;;
    unknown) direct_if_unit_absent=unknown ;;
  esac
  case $(imp_fresh_unit_state imp-gateway.service) in
    present) echo yes ;;
    absent) echo "$direct_if_unit_absent" ;;
    *) echo unknown ;;
  esac
}

imp_os_value() {
  case $1 in '' | *[!a-z0-9._-]*) echo unknown ;; *)
    if [ "${#1}" -le 32 ]; then printf '%s\n' "$1"; else echo unknown; fi ;;
  esac
}

imp_disk_kb() (
  disk_output=$(df -Pk -- "$HOME" 2>/dev/null) || { echo unknown; return; }
  case $disk_output in *'
'*) disk_output=${disk_output#*'
'} ;; *) echo unknown; return ;; esac
  set -f
  # df -P emits a single record; only its Available column is used.
  # shellcheck disable=SC2086
  set -- $disk_output
  if [ "$#" -lt 6 ]; then echo unknown; return; fi
  available=${4-}
  case $available in '' | *[!0-9]*) echo unknown ;; *)
    if [ "${#available}" -le 18 ]; then printf '%s\n' "$available"; else echo unknown; fi ;;
  esac
)

imp_facts() {
  fact_uid=$(id -u 2>/dev/null) || fact_uid=
  if [ "$fact_uid" = 0 ]; then fact_account=root; else fact_account=user; fi
  if [ "$(uname -s 2>/dev/null)" = Linux ]; then fact_kernel=linux; else fact_kernel=other; fi
  if [ "$(uname -m 2>/dev/null)" = x86_64 ]; then fact_arch=x86_64; else fact_arch=other; fi
  fact_os_id=unknown fact_os_version=unknown
  if [ -r /etc/os-release ]; then
    while IFS='=' read -r os_key os_value || [ -n "$os_key" ]; do
      os_value=${os_value#[\"\']}
      os_value=${os_value%[\"\']}
      case $os_key in ID) fact_os_id=$os_value ;; VERSION_ID) fact_os_version=$os_value ;; esac
    done < /etc/os-release
  fi
  fact_os_id=$(imp_os_value "$fact_os_id")
  fact_os_version=$(imp_os_value "$fact_os_version")
  fact_glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null) || fact_glibc=
  case $fact_glibc in
    'glibc '*) fact_glibc=${fact_glibc#glibc } ;;
    *) fact_glibc=unknown ;;
  esac
  case $fact_glibc in
    '' | .* | *. | *.*.* | *[!0-9.]*) fact_glibc=unknown ;;
    *.*) ;;
    *) fact_glibc=unknown ;;
  esac
  if [ "${#fact_glibc}" -gt 32 ]; then fact_glibc=unknown; fi
  imp__missing_tools "$IMP_EVALUATION_TOOLS $IMP_INSTALL_TOOLS" || :
  fact_missing=$imp__missing
  fact_manager=unknown
  if command -v systemctl >/dev/null 2>&1; then
    if systemctl --user show-environment >/dev/null 2>&1; then
      fact_manager=ok
    else
      fact_manager=unavailable
    fi
  fi
  fact_linger=unknown
  if command -v loginctl >/dev/null 2>&1 && [ -n "$fact_uid" ]; then
    fact_linger=$(loginctl show-user "$fact_uid" -p Linger --value 2>/dev/null) || fact_linger=unknown
  fi
  case $fact_linger in yes | no) ;; *) fact_linger=unknown ;; esac

  fact_imp=unknown fact_direct=unknown fact_version=none
  if imp__missing_tools "$IMP_EVALUATION_TOOLS"; then
    imp_footprint
    fact_imp=$IMP_FOOTPRINT
    fact_direct=$(imp_direct_state)
    if [ "$fact_imp" = present ]; then
      fact_version=$(imp_release_version) || fact_version=invalid
    fi
  fi
  fact_relay=$(imp_service imp-relay.service)
  fact_feed=$(imp_service imp-feed.service)
  # Readiness and live facts were sampled separately, even under the installer lock.
  case $verdict in
    eligible)
      if [ "$fact_account:$fact_kernel:$fact_arch:$fact_imp:$fact_direct:$fact_manager:$fact_relay:$fact_feed" != \
        user:linux:x86_64:absent:no:ok:inactive:inactive ] ||
        ! [ "$fact_uid" -gt 0 ] 2>/dev/null || [ -n "$fact_missing" ] ||
        ! imp_glibc_supported "$fact_glibc" ||
        ! imp_distro_supported "$fact_os_id" "$fact_os_version"; then
        verdict=indeterminate
      fi ;;
    existing_installation) if [ "$fact_imp" != present ]; then verdict=indeterminate; fi ;;
    unsupported_account) if [ "$fact_account" != root ]; then verdict=indeterminate; fi ;;
    unsupported_platform)
      if [ "$fact_kernel:$fact_arch" = linux:x86_64 ] &&
        imp_glibc_supported "$fact_glibc" && imp_distro_supported "$fact_os_id" "$fact_os_version"; then
        verdict=indeterminate
      fi ;;
  esac
  if [ "$#" -gt 0 ]; then
    if [ "$1" = refused ] || [ "$verdict" != eligible ]; then
      imp_wire refused "$verdict"
    else
      imp_wire "$1" "$2"
    fi
  fi
  imp_wire account "$fact_account"
  imp_wire kernel "$fact_kernel"
  imp_wire arch "$fact_arch"
  imp_wire os_id "$fact_os_id"
  imp_wire os_version "$fact_os_version"
  imp_wire glibc "$fact_glibc"
  for fact_tool in $fact_missing; do imp_wire missing "$fact_tool"; done
  if [ "$fact_manager" = unavailable ]; then imp_wire missing user_manager; fi
  imp_wire user_manager "$fact_manager"
  imp_wire linger "$fact_linger"
  imp_wire disk_kb "$(imp_disk_kb)"
  imp_wire imp "$fact_imp"
  imp_wire imp_version "$fact_version"
  imp_wire direct "$fact_direct"
  imp_wire relay "$fact_relay"
  imp_wire feed "$fact_feed"
  if [ "$fact_relay" = active ]; then
    imp_wire health "$(imp_health)"
  else
    imp_wire health unchecked
  fi
  imp_wire lock "$fact_lock"
  imp_wire verdict "$verdict"
  imp_wire attempt_id "$attempt_id"
  imp_wire attempt_state "$attempt_state"
  imp_wire attempt_phase "$attempt_phase"
  if [ -f "$HOME/.tfrc" ]; then imp_wire tfrc present; else imp_wire tfrc absent; fi
}

imp_observation() {
  if imp__missing_tools "$IMP_EVALUATION_TOOLS"; then
    verdict=$(imp_observed_verdict)
    case $verdict in
      install_in_progress) fact_lock=held ;;
      *) fact_lock=$(imp_observe_lock) ;;
    esac
    case $fact_lock in held) verdict=install_in_progress ;; unsafe) verdict=unsafe_paths ;; esac
    imp_scan_attempts observed
    imp_attempt_verdict
  else
    verdict=missing_prerequisites fact_lock=unsafe
    attempt_id=none attempt_state=none attempt_phase=none attempt_resolved=none attempt_evidence=
  fi
}

imp_refuse() {
  imp_facts "$@"
}

imp_startup_syntax_ok() {
  [ "${#1}" -le 1024 ] || return 1
  case $1 in /* | '~/'*) ;; *) return 1 ;; esac
  # LC_ALL=C counts bytes. Unicode Cc is ASCII C0/DEL plus UTF-8 C2 80–9F.
  case $1 in
    *[$(printf '\001-\037\177')]* | *"$(printf '\302')"[$(printf '\200-\237')]*) return 1 ;;
  esac
}

imp_startup_unreserved() (
  # Do not let an alias of provisioning state become installer input.
  [ ! "$1" -ef "$IMP_INSTALL_LOCK" ] || return 1
  [ "$(stat -c %h -- "$1")" = 1 ] || return 1
  home=$(readlink -fn -- "$HOME" && printf .) || return 1
  path=$(readlink -fn -- "$1" && printf .) || return 1
  home=${home%.}
  case ${path%.} in
    "$home"/.imp-provision | "$home"/.imp-provision/* | \
    "$home"/.imp-install-rollback.* | "$home"/.local/share/imp/.install-backup.* | \
    *.imp-backup.????????) return 1 ;;
  esac
)

imp_startup_reason() {
  case $1 in /*) ;; *) echo invalid_path; return ;; esac
  case $1/ in */./* | */../* | *//*) echo invalid_path; return ;; esac
  if [ -L "$1" ]; then echo symlink; return; fi
  imp__entry_state "$1"
  case $imp__entry in absent) echo missing; return ;; unknown) echo invalid_path; return ;; esac
  if [ ! -f "$1" ]; then echo not_regular; return; fi
  if [ ! -O "$1" ]; then echo not_owned; return; fi
  if [ ! -r "$1" ] || [ ! -w "$1" ]; then echo not_writable; return; fi
  echo invalid_path
}

imp_attempt_id() {
  stamp=$(date -u +%Y%m%dT%H%M%SZ) && IFS= read -r uuid < /proc/sys/kernel/random/uuid || return 1
  new_id=$stamp-${uuid%%-*}
  imp_attempt_id_ok "$new_id" && printf '%s\n' "$new_id"
}

imp_outcome_defaults() {
  o_format=1 o_attempt=$attempt_id o_stage=admission o_transaction=not_completed o_reason=launch_failed
  o_install_exit=none o_report=not_reached o_mutation=none o_rollback=not_needed o_capture=not_reached
  o_verified=not_reached o_services=not_reached o_health=not_reached o_archive_sha256=none
  o_disposition=failed_no_changes
}

imp_publish_outcome() {
  outcome_tmp=$(mktemp -- "$attempt/outcome.XXXXXX") || return 1
  if imp_record_print o_ "$IMP_OUTCOME_KEYS" > "$outcome_tmp" &&
    imp_read_outcome "$outcome_tmp" "$attempt_id" "$IMP_ARCHIVE_SHA256" "$IMP_VERSION" &&
    sync -- "$outcome_tmp" && ln -T -- "$outcome_tmp" "$attempt/outcome"; then
    rm -f -- "$outcome_tmp"
    if sync -- "$attempt"; then return 0; fi
    # Do not advertise a terminal record whose publication failed to flush.
    rm -f -- "$attempt/outcome"
    return 1
  fi
  rm -f -- "$outcome_tmp"
  return 1
}

imp_write_phase() {
  phase_tmp=$(mktemp -- "$attempt/phase.XXXXXX") || return 1
  if printf '%s\n' "$1" > "$phase_tmp" && sync -- "$phase_tmp" &&
    mv -T -- "$phase_tmp" "$attempt/phase" && sync -- "$attempt"; then
    return 0
  fi
  rm -f -- "$phase_tmp"
  return 1
}

imp_fetch() {
  curl -q --proto '=https' --proto-redir '=https' --fail --silent --show-error --location \
    --connect-timeout 10 --max-time 120 --output "$1" "$release_url/$1"
}

# A rollback report can attest restoration without showing that those changes
# made it to stable storage. Flush every filesystem where it could have written.
imp_flush_rollback() {
  flushed_devices=
  for restored_path in "$HOME" "$HOME/.local/share/imp" "$HOME/.local/bin" "$HOME/.local/state/imp" \
    "$HOME/.config/imp" "$HOME/.config/systemd/user" "$startup"; do
    while [ ! -e "$restored_path" ]; do
      restored_path=${restored_path%/*}
      restored_path=${restored_path:-/}
    done
    restored_device=$(stat -c %d -- "$restored_path") || return 1
    case " $flushed_devices " in *" $restored_device "*) continue ;; esac
    sync -f -- "$restored_path" || return 1
    flushed_devices="$flushed_devices $restored_device"
  done
}

imp_runner_report() {
  imp__entry_state "$attempt/report"
  o_report=invalid
  if [ "$imp__entry" = absent ]; then o_report=missing; return; fi
  case $o_install_exit in 124 | 137) return ;; esac
  imp_read_report "$attempt/report" "$IMP_VERSION" && imp_confirm_file "$attempt/report" &&
    imp_read_report "$attempt/report" "$IMP_VERSION" || return 0
  case $o_install_exit:$r_exit in 4:0) ;; *) [ "$o_install_exit" = "$r_exit" ] || return 0 ;; esac
  case $r_mutation:$r_exit in
    none:1 | none:3 | none:75 | none:76 | started:*) ;;
    *) return ;;
  esac
  if [ "$r_rollback" = complete ]; then imp_flush_rollback || return 0; fi
  o_report=ok
}

imp_post_verify() {
  o_stage=post_verify o_reason=post_verify_failed o_verified=no o_disposition=installed_unverified
  if . "$attempt/$bundle/host-readiness.sh" &&
    [ "$(imp_fresh_verdict_locked 8)" = existing_installation ] &&
    [ "$(imp_release_version)" = "$IMP_VERSION" ] &&
    timeout --kill-after=2 15 "$HOME/.local/share/imp/current/bin/imp-server" runtime-check "$IMP_VERSION" &&
    [ "$(imp_direct_state)" = no ]; then
    o_stage=done o_reason=none o_verified=yes o_disposition=installed
  fi
  health_try=1
  while :; do
    o_services=inactive
    if [ "$(imp_service imp-relay.service)" = active ] && [ "$(imp_service imp-feed.service)" = active ]; then
      o_services=active
    fi
    o_health=$(imp_health)
    if [ "$o_services:$o_health" = active:ok ] || [ "$health_try" -ge 5 ]; then break; fi
    health_try=$((health_try + 1))
    sleep 1 || break
  done
}

imp_run_install() {
  o_stage=download o_reason=download_failed
  imp_write_phase download || return 2
  case $IMP_SOURCE in
    release)
      release_url=https://github.com/i-mud/imp/releases/download/v$IMP_VERSION
      imp_fetch "$archive" && imp_fetch "$archive.sha256" || return 0 ;;
    preseeded)
      if ! imp_path_ok preseed "$incoming"; then o_reason=preseed_missing; return 0; fi
      cp -- "$incoming" "$archive" || return 0 ;;
    *) return 2 ;;
  esac
  o_stage=verify o_reason=digest_mismatch
  imp_write_phase verify || return 2
  archive_hash=$(sha256sum -- "$archive") && [ "${archive_hash%% *}" = "$IMP_ARCHIVE_SHA256" ] || return 0
  o_archive_sha256=$IMP_ARCHIVE_SHA256
  if [ "$IMP_SOURCE" = release ]; then
    o_reason=sidecar_mismatch
    printf '%s  %s\n' "$IMP_ARCHIVE_SHA256" "$archive" | cmp -s -- - "$archive.sha256" || return 0
  fi
  o_stage=extract o_reason=extract_failed
  imp_write_phase extract || return 2
  tar -xzf "$archive" && [ -f "$bundle/install.sh" ] && [ -r "$bundle/host-readiness.sh" ] || return 0
  o_stage=install o_reason=installer_failed
  imp_write_phase install || return 2
  o_install_exit=0
  (cd -- "$bundle" && timeout --kill-after="$IMP_INSTALL_KILL_AFTER" "$IMP_INSTALL_TIMEOUT" ./install.sh \
    --connection ssh --fresh-only --tf-startup "$startup" --report "$attempt/report") > "$attempt/install.log" 2>&1 || o_install_exit=$?
  imp_runner_report
  case $o_install_exit in
    0 | 4)
      o_transaction=completed o_mutation=started o_rollback=not_needed o_capture=unknown
      if [ "$o_report" = ok ]; then o_capture=$(imp_report_capture); fi
      imp_write_phase post_verify || return 2
      imp_post_verify ;;
    *)
      o_disposition=unresolved o_mutation=unknown o_rollback=unknown o_capture=unknown
      if [ "$o_report" = ok ]; then
        o_mutation=$r_mutation o_rollback=$r_rollback o_capture=not_reached
        case $r_mutation:$r_rollback:$o_install_exit in
          none:not_needed:75) o_reason=installer_busy o_disposition=failed_no_changes ;;
          none:not_needed:*) o_reason=installer_refused o_disposition=failed_no_changes ;;
          started:complete:*) o_disposition=failed_rolled_back ;;
        esac
      elif [ "$o_install_exit" = 124 ] || [ "$o_install_exit" = 137 ]; then
        o_reason=installer_timeout
      fi
      ;;
  esac
}

imp_runner() {
  IMP_VERSION=$1 IMP_ARCHIVE_SHA256=$2 IMP_SOURCE=$3 IMP_INSTALL_TIMEOUT=$4 IMP_INSTALL_KILL_AFTER=$5
  startup=$6 attempt=$7 attempt_id=${7##*/}
  bundle=imp-server-$IMP_VERSION archive=imp-server-$IMP_VERSION-linux-x86_64.tar.gz
  incoming=$IMP_PROVISION_DIR/incoming/$archive
  [ /proc/self/fd/8 -ef "$IMP_INSTALL_LOCK" ] && flock -n 8 && cd -- "$attempt" || return 1
  # Nothing may run the installer until this start marker is durable.
  (set -C; printf '1\n' > started) && sync -- started "$attempt" || return 1
  imp_outcome_defaults
  imp_run_install && imp_publish_outcome || return 1
  case $o_disposition in
    installed | failed_no_changes | failed_rolled_back) rm -rf -- "$archive" "$archive.sha256" "$bundle" ;;
  esac
  return 0
}

imp_install() {
  imp_observation
  # Refuse known ineligibility without ever creating a lock or work directory.
  # A snapshot can refuse, but can never authorize, an installation.
  if [ "$verdict" != eligible ]; then imp_refuse refused "$verdict"; return; fi
  if ! mkdir -p -m 700 -- "${IMP_INSTALL_LOCK%/*}" || ! imp_path_ok lock "$IMP_INSTALL_LOCK"; then
    verdict=unsafe_paths
    imp_refuse refused "$verdict"
    return
  fi
  if imp_install_locked 8<>"$IMP_INSTALL_LOCK"; then return; fi
  verdict=unsafe_paths
  imp_refuse refused "$verdict"
}

imp_install_locked() {
  verdict=$(imp_fresh_verdict_locked 8)
  if [ "$verdict" = lock_not_held ]; then
    verdict=install_in_progress fact_lock=held
    imp_scan_attempts observed
    imp_refuse refused "$verdict"
    return
  fi
  fact_lock=held
  imp_scan_attempts locked
  imp_attempt_verdict
  if [ "$verdict" != eligible ]; then imp_refuse refused "$verdict"; return; fi
  # Preserve trailing newlines for validation. Roundtrip excludes NUL
  # (silently discarded by some shells).
  if ! startup=$(printf '%s' "$IMP_STARTUP_B64" | base64 -d && printf .); then
    imp_refuse invalid_startup_file invalid_path
    return
  fi
  startup=${startup%.}
  if [ "$(printf '%s' "$startup" | base64 -w 0)" != "$IMP_STARTUP_B64" ] ||
    ! imp_startup_syntax_ok "$startup"; then
    imp_refuse invalid_startup_file invalid_path
    return
  fi
  case $startup in '~/'*) startup=$HOME/${startup#\~/} ;; esac
  if ! imp_startup_syntax_ok "$startup"; then
    imp_refuse invalid_startup_file invalid_path
    return
  fi
  if ! imp_path_ok startup "$startup" || ! imp_startup_unreserved "$startup"; then
    imp_refuse invalid_startup_file "$(imp_startup_reason "$startup")"
    return
  fi
  archive=imp-server-$IMP_VERSION-linux-x86_64.tar.gz
  if [ "$IMP_SOURCE" = preseeded ]; then
    incoming=$IMP_PROVISION_DIR/incoming/$archive
    imp__entry_state "$incoming"
    if [ "$imp__entry" = absent ]; then imp_refuse preseed_missing 1; return; fi
    if ! imp_path_ok preseed "$incoming"; then
      verdict=unsafe_paths
      imp_refuse refused "$verdict"
      return
    fi
  fi
  if ! new_attempt_id=$(imp_attempt_id) ||
    ! mkdir -p -m 700 -- "$IMP_PROVISION_DIR/attempts" ||
    ! imp_path_ok workdir "$IMP_PROVISION_DIR" || ! imp_path_ok workdir "$IMP_PROVISION_DIR/attempts"; then
    verdict=unsafe_paths
    imp_refuse refused "$verdict"
    return
  fi
  attempt=$IMP_PROVISION_DIR/attempts/$new_attempt_id
  if ! mkdir -m 700 -- "$attempt"; then
    verdict=unsafe_paths
    imp_refuse refused "$verdict"
    return
  fi
  attempt_id=$new_attempt_id
  if imp_path_ok workdir "$attempt" &&
    sync -- "$HOME" "$IMP_PROVISION_DIR" "$IMP_PROVISION_DIR/attempts" "$attempt" &&
    (set -C; : > "$attempt/runner.log"); then
    setsid -w /bin/sh -c "$IMP_SCRIPT" imp-runner runner "$IMP_VERSION" "$IMP_ARCHIVE_SHA256" \
      "$IMP_SOURCE" "$IMP_INSTALL_TIMEOUT" "$IMP_INSTALL_KILL_AFTER" "$startup" "$attempt" \
      8>&8 </dev/null >> "$attempt/runner.log" 2>&1 &
    runner_pid=$!
    imp_wire admitted "$attempt_id"
    # The child's exit status cannot prove that the installer did not run.
    wait "$runner_pid" || :
  else
    imp_wire admitted "$attempt_id"
    # These synchronous failures occurred before any launch was attempted.
    if imp_path_ok workdir "$attempt"; then
      imp_outcome_defaults
      imp_publish_outcome || :
    fi
  fi
  attempt_state=unresolved attempt_phase=$(imp_attempt_phase "$attempt")
  if imp_confirm_file "$attempt/outcome" &&
    imp_read_outcome "$attempt/outcome" "$attempt_id" "$IMP_ARCHIVE_SHA256" "$IMP_VERSION"; then
    attempt_state=$o_disposition
    imp_attempt_evidence
  fi
  verdict=$(imp_fresh_verdict_locked 8)
  case $attempt_state in unresolved | installed_unverified) verdict=needs_recovery ;; esac
  imp_facts
}

main() {
  LC_ALL=C
  export LC_ALL
  umask 077
  if [ "${1-}" = runner ]; then shift; imp_runner "$@"; return; fi
  [ "$#" -eq 9 ] || return 1
  unset IMP_SCRIPT
  IMP_SCRIPT=$1 IMP_OP=$2 IMP_VERSION=$3 IMP_ARCHIVE_SHA256=$4 IMP_SOURCE=$5 IMP_STARTUP_B64=$6
  IMP_REQUIRED_KB=$7 IMP_INSTALL_TIMEOUT=$8 IMP_INSTALL_KILL_AFTER=$9
  case $IMP_OP in probe | install) ;; *) return 1 ;; esac
  imp_version_ok "$IMP_VERSION" && imp_digest_ok "$IMP_ARCHIVE_SHA256" || return 1
  case $IMP_SOURCE in release | preseeded) ;; *) return 1 ;; esac
  imp_wire begin "$IMP_OP"
  case $IMP_OP in
    probe)
      imp_observation
      if [ -n "$attempt_evidence" ]; then printf '%s\n' "$attempt_evidence"; fi
      imp_wire attempt_resolved "$attempt_resolved"
      imp_facts
      ;;
    install) imp_install ;;
  esac
  imp_wire end "$IMP_OP"
}

main "$@"
