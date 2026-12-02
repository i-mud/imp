use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::managed_check::CheckResult;

pub(crate) const MAX_STDOUT_BYTES: usize = 64 * 1024;
const MAX_RECORD_BYTES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    Probe,
    Install,
}

impl Operation {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Probe => "probe",
            Self::Install => "install",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub(crate) enum SetupOutcome {
    Unavailable,
    Failed { reason: CheckResult },
    CommandUnavailable,
    InvalidResponse,
    Server { report: ServerReport },
    Refused { report: ServerReport },
    InvalidStartupFile,
    PreseedMissing,
    Attempt {
        report: ServerReport,
        attempt: AttemptSummary,
    },
    Stopped,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerReport {
    verdict: String,
    expected_version: String,
    installation: Installation,
    missing: Vec<String>,
    warnings: Vec<&'static str>,
    last_attempt: Option<AttemptSummary>,
}

#[derive(Debug, Serialize)]
struct Installation {
    state: String,
    version: String,
    direct: String,
    relay: String,
    feed: String,
    health: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AttemptSummary {
    id: String,
    state: String,
    phase: Option<String>,
    reason: String,
    hook: String,
    installed: bool,
    verified: bool,
    services_active: bool,
    health_confirmed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ParseError {
    NoBegin,
    Invalid,
}

use ParseError::Invalid;

type Grammar = HashMap<String, String>;
type Words<'a> = HashMap<&'a str, &'a str>;

#[derive(Deserialize)]
struct Contract {
    facts: Grammar,
    repeatable: Vec<String>,
    optional_facts: Vec<String>,
    fact_verdicts: HashMap<String, Grammar>,
    admission: Grammar,
    outcome: Grammar,
    report: Grammar,
    preinstall_reasons: HashMap<String, Grammar>,
    outcome_rows: Vec<Grammar>,
}

const CONTRACT_JSON: &str = include_str!("../../../../../deploy/provision-contract.json");
static CONTRACT: LazyLock<Contract> =
    LazyLock::new(|| serde_json::from_str(CONTRACT_JSON).expect("embedded provision contract"));

fn digits(value: &[u8]) -> bool {
    !value.is_empty() && value.iter().all(u8::is_ascii_digit)
}

fn hex(value: &[u8], len: usize) -> bool {
    value.len() == len
        && value.iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

fn matches_pattern(value: &str, pattern: &str) -> bool {
    pattern.split('|').any(|part| {
        let bytes = value.as_bytes();
        match part {
            "[a-z0-9._-]{1,32}" => {
                (1..=32).contains(&bytes.len())
                    && bytes.iter().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(c)
                    })
            }
            r"[0-9]+\.[0-9]+" => value
                .split_once('.')
                .is_some_and(|(first, second)| digits(first.as_bytes()) && digits(second.as_bytes())),
            r"[0-9]+\.[0-9]+\.[0-9]+" => value.split_once('.').is_some_and(|(first, rest)| {
                digits(first.as_bytes()) && matches_pattern(rest, r"[0-9]+\.[0-9]+")
            }),
            "[0-9]{1,18}" => bytes.len() <= 18 && digits(bytes),
            "[0-9]{1,3}" => value.parse::<u8>().is_ok_and(|code| {
                digits(bytes) && bytes.len() <= 3 && (code == 0 && value == "0" || bytes[0] != b'0')
            }),
            "[0-9a-f]{64}" => hex(bytes, 64),
            "[0-9]{8}T[0-9]{6}Z-[0-9a-f]{8}" => {
                bytes.len() == 25
                    && digits(&bytes[..8])
                    && bytes[8] == b'T'
                    && digits(&bytes[9..15])
                    && &bytes[15..17] == b"Z-"
                    && hex(&bytes[17..], 8)
            }
            literal => {
                literal.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                    && value == literal
            }
        }
    })
}

fn valid_word(grammar: &Grammar, key: &str, value: &str) -> bool {
    grammar
        .get(key)
        .is_some_and(|pattern| matches_pattern(value, pattern))
}

fn matches_row(words: &Words<'_>, row: &Grammar) -> bool {
    row.iter()
        .all(|(key, pattern)| matches_pattern(words[key.as_str()], pattern))
}

fn valid_facts(facts: &Words<'_>, missing: &[&str], owns_lock: bool) -> bool {
    let (verdict, lock, imp) = (facts["verdict"], facts["lock"], facts["imp"]);
    let (id, state, phase) = (
        facts["attempt_id"],
        facts["attempt_state"],
        facts["attempt_phase"],
    );
    if (id == "none") != (state == "none")
        || (id == "none" && phase != "none")
        || (state == "running" && lock != "held")
        || (lock == "unsafe" && !matches!(verdict, "unsafe_paths" | "missing_prerequisites"))
        || (imp != "present" && facts["imp_version"] != "none")
        || (imp == "absent" && facts["direct"] == "yes")
        || (missing.contains(&"user_manager") != (facts["user_manager"] == "unavailable"))
    {
        return false;
    }
    (verdict != "eligible" || ((lock != "held" || owns_lock) && missing.is_empty()))
        && CONTRACT
            .fact_verdicts
            .get(verdict)
            .is_none_or(|row| matches_row(facts, row))
}

fn valid_report(o: &Words<'_>, r: &Words<'_>, version: &str) -> bool {
    if r["mode"] != "fresh_only"
        || r["transaction"] != o["transaction"]
        || r["mutation"] != o["mutation"]
        || r["rollback"] != o["rollback"]
    {
        return false;
    }
    if o["transaction"] == "completed" {
        let capture = if ["hook_bom", "hook_legacy", "hook_multiple"]
            .into_iter()
            .any(|key| r[key] == "1")
        {
            "review_required"
        } else {
            match r["hook"] {
                "inserted" => "inserted",
                "exact" | "existing" => "present",
                _ => "review_required",
            }
        };
        let startup = if r["hook"] == "inserted" {
            "modified"
        } else {
            "unchanged"
        };
        return r["version"] == version
            && r["exit"] == "0"
            && r["services"] == "active"
            && r["relay_health"] != "not_reached"
            && r["linger"] != "not_reached"
            && r["hook"] != "not_reached"
            && r["startup"] == startup
            && o["capture"] == capture;
    }
    r["exit"] == o["install_exit"]
        && (r["version"] == version || (r["version"] == "unknown" && r["mutation"] == "none"))
        && r["services"] == "not_reached"
        && r["relay_health"] == "not_reached"
        && r["linger"] == "not_reached"
        && (r["mutation"] != "none" || (r["startup"] == "unchanged" && r["hook"] == "not_reached"))
        && (r["rollback"] != "complete" || matches!(r["startup"], "unchanged" | "restored"))
}

fn valid_outcome(
    o: &Words<'_>,
    r: &Words<'_>,
    facts: &Words<'_>,
    version: &str,
    digest: &str,
) -> bool {
    let archive = o["archive_sha256"];
    if o["attempt"] != facts["attempt_id"]
        || o["disposition"] != facts["attempt_state"]
        || (archive != "none" && archive != digest)
        || !CONTRACT.outcome_rows.iter().any(|row| matches_row(o, row))
        || (o["report"] == "ok" && (r.is_empty() || !valid_report(o, r, version)))
        || (o["report"] != "ok" && !r.is_empty())
    {
        return false;
    }
    match o["stage"] {
        "admission" | "download" | "verify" | "extract" => CONTRACT
            .preinstall_reasons
            .get(o["reason"])
            .is_some_and(|row| matches_row(o, row)),
        "install" => match (o["reason"], o["install_exit"], o["report"]) {
            ("installer_refused", "1" | "3" | "76", "ok")
            | ("installer_busy", "75", "ok")
            | ("installer_timeout", "124" | "137", "missing" | "invalid") => true,
            ("installer_failed", "none", "missing" | "invalid") => true,
            ("installer_failed", exit, _) => !matches!(exit, "0" | "4" | "124" | "137" | "none"),
            _ => false,
        },
        "done" | "post_verify" => {
            o["health"] == facts["health"]
                && (o["report"] == "ok" || o["capture"] == "unknown")
                && match (o["stage"], o["reason"], o["verified"], o["disposition"]) {
                    ("done", "none", "yes", "installed") => {
                        facts["imp"] == "present"
                            && facts["imp_version"] == version
                            && facts["direct"] == "no"
                    }
                    ("post_verify", "post_verify_failed", "no", "installed_unverified") => true,
                    _ => false,
                }
        }
        _ => false,
    }
}

pub(crate) fn parse(
    op: Operation,
    stdout: &[u8],
    version: &str,
    digest: &str,
    required_kb: u64,
) -> Result<SetupOutcome, ParseError> {
    if stdout.len() > MAX_STDOUT_BYTES {
        return Err(Invalid);
    }
    let grammar = &*CONTRACT;
    let (mut began, mut ended) = (false, false);
    let mut admission = None;
    let mut facts = Words::new();
    let mut outcome = Words::new();
    let mut report = Words::new();
    let mut missing = Vec::new();
    for line in stdout.split_inclusive(|&byte| byte == b'\n') {
        let Some(rest) = line.strip_prefix(b"IMP1") else {
            continue;
        };
        if rest.first().is_some_and(|&byte| !byte.is_ascii_whitespace()) {
            continue;
        }
        if ended || line.len() > MAX_RECORD_BYTES {
            return Err(Invalid);
        }
        let record = rest
            .strip_prefix(b" ")
            .and_then(|line| line.strip_suffix(b"\n"))
            .ok_or(Invalid)?;
        let (key, value) = std::str::from_utf8(record)
            .map_err(|_| Invalid)?
            .split_once('=')
            .ok_or(Invalid)?;
        if !began {
            if key != "begin" || value != op.as_str() {
                return Err(Invalid);
            }
            began = true;
            continue;
        }
        if key == "end" {
            if value != op.as_str() {
                return Err(Invalid);
            }
            ended = true;
        } else if valid_word(&grammar.admission, key, value) {
            if op != Operation::Install
                || admission.is_some()
                || !facts.is_empty()
                || !missing.is_empty()
            {
                return Err(Invalid);
            }
            admission = Some((key, value));
        } else if op == Operation::Install && admission.is_none() {
            return Err(Invalid);
        } else if let Some(key) = key.strip_prefix("o_") {
            if !matches!(admission, Some(("admitted", _)))
                || !report.is_empty()
                || !facts.is_empty()
                || !missing.is_empty()
                || !valid_word(&grammar.outcome, key, value)
                || outcome.insert(key, value).is_some()
            {
                return Err(Invalid);
            }
        } else if let Some(key) = key.strip_prefix("r_") {
            if outcome.len() != grammar.outcome.len()
                || !facts.is_empty()
                || !missing.is_empty()
                || !valid_word(&grammar.report, key, value)
                || report.insert(key, value).is_some()
            {
                return Err(Invalid);
            }
        } else if !valid_word(&grammar.facts, key, value) {
            return Err(Invalid);
        } else if grammar.repeatable.iter().any(|repeatable| repeatable == key) {
            if missing.contains(&value) {
                return Err(Invalid);
            }
            missing.push(value);
        } else if facts.insert(key, value).is_some() {
            return Err(Invalid);
        }
    }
    if !began {
        return Err(ParseError::NoBegin);
    }
    let owns_lock = matches!(
        admission,
        Some(("admitted" | "invalid_startup_file" | "preseed_missing", _))
    );
    if !ended
        || grammar
            .facts
            .keys()
            .any(|key| !facts.contains_key(key.as_str()) && !grammar.optional_facts.contains(key))
        || (!outcome.is_empty() && outcome.len() != grammar.outcome.len())
        || (!report.is_empty() && report.len() != grammar.report.len())
        || !valid_facts(&facts, &missing, owns_lock)
        || (owns_lock && facts["lock"] != "held")
    {
        return Err(Invalid);
    }
    if let Some(("admitted", id)) = admission {
        if id != facts["attempt_id"]
            || (matches!(facts["attempt_state"], "unresolved" | "installed_unverified")
                && facts["verdict"] != "needs_recovery")
            || (outcome.is_empty() && facts["attempt_state"] != "unresolved")
            || (!outcome.is_empty() && !valid_outcome(&outcome, &report, &facts, version, digest))
        {
            return Err(Invalid);
        }
    }

    let mut warnings = Vec::new();
    if facts["disk_kb"].parse::<u64>().is_ok_and(|kb| kb < required_kb) {
        warnings.push("low_disk");
    }
    match facts["linger"] {
        "no" => warnings.push("linger_off"),
        "unknown" => warnings.push("linger_unknown"),
        _ => {}
    }
    let state = facts["attempt_state"];
    let last_attempt = (state != "none").then(|| AttemptSummary {
        id: facts["attempt_id"].to_owned(),
        state: state.to_owned(),
        phase: Some(facts["attempt_phase"])
            .filter(|&phase| phase != "none")
            .map(str::to_owned),
        reason: outcome.get("reason").copied().unwrap_or("unknown").to_owned(),
        hook: outcome
            .get("capture")
            .copied()
            .filter(|&hook| hook != "not_reached")
            .unwrap_or("unknown")
            .to_owned(),
        installed: matches!(state, "installed" | "installed_unverified"),
        verified: state == "installed",
        services_active: outcome.get("services") == Some(&"active"),
        health_confirmed: outcome.get("health") == Some(&"ok"),
    });
    let report = ServerReport {
        verdict: facts["verdict"].to_owned(),
        expected_version: version.to_owned(),
        installation: Installation {
            state: facts["imp"].to_owned(),
            version: facts["imp_version"].to_owned(),
            direct: facts["direct"].to_owned(),
            relay: facts["relay"].to_owned(),
            feed: facts["feed"].to_owned(),
            health: facts["health"].to_owned(),
        },
        missing: missing.into_iter().map(str::to_owned).collect(),
        warnings,
        last_attempt,
    };
    match admission {
        None if op == Operation::Probe => Ok(SetupOutcome::Server { report }),
        Some(("refused", reason)) if reason == report.verdict => Ok(SetupOutcome::Refused { report }),
        Some(("invalid_startup_file", _)) if report.verdict == "eligible" => {
            Ok(SetupOutcome::InvalidStartupFile)
        }
        Some(("preseed_missing", _)) if report.verdict == "eligible" => {
            Ok(SetupOutcome::PreseedMissing)
        }
        Some(("admitted", _)) => {
            let attempt = report.last_attempt.clone().ok_or(Invalid)?;
            Ok(SetupOutcome::Attempt { report, attempt })
        }
        _ => Err(Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const VALID: &str =
        include_str!("../../../../../tests/fixtures/provision-records/valid-install.txt");
    const INVALID: &str =
        include_str!("../../../../../tests/fixtures/provision-records/invalid.json");
    const VERSION: &str = "1.2.3";
    const DIGEST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn parse_install(wire: impl AsRef<[u8]>) -> Result<SetupOutcome, ParseError> {
        parse(Operation::Install, wire.as_ref(), VERSION, DIGEST, 101)
    }

    fn attempt(wire: &str) -> AttemptSummary {
        match parse_install(wire).unwrap() {
            SetupOutcome::Attempt { attempt, .. } => attempt,
            other => panic!("expected an attempt, got {other:?}"),
        }
    }

    fn reply(
        overrides: &[(&str, &str)],
        skip: impl Fn(&str) -> bool,
    ) -> String {
        VALID
            .lines()
            .filter_map(|line| {
                let Some((key, _)) = line.strip_prefix("IMP1 ").and_then(|line| line.split_once('=')) else {
                    return Some(format!("{line}\n"));
                };
                if skip(key) {
                    return None;
                }
                Some(match overrides.iter().find(|&&(field, _)| field == key) {
                    Some((_, value)) => format!("IMP1 {key}={value}\n"),
                    None => format!("{line}\n"),
                })
            })
            .collect()
    }

    #[test]
    fn rejects_shared_malformed_corpus() {
        #[derive(Deserialize)]
        struct Case<'a> {
            name: &'a str,
            from: String,
            to: String,
        }
        let cases: Vec<Case<'_>> = serde_json::from_str(INVALID).unwrap();
        assert!(parse_install(VALID).is_ok());
        for case in cases {
            assert_eq!(VALID.matches(&case.from).count(), 1, "{}", case.name);
            let wire = VALID.replacen(&case.from, &case.to, 1);
            assert_eq!(parse_install(wire).unwrap_err(), Invalid, "{}", case.name);
        }
    }

    #[test]
    fn stdout_and_line_limits_include_noise_and_newline() {
        let caps: Value = serde_json::from_str(CONTRACT_JSON).unwrap();
        assert_eq!(caps["format"], 1);
        assert_eq!(caps["limits"]["stdout_bytes"], MAX_STDOUT_BYTES);
        assert_eq!(caps["limits"]["record_bytes"], MAX_RECORD_BYTES);

        assert_eq!(parse_install(b"\xffbanner\n").unwrap_err(), ParseError::NoBegin);
        assert_eq!(parse_install(b"IMP1\tbegin=install\n").unwrap_err(), Invalid);
        assert_eq!(parse_install(b"IMP1 begin=\xff\n").unwrap_err(), Invalid);
        let mut wire = VALID.as_bytes().to_vec();
        wire.resize(MAX_STDOUT_BYTES, 0xff);
        assert!(parse_install(&wire).is_ok());
        wire.push(0xff);
        assert_eq!(parse_install(wire).unwrap_err(), Invalid);

        let room = MAX_RECORD_BYTES - "IMP1 glibc=2.\n".len();
        let glibc = format!("2.{}", "0".repeat(room));
        let wire = reply(&[("glibc", &glibc)], |_| false);
        assert!(parse_install(wire).is_ok());
        let glibc = format!("{glibc}0");
        let wire = reply(&[("glibc", &glibc)], |_| false);
        assert_eq!(parse_install(wire).unwrap_err(), Invalid);
    }

    #[test]
    fn serializes_sanitized_evidence_and_warnings() {
        let result = serde_json::to_value(parse_install(VALID).unwrap()).unwrap();
        assert_eq!(result["result"], "attempt");
        assert_eq!(result["report"]["warnings"], serde_json::json!(["low_disk", "linger_off"]));
        assert_eq!(result["report"]["expectedVersion"], VERSION);
        assert_eq!(result["attempt"], result["report"]["lastAttempt"]);
        assert_eq!(result["attempt"]["phase"], "post_verify");
        assert_eq!(result["attempt"]["healthConfirmed"], true);
        assert_eq!(result["attempt"]["servicesActive"], true);
        assert_eq!(result["attempt"]["hook"], "inserted");
        assert_eq!(result["report"]["installation"]["state"], "present");
        assert!(!result.to_string().contains("Login banner"));
        assert!(!result.to_string().contains(DIGEST));
    }

    #[test]
    fn probe_and_non_admitted_install_require_matching_facts() {
        let facts = [
            ("imp", "absent"),
            ("imp_version", "none"),
            ("lock", "absent"),
            ("verdict", "eligible"),
            ("attempt_id", "none"),
            ("attempt_state", "none"),
            ("attempt_phase", "none"),
        ];
        let empty_facts = reply(&facts, |key| {
            key.starts_with("o_") || key.starts_with("r_") || key == "admitted"
        });
        let probe = empty_facts.replace("=install\n", "=probe\n");
        let parse_probe = |wire: &str| parse(Operation::Probe, wire.as_bytes(), VERSION, DIGEST, 100);
        assert!(matches!(parse_probe(&probe), Ok(SetupOutcome::Server { .. })));
        let missing = probe.replace(
            "IMP1 verdict=eligible",
            "IMP1 missing=ls\nIMP1 missing=date\nIMP1 verdict=missing_prerequisites",
        );
        let result = serde_json::to_value(parse_probe(&missing).unwrap()).unwrap();
        assert_eq!(result["report"]["missing"], serde_json::json!(["ls", "date"]));
        let duplicate = missing.replace("IMP1 missing=date", "IMP1 missing=ls");
        assert_eq!(parse_probe(&duplicate).unwrap_err(), Invalid);
        assert_eq!(parse_install(&empty_facts).unwrap_err(), Invalid);

        let add_marker = |record: &str| empty_facts.replace(
            "IMP1 begin=install\n",
            &format!("IMP1 begin=install\nIMP1 {record}\n"),
        );
        let unsafe_path = add_marker("refused=unsafe_paths").replace("verdict=eligible", "verdict=unsafe_paths");
        assert!(matches!(parse_install(&unsafe_path), Ok(SetupOutcome::Refused { .. })));
        let refused_with_wrong_verdict = unsafe_path.replace("verdict=unsafe_paths", "verdict=eligible");
        assert_eq!(parse_install(refused_with_wrong_verdict).unwrap_err(), Invalid);
        let bad_startup = add_marker("invalid_startup_file=symlink").replace("lock=absent", "lock=held");
        assert!(matches!(parse_install(bad_startup), Ok(SetupOutcome::InvalidStartupFile)));
        let missing_preseed = add_marker("preseed_missing=1").replace("lock=absent", "lock=held");
        assert!(matches!(parse_install(missing_preseed), Ok(SetupOutcome::PreseedMissing)));
    }

    #[test]
    fn every_preinstaller_failure_requires_stage_reason_and_digest_agreement() {
        for (stage, reason, hash) in [
            ("admission", "launch_failed", "none"),
            ("download", "download_failed", "none"),
            ("download", "preseed_missing", "none"),
            ("verify", "digest_mismatch", "none"),
            ("verify", "sidecar_mismatch", DIGEST),
            ("extract", "extract_failed", DIGEST),
        ] {
            let wire = reply(&[
                ("o_stage", stage),
                ("o_reason", reason),
                ("o_archive_sha256", hash),
                ("o_transaction", "not_completed"),
                ("o_install_exit", "none"),
                ("o_report", "not_reached"),
                ("o_mutation", "none"),
                ("o_capture", "not_reached"),
                ("o_verified", "not_reached"),
                ("o_services", "not_reached"),
                ("o_health", "not_reached"),
                ("o_disposition", "failed_no_changes"),
                ("attempt_state", "failed_no_changes"),
            ], |key| key.starts_with("r_"));
            assert_eq!(attempt(&wire).state, "failed_no_changes");
            let wrong_hash = if hash == DIGEST { "none" } else { DIGEST };
            let wire = wire.replace(&format!("o_archive_sha256={hash}"), &format!("o_archive_sha256={wrong_hash}"));
            assert_eq!(parse_install(wire).unwrap_err(), Invalid);
        }
    }

    #[test]
    fn failed_install_needs_durable_report_evidence_to_allow_retry() {
        let failure = |exit, reason, report, mutation, rollback, state| reply(&[
            ("o_stage", "install"),
            ("o_transaction", "not_completed"),
            ("o_reason", reason),
            ("o_install_exit", exit),
            ("o_report", report),
            ("o_mutation", mutation),
            ("o_rollback", rollback),
            ("o_capture", if report == "ok" { "not_reached" } else { "unknown" }),
            ("o_verified", "not_reached"),
            ("o_services", "not_reached"),
            ("o_health", "not_reached"),
            ("o_disposition", state),
            ("r_version", if mutation == "none" { "unknown" } else { VERSION }),
            ("r_transaction", "not_completed"),
            ("r_exit", exit),
            ("r_mutation", mutation),
            ("r_rollback", rollback),
            ("r_startup", if mutation == "none" { "unchanged" } else { "restored" }),
            ("r_hook", if mutation == "none" { "not_reached" } else { "inserted" }),
            ("r_services", "not_reached"),
            ("r_relay_health", "not_reached"),
            ("r_linger", "not_reached"),
            ("attempt_state", state),
            ("verdict", if state == "unresolved" { "needs_recovery" } else { "existing_installation" }),
        ], |key| report != "ok" && key.starts_with("r_"));
        for (exit, reason) in [
            ("1", "installer_refused"),
            ("3", "installer_refused"),
            ("75", "installer_busy"),
            ("76", "installer_refused"),
        ] {
            let wire = failure(exit, reason, "ok", "none", "not_needed", "failed_no_changes");
            assert_eq!(attempt(&wire).state, "failed_no_changes");
        }
        for (rollback, state) in [
            ("complete", "failed_rolled_back"),
            ("incomplete", "unresolved"),
            ("services_unconfirmed", "unresolved"),
        ] {
            let wire = failure("1", "installer_failed", "ok", "started", rollback, state);
            assert_eq!(attempt(&wire).state, state);
            let unknown_version = wire.replace("r_version=1.2.3", "r_version=unknown");
            assert_eq!(parse_install(unknown_version).unwrap_err(), Invalid);
        }
        for (exit, reason, quality) in [
            ("124", "installer_timeout", "invalid"),
            ("137", "installer_timeout", "missing"),
            ("126", "installer_failed", "invalid"),
            ("none", "installer_failed", "missing"),
        ] {
            let wire = failure(exit, reason, quality, "unknown", "unknown", "unresolved");
            assert_eq!(attempt(&wire).state, "unresolved");
        }
    }

    #[test]
    fn completion_does_not_depend_on_report_capture_or_operational_state() {
        let exit_four = reply(&[("o_install_exit", "4")], |_| false);
        assert_eq!(attempt(&exit_four).hook, "inserted");
        let no_report = reply(&[
            ("o_install_exit", "4"),
            ("o_report", "missing"),
            ("o_capture", "unknown"),
            ("o_services", "inactive"),
            ("o_health", "failed"),
            ("health", "failed"),
        ], |key| key.starts_with("r_"));
        let summary = attempt(&no_report);
        assert_eq!(summary.state, "installed");
        assert_eq!(summary.hook, "unknown");
        assert!(summary.verified);
        assert!(!summary.services_active && !summary.health_confirmed);
        let invalid_report = no_report
            .replace("o_install_exit=4", "o_install_exit=0")
            .replace("o_report=missing", "o_report=invalid");
        assert_eq!(attempt(&invalid_report).hook, "unknown");

        let unverified = reply(&[
            ("o_stage", "post_verify"),
            ("o_reason", "post_verify_failed"),
            ("o_verified", "no"),
            ("o_disposition", "installed_unverified"),
            ("attempt_state", "installed_unverified"),
            ("verdict", "needs_recovery"),
            ("o_capture", "review_required"),
            ("r_hook", "existing"),
            ("r_hook_multiple", "1"),
            ("r_startup", "unchanged"),
        ], |_| false);
        let summary = attempt(&unverified);
        assert!(summary.installed && !summary.verified);
        assert_eq!(summary.hook, "review_required");
        let no_recovery = unverified.replace("verdict=needs_recovery", "verdict=existing_installation");
        assert_eq!(parse_install(no_recovery).unwrap_err(), Invalid);

        let unpublished = reply(
            &[("attempt_state", "unresolved"), ("verdict", "needs_recovery")],
            |key| key.starts_with("o_") || key.starts_with("r_"),
        );
        let summary = attempt(&unpublished);
        assert_eq!(summary.state, "unresolved");
        assert!(!summary.installed && !summary.verified);
        let no_outcome_but_installed = unpublished.replace("attempt_state=unresolved", "attempt_state=installed");
        assert_eq!(parse_install(no_outcome_but_installed).unwrap_err(), Invalid);
    }
}
