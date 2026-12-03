# shellcheck shell=sh
# Disk grammar shared with provision-contract.json and the native parser.
IMP_OUTCOME_KEYS='format attempt stage transaction reason install_exit report mutation rollback capture verified services health archive_sha256 disposition'
IMP_REPORT_KEYS='format version mode transaction exit mutation rollback startup hook hook_bom hook_legacy hook_multiple services relay_health linger'

imp_attempt_id_ok() {
  case $1 in
    [0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]T[0-9][0-9][0-9][0-9][0-9][0-9]Z-????????)
      case ${1##*-} in *[!0-9a-f]*) return 1 ;; esac ;;
    *) return 1 ;;
  esac
}

imp_version_ok() {
  case $1 in
    '' | .* | *. | *..* | *[!0-9.]*) return 1 ;;
    *.*.*.*) return 1 ;;
    *.*.*) return 0 ;;
    *) return 1 ;;
  esac
}

imp_digest_ok() {
  [ "${#1}" -eq 64 ] || return 1
  case $1 in *[!a-f0-9]*) return 1 ;; esac
}

imp_record_print() {
  rec_print_keys=$2 rec_wire_prefix=${3-}
  case $1 in
    o_) set -- "$o_format" "$o_attempt" "$o_stage" "$o_transaction" "$o_reason" "$o_install_exit" "$o_report" \
      "$o_mutation" "$o_rollback" "$o_capture" "$o_verified" "$o_services" "$o_health" "$o_archive_sha256" "$o_disposition" ;;
    r_) set -- "$r_format" "$r_version" "$r_mode" "$r_transaction" "$r_exit" "$r_mutation" "$r_rollback" \
      "$r_startup" "$r_hook" "$r_hook_bom" "$r_hook_legacy" "$r_hook_multiple" "$r_services" "$r_relay_health" "$r_linger" ;;
    *) return 1 ;;
  esac
  for rec_print_key in $rec_print_keys; do
    printf '%s%s=%s\n' "$rec_wire_prefix" "$rec_print_key" "$1" || return 1
    shift
  done
}

imp_attempt_evidence() {
  imp_record_print o_ "$IMP_OUTCOME_KEYS" 'IMP1 o_'
  if [ "$o_report" = ok ]; then imp_record_print r_ "$IMP_REPORT_KEYS" 'IMP1 r_'; fi
}

imp_record_read() {
  [ ! -L "$1" ] && [ -f "$1" ] && [ -r "$1" ] && imp_owner_mode_ok "$1" || return 1
  rec_size=$(stat -c %s -- "$1") && [ "$rec_size" -le 4096 ] || return 1
  rec_file=$1 rec_kind=$2 rec_keys=$3
  shift 3
  {
    for rec_key in $rec_keys; do
      IFS= read -r rec_line || return 1
      [ "${#rec_line}" -le 248 ] || return 1
      case $rec_line in "$rec_key="*) rec_value=${rec_line#*=} ;; *) return 1 ;; esac
      set -- "$@" "$rec_value"
    done
  } < "$rec_file" || return 1
  case $rec_kind in
    o_)
      o_format=$1 o_attempt=$2 o_stage=$3 o_transaction=$4 o_reason=$5 o_install_exit=$6 o_report=$7
      o_mutation=$8 o_rollback=$9 o_capture=${10} o_verified=${11} o_services=${12} o_health=${13}
      o_archive_sha256=${14} o_disposition=${15}
      ;;
    r_)
      r_format=$1 r_version=$2 r_mode=$3 r_transaction=$4 r_exit=$5 r_mutation=$6 r_rollback=$7 r_startup=$8
      r_hook=$9 r_hook_bom=${10} r_hook_legacy=${11} r_hook_multiple=${12} r_services=${13} r_relay_health=${14} r_linger=${15}
      ;;
    *) return 1 ;;
  esac
  # Some shells discard NUL in read. A byte comparison also rejects trailing
  # data (including blank lines) and non-canonical line endings.
  imp_record_print "$rec_kind" "$rec_keys" | cmp -s -- - "$rec_file"
}

imp_exit_ok() {
  case $1 in
    [0-9] | [1-9][0-9] | [1-9][0-9][0-9]) [ "$1" -le 255 ] ;;
    *) return 1 ;;
  esac
}

imp_read_report() {
  imp_record_read "$1" r_ "$IMP_REPORT_KEYS" || return 1
  [ "$r_format:$r_mode" = 1:fresh_only ] && imp_exit_ok "$r_exit" || return 1
  if [ "$r_version" = unknown ]; then
    [ "$r_transaction:$r_mutation:$r_rollback" = not_completed:none:not_needed ] || return 1
  else
    imp_version_ok "$r_version" || return 1
    [ -z "${2-}" ] || [ "$r_version" = "$2" ] || return 1
  fi
  # Exactly one character per flag, even when adjacent fields are empty.
  case $r_hook_bom:$r_hook_legacy:$r_hook_multiple in [01]:[01]:[01]) ;; *) return 1 ;; esac
  case $r_hook in exact | existing | nested | review | inserted | not_reached) ;; *) return 1 ;; esac
  case $r_transaction:$r_exit in
    completed:0)
      [ "$r_mutation:$r_rollback:$r_services" = started:not_needed:active ] || return 1
      case $r_relay_health in answered | unavailable | unchecked) ;; *) return 1 ;; esac
      case $r_linger in yes | no | unknown) ;; *) return 1 ;; esac
      case $r_hook:$r_startup in inserted:modified | exact:unchanged | existing:unchanged | nested:unchanged | review:unchanged) ;; *) return 1 ;; esac
      ;;
    not_completed:0 | not_completed:4) return 1 ;;
    not_completed:*)
      [ "$r_services:$r_relay_health:$r_linger" = not_reached:not_reached:not_reached ] || return 1
      case $r_mutation:$r_rollback:$r_startup in
        none:not_needed:unchanged) [ "$r_hook" = not_reached ] || return 1 ;;
        started:complete:unchanged | started:complete:restored) ;;
        started:incomplete:unchanged | started:incomplete:restored | started:incomplete:unknown | \
        started:services_unconfirmed:unchanged | started:services_unconfirmed:restored | started:services_unconfirmed:unknown) ;;
        *) return 1 ;;
      esac
      ;;
    *) return 1 ;;
  esac
}

imp_report_capture() {
  case $r_hook:$r_hook_bom$r_hook_legacy$r_hook_multiple in
    *:*1* | nested:* | review:*) echo review_required ;;
    exact:* | existing:*) echo present ;;
    inserted:*) echo inserted ;;
    *) echo unknown ;;
  esac
}

# Validate the complete row, not just the disposition, before trusting any
# attempt. A usable report has to agree with the outcome that refers to it.
# The live install binds digest and report version to its request; a historical
# read has no such binding and validates these values against their disk grammar.
imp_read_outcome() {
  imp_record_read "$1" o_ "$IMP_OUTCOME_KEYS" || return 1
  [ "$o_format" = 1 ] && [ "$o_attempt" = "$2" ] && imp_attempt_id_ok "$o_attempt" || return 1
  if [ "$o_archive_sha256" != none ]; then
    imp_digest_ok "$o_archive_sha256" || return 1
    [ -z "${3-}" ] || [ "$o_archive_sha256" = "$3" ] || return 1
  fi
  case $o_stage:$o_reason in
    admission:launch_failed | download:download_failed | download:preseed_missing | verify:digest_mismatch)
      [ "$o_archive_sha256" = none ] || return 1 ;;
    verify:sidecar_mismatch | extract:extract_failed | install:* | done:none | post_verify:post_verify_failed)
      [ "$o_archive_sha256" != none ] || return 1 ;;
    *) return 1 ;;
  esac
  case $o_stage in
    admission | download | verify | extract)
      [ "$o_transaction:$o_install_exit:$o_report:$o_mutation:$o_rollback:$o_capture:$o_verified:$o_services:$o_health:$o_disposition" = \
        not_completed:none:not_reached:none:not_needed:not_reached:not_reached:not_reached:not_reached:failed_no_changes ]
      return ;;
  esac
  case $o_report in ok | missing | invalid) ;; *) return 1 ;; esac
  case $o_reason in
    installer_busy | installer_refused | installer_failed | installer_timeout | none | post_verify_failed) ;;
    *) return 1 ;;
  esac
  if [ "$o_install_exit" != none ]; then imp_exit_ok "$o_install_exit" || return 1; fi
  if [ "$o_report" = ok ]; then
    imp_read_report "${1%/*}/report" "${4-}" || return 1
    [ "$r_transaction:$r_mutation:$r_rollback" = "$o_transaction:$o_mutation:$o_rollback" ] || return 1
    case $o_install_exit:$r_exit in 4:0) ;; *) [ "$o_install_exit" = "$r_exit" ] || return 1 ;; esac
  fi
  if [ "$o_stage" = install ]; then
    [ "$o_transaction:$o_verified:$o_services:$o_health" = not_completed:not_reached:not_reached:not_reached ] || return 1
    case $o_install_exit in 0 | 4) return 1 ;; esac
    case $o_report:$o_install_exit in
      ok:124 | ok:137) return 1 ;;
      ok:*)
        [ "$o_capture" = not_reached ] || return 1
        case $o_reason:$o_install_exit:$o_mutation:$o_rollback:$o_disposition in
          installer_refused:1:none:not_needed:failed_no_changes | \
          installer_refused:3:none:not_needed:failed_no_changes | \
          installer_refused:76:none:not_needed:failed_no_changes | \
          installer_busy:75:none:not_needed:failed_no_changes | \
          installer_failed:*:started:complete:failed_rolled_back | \
          installer_failed:*:started:incomplete:unresolved | \
          installer_failed:*:started:services_unconfirmed:unresolved) return 0 ;;
          *) return 1 ;;
        esac ;;
      missing:* | invalid:*)
        [ "$o_mutation:$o_rollback:$o_capture:$o_disposition" = unknown:unknown:unknown:unresolved ] || return 1
        case $o_reason:$o_install_exit in
          installer_timeout:124 | installer_timeout:137) return 0 ;;
          installer_failed:124 | installer_failed:137) return 1 ;;
          installer_failed:*) return 0 ;;
          *) return 1 ;;
        esac ;;
      *) return 1 ;;
    esac
  fi
  [ "$o_transaction:$o_mutation:$o_rollback" = completed:started:not_needed ] || return 1
  case $o_install_exit in 0 | 4) ;; *) return 1 ;; esac
  case $o_report in
    ok) [ "$o_capture" = "$(imp_report_capture)" ] || return 1 ;;
    missing | invalid) [ "$o_capture" = unknown ] || return 1 ;;
    *) return 1 ;;
  esac
  case $o_services:$o_health in active:ok | active:failed | active:unchecked | inactive:ok | inactive:failed | inactive:unchecked) ;; *) return 1 ;; esac
  case $o_stage:$o_verified:$o_disposition in done:yes:installed | post_verify:no:installed_unverified) ;; *) return 1 ;; esac
}
