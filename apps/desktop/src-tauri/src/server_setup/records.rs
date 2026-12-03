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
    Failed {
        reason: CheckResult,
    },
    CommandUnavailable,
    InvalidResponse,
    Server {
        report: ServerReport,
    },
    Refused {
        report: ServerReport,
    },
    InvalidStartupFile {
        reason: StartupRefusal,
    },
    PreseedMissing,
    Attempt {
        report: ServerReport,
        attempt: AttemptSummary,
    },
    Stopped,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartupRefusal {
    Symlink,
    Missing,
    NotRegular,
    NotOwned,
    NotWritable,
    InvalidPath,
}

impl StartupRefusal {
    fn from_wire(reason: &str) -> Option<Self> {
        Some(match reason {
            "symlink" => Self::Symlink,
            "missing" => Self::Missing,
            "not_regular" => Self::NotRegular,
            "not_owned" => Self::NotOwned,
            "not_writable" => Self::NotWritable,
            "invalid_path" => Self::InvalidPath,
            _ => return None,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerReport {
    verdict: String,
    expected_version: String,
    tfrc: String,
    lock: String,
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
    report_quality: String,
    transaction: String,
    mutation: String,
    rollback: String,
    capture: String,
    historical_verification: String,
    services: String,
    health: String,
    manually_resolved: Option<bool>,
    history_binding: HistoryBinding,
    current_verification: CurrentVerification,
    discrepancy: Discrepancy,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum HistoryBinding {
    MatchesCandidate,
    DifferentVersion,
    DifferentDigest,
    Unknown,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum CurrentVerification {
    Verified,
    NotVerified,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Discrepancy {
    None,
    InstallationAbsent,
    InstallationUnknown,
    VersionMismatch,
    Unknown,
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
    history: Grammar,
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
        && value
            .iter()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

fn matches_pattern(value: &str, pattern: &str) -> bool {
    pattern.split('|').any(|part| {
        let bytes = value.as_bytes();
        match part {
            "[a-z0-9._-]{1,32}" => {
                (1..=32).contains(&bytes.len())
                    && bytes
                        .iter()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(c))
            }
            r"[0-9]+\.[0-9]+" => value.split_once('.').is_some_and(|(first, second)| {
                digits(first.as_bytes()) && digits(second.as_bytes())
            }),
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
                literal
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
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

fn supported_platform(facts: &Words<'_>) -> bool {
    if facts["kernel"] != "linux" || facts["arch"] != "x86_64" {
        return false;
    }
    let Some((major, minor)) = facts["glibc"].split_once('.') else {
        return false;
    };
    if !major
        .parse::<i64>()
        .is_ok_and(|n| n > 2 || (n == 2 && minor.parse::<i64>().is_ok_and(|m| m >= 36)))
    {
        return false;
    }
    let version = facts["os_version"];
    let (major, minor) = version.split_once('.').unwrap_or((version, ""));
    if !digits(major.as_bytes()) || !minor.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    major.parse::<i64>().is_ok_and(|n| match facts["os_id"] {
        "debian" => n >= 12,
        "ubuntu" => n > 24 || (n == 24 && minor.parse::<i64>().is_ok_and(|m| m >= 4)),
        _ => false,
    })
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
        || (lock == "unsafe" && !matches!(verdict, "unsafe_paths" | "missing_prerequisites"))
        || ((imp == "present") == (facts["imp_version"] == "none"))
        || (facts["relay"] != "active" && facts["health"] != "unchecked")
        || (missing.contains(&"user_manager") != (facts["user_manager"] == "unavailable"))
    {
        return false;
    }
    let verdict_coherent = match verdict {
        "eligible" => {
            (lock != "held" || owns_lock) && missing.is_empty() && supported_platform(facts)
        }
        "unsupported_platform" => !supported_platform(facts),
        _ => true,
    };
    verdict_coherent
        && CONTRACT
            .fact_verdicts
            .get(verdict)
            .is_none_or(|row| matches_row(facts, row))
}

fn valid_report(o: &Words<'_>, r: &Words<'_>, version: Option<&str>) -> bool {
    if r["mode"] != "fresh_only"
        || r["transaction"] != o["transaction"]
        || r["mutation"] != o["mutation"]
        || r["rollback"] != o["rollback"]
    {
        return false;
    }
    if r["version"] == "unknown" {
        if (r["transaction"], r["mutation"], r["rollback"])
            != ("not_completed", "none", "not_needed")
        {
            return false;
        }
    } else if version.is_some_and(|version| r["version"] != version) {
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
        return r["exit"] == "0"
            && r["mutation"] == "started"
            && r["rollback"] == "not_needed"
            && r["services"] == "active"
            && r["relay_health"] != "not_reached"
            && r["linger"] != "not_reached"
            && r["hook"] != "not_reached"
            && r["startup"] == startup
            && o["capture"] == capture;
    }
    !matches!(r["exit"], "0" | "4")
        && r["exit"] == o["install_exit"]
        && r["services"] == "not_reached"
        && r["relay_health"] == "not_reached"
        && r["linger"] == "not_reached"
        && match (r["mutation"], r["rollback"], r["startup"]) {
            ("none", "not_needed", "unchanged") => r["hook"] == "not_reached",
            ("started", "complete", "unchanged" | "restored")
            | (
                "started",
                "incomplete" | "services_unconfirmed",
                "unchanged" | "restored" | "unknown",
            ) => true,
            _ => false,
        }
}

fn valid_outcome(
    o: &Words<'_>,
    r: &Words<'_>,
    facts: &Words<'_>,
    version: Option<&str>,
    digest: Option<&str>,
) -> bool {
    let archive = o["archive_sha256"];
    if o["attempt"] != facts["attempt_id"]
        || o["disposition"] != facts["attempt_state"]
        || (archive != "none" && digest.is_some_and(|digest| archive != digest))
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
            (o["report"] == "ok" || o["capture"] == "unknown")
                && matches!(
                    (o["stage"], o["reason"], o["verified"], o["disposition"]),
                    ("done", "none", "yes", "installed")
                        | (
                            "post_verify",
                            "post_verify_failed",
                            "no",
                            "installed_unverified"
                        )
                )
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
    let mut resolved = None;
    let mut facts = Words::new();
    let mut outcome = Words::new();
    let mut report = Words::new();
    let mut missing = Vec::new();
    for line in stdout.split_inclusive(|&byte| byte == b'\n') {
        let Some(rest) = line.strip_prefix(b"IMP1") else {
            continue;
        };
        if rest
            .first()
            .is_some_and(|&byte| !byte.is_ascii_whitespace())
        {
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
            if (op == Operation::Install && !matches!(admission, Some(("admitted", _))))
                || resolved.is_some()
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
                || resolved.is_some()
                || !facts.is_empty()
                || !missing.is_empty()
                || !valid_word(&grammar.report, key, value)
                || report.insert(key, value).is_some()
            {
                return Err(Invalid);
            }
        } else if key == "attempt_resolved" {
            if op != Operation::Probe
                || resolved.replace(value).is_some()
                || !valid_word(&grammar.history, key, value)
            {
                return Err(Invalid);
            }
        } else if !valid_word(&grammar.facts, key, value) {
            return Err(Invalid);
        } else if grammar
            .repeatable
            .iter()
            .any(|repeatable| repeatable == key)
        {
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
            || (matches!(
                facts["attempt_state"],
                "unresolved" | "installed_unverified"
            ) && facts["verdict"] != "needs_recovery")
            || (outcome.is_empty() && facts["attempt_state"] != "unresolved")
            || (!outcome.is_empty()
                && !valid_outcome(&outcome, &report, &facts, Some(version), Some(digest)))
        {
            return Err(Invalid);
        }
    }
    if op == Operation::Probe {
        let state = facts["attempt_state"];
        if resolved.is_none()
            || (resolved == Some("none")) != (state == "none")
            || (resolved == Some("yes") && !matches!(state, "unresolved" | "installed_unverified"))
            || (resolved != Some("yes")
                && matches!(state, "unresolved" | "installed_unverified")
                && facts["verdict"] == "eligible")
            || (outcome.is_empty() && !matches!(state, "none" | "unresolved"))
            || (!outcome.is_empty() && !valid_outcome(&outcome, &report, &facts, None, None))
        {
            return Err(Invalid);
        }
    }

    let mut warnings = Vec::new();
    if facts["disk_kb"]
        .parse::<u64>()
        .is_ok_and(|kb| kb < required_kb)
    {
        warnings.push("low_disk");
    }
    match facts["linger"] {
        "no" => warnings.push("linger_off"),
        "unknown" => warnings.push("linger_unknown"),
        _ => {}
    }
    let state = facts["attempt_state"];
    let evidence = |key| outcome.get(key).copied().unwrap_or("unknown");
    let recorded_version = report
        .get("version")
        .copied()
        .filter(|&value| value != "unknown");
    let history_binding = match (recorded_version, evidence("archive_sha256")) {
        (Some(recorded), _) if recorded != version => HistoryBinding::DifferentVersion,
        (Some(_), archive) if archive == digest => HistoryBinding::MatchesCandidate,
        (_, archive) if !matches!(archive, "none" | "unknown") && archive != digest => {
            HistoryBinding::DifferentDigest
        }
        _ => HistoryBinding::Unknown,
    };
    let discrepancy = if evidence("transaction") == "completed" {
        match (facts["imp"], facts["imp_version"], recorded_version) {
            ("absent", _, _) => Discrepancy::InstallationAbsent,
            ("unknown", _, _) | ("present", "invalid", _) => Discrepancy::InstallationUnknown,
            ("present", current, Some(recorded)) if current != recorded => {
                Discrepancy::VersionMismatch
            }
            ("present", _, Some(_)) => Discrepancy::None,
            _ => Discrepancy::Unknown,
        }
    } else {
        Discrepancy::None
    };
    // A later probe can compare versions and history, but cannot identify the current bytes.
    let current_verification = if op == Operation::Install
        && evidence("verified") == "yes"
        && facts["imp"] == "present"
        && facts["imp_version"] == version
        && facts["direct"] == "no"
    {
        CurrentVerification::Verified
    } else {
        CurrentVerification::NotVerified
    };
    let last_attempt = (state != "none").then(|| AttemptSummary {
        id: facts["attempt_id"].to_owned(),
        state: state.to_owned(),
        phase: Some(facts["attempt_phase"])
            .filter(|&phase| phase != "none")
            .map(str::to_owned),
        reason: evidence("reason").to_owned(),
        report_quality: evidence("report").to_owned(),
        transaction: evidence("transaction").to_owned(),
        mutation: evidence("mutation").to_owned(),
        rollback: evidence("rollback").to_owned(),
        capture: evidence("capture").to_owned(),
        historical_verification: evidence("verified").to_owned(),
        services: evidence("services").to_owned(),
        health: evidence("health").to_owned(),
        manually_resolved: resolved.map(|value| value == "yes").or(matches!(
            admission,
            Some(("admitted", _))
        )
        .then_some(false)),
        history_binding,
        current_verification,
        discrepancy,
    });
    let report = ServerReport {
        verdict: facts["verdict"].to_owned(),
        expected_version: version.to_owned(),
        tfrc: facts["tfrc"].to_owned(),
        lock: facts["lock"].to_owned(),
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
        Some(("refused", reason)) if reason == report.verdict => {
            Ok(SetupOutcome::Refused { report })
        }
        Some(("invalid_startup_file", reason)) if report.verdict == "eligible" => {
            Ok(SetupOutcome::InvalidStartupFile {
                reason: StartupRefusal::from_wire(reason).ok_or(Invalid)?,
            })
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
    const HISTORY: &str =
        include_str!("../../../../../tests/fixtures/provision-records/valid-history.txt");
    const INVALID_HISTORY: &str =
        include_str!("../../../../../tests/fixtures/provision-records/invalid-history.json");
    const ELIGIBLE: &str =
        include_str!("../../../../../tests/fixtures/provision-records/valid-probe.txt");
    const ROLLBACK: &str = include_str!(
        "../../../../../tests/fixtures/provision-records/valid-incomplete-rollback.txt"
    );
    const VERSION: &str = "1.2.3";
    const DIGEST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn parse_install(wire: impl AsRef<[u8]>) -> Result<SetupOutcome, ParseError> {
        parse(Operation::Install, wire.as_ref(), VERSION, DIGEST, 101)
    }

    fn parse_probe(wire: &str) -> Result<SetupOutcome, ParseError> {
        parse(Operation::Probe, wire.as_bytes(), VERSION, DIGEST, 101)
    }

    fn as_probe(wire: &str, resolved: &str) -> String {
        let mut probe = String::new();
        for line in wire.lines() {
            if line.starts_with("IMP1 admitted=") {
                continue;
            }
            match line {
                "IMP1 begin=install" => probe.push_str("IMP1 begin=probe"),
                "IMP1 end=install" => {
                    probe.push_str("IMP1 attempt_resolved=");
                    probe.push_str(resolved);
                    probe.push_str("\nIMP1 end=probe");
                }
                _ => probe.push_str(line),
            }
            probe.push('\n');
        }
        probe
    }

    fn probe_report(wire: &str) -> Value {
        serde_json::to_value(parse_probe(wire).unwrap()).unwrap()["report"].clone()
    }

    fn attempt(wire: &str) -> AttemptSummary {
        match parse_install(wire).unwrap() {
            SetupOutcome::Attempt { attempt, .. } => attempt,
            other => panic!("expected an attempt, got {other:?}"),
        }
    }

    fn reply(overrides: &[(&str, &str)], skip: impl Fn(&str) -> bool) -> String {
        VALID
            .lines()
            .filter_map(|line| {
                let Some((key, _)) = line
                    .strip_prefix("IMP1 ")
                    .and_then(|line| line.split_once('='))
                else {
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
        for (op, valid, invalid) in [
            (Operation::Install, VALID, INVALID),
            (Operation::Probe, HISTORY, INVALID_HISTORY),
            (
                Operation::Probe,
                ELIGIBLE,
                include_str!("../../../../../tests/fixtures/provision-records/invalid-probe.json"),
            ),
            (
                Operation::Install,
                ROLLBACK,
                include_str!("../../../../../tests/fixtures/provision-records/invalid-incomplete-rollback.json"),
            ),
        ] {
            let parse = |wire: &str| super::parse(op, wire.as_bytes(), VERSION, DIGEST, 101);
            assert!(parse(valid).is_ok());
            for case in serde_json::from_str::<Vec<Case<'_>>>(invalid).unwrap() {
                assert_eq!(valid.matches(&case.from).count(), 1, "{}", case.name);
                let wire = valid.replacen(&case.from, &case.to, 1);
                assert_eq!(parse(&wire).unwrap_err(), Invalid, "{}", case.name);
            }
        }
    }

    #[test]
    fn eligible_probe_accepts_supported_ubuntu_and_newer_debian() {
        let ubuntu = ELIGIBLE
            .replace("os_id=debian", "os_id=ubuntu")
            .replace("os_version=12", "os_version=24.04");
        assert!(parse_probe(&ubuntu).is_ok());
        let debian = ELIGIBLE.replace("os_version=12", "os_version=13.1");
        assert!(parse_probe(&debian).is_ok());
    }

    #[test]
    fn indeterminate_probe_preserves_independent_observations() {
        let probe = ELIGIBLE
            .replace("verdict=eligible", "verdict=indeterminate")
            .replace("direct=no", "direct=yes");
        let report = probe_report(&probe);
        assert_eq!(report["installation"]["state"], "absent");
        assert_eq!(report["installation"]["direct"], "yes");
        let probe = probe
            .replace("imp=absent", "imp=present")
            .replace("imp_version=none", "imp_version=invalid");
        assert_eq!(probe_report(&probe)["installation"]["state"], "present");
    }

    #[test]
    fn stdout_and_line_limits_include_noise_and_newline() {
        let caps: Value = serde_json::from_str(CONTRACT_JSON).unwrap();
        assert_eq!(caps["format"], 1);
        assert_eq!(caps["limits"]["stdout_bytes"], MAX_STDOUT_BYTES);
        assert_eq!(caps["limits"]["record_bytes"], MAX_RECORD_BYTES);

        assert_eq!(
            parse_install(b"\xffbanner\n").unwrap_err(),
            ParseError::NoBegin
        );
        assert_eq!(
            parse_install(b"IMP1\tbegin=install\n").unwrap_err(),
            Invalid
        );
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
        assert_eq!(
            result["report"]["warnings"],
            serde_json::json!(["low_disk", "linger_off"])
        );
        assert_eq!(result["report"]["expectedVersion"], VERSION);
        assert_eq!(result["attempt"], result["report"]["lastAttempt"]);
        assert_eq!(result["attempt"]["phase"], "post_verify");
        assert_eq!(result["attempt"]["health"], "ok");
        assert_eq!(result["attempt"]["services"], "active");
        assert_eq!(result["attempt"]["capture"], "inserted");
        assert_eq!(result["attempt"]["reportQuality"], "ok");
        assert_eq!(result["attempt"]["transaction"], "completed");
        assert_eq!(result["attempt"]["mutation"], "started");
        assert_eq!(result["attempt"]["rollback"], "not_needed");
        assert_eq!(result["attempt"]["historicalVerification"], "yes");
        assert_eq!(result["attempt"]["currentVerification"], "verified");
        assert_eq!(result["attempt"]["manuallyResolved"], false);
        assert_eq!(result["attempt"]["historyBinding"], "matches_candidate");
        assert_eq!(result["report"]["installation"]["state"], "present");
        assert!(!result.to_string().contains("Login banner"));
        assert!(!result.to_string().contains(DIGEST));
    }

    #[test]
    fn probe_and_non_admitted_install_require_matching_facts() {
        let facts = [
            ("imp", "absent"),
            ("imp_version", "none"),
            ("relay", "inactive"),
            ("feed", "inactive"),
            ("health", "unchecked"),
            ("lock", "absent"),
            ("verdict", "eligible"),
            ("attempt_id", "none"),
            ("attempt_state", "none"),
            ("attempt_phase", "none"),
        ];
        let empty_facts = reply(&facts, |key| {
            key.starts_with("o_") || key.starts_with("r_") || key == "admitted"
        });
        let probe = as_probe(&empty_facts, "none");
        assert_eq!(probe_report(&probe)["tfrc"], "present");
        let absent_tfrc = probe.replace("IMP1 tfrc=present", "IMP1 tfrc=absent");
        assert_eq!(probe_report(&absent_tfrc)["tfrc"], "absent");
        let missing = probe.replace(
            "IMP1 verdict=eligible",
            "IMP1 missing=ls\nIMP1 missing=date\nIMP1 verdict=missing_prerequisites",
        );
        let result = serde_json::to_value(parse_probe(&missing).unwrap()).unwrap();
        assert_eq!(
            result["report"]["missing"],
            serde_json::json!(["ls", "date"])
        );
        let duplicate = missing.replace("IMP1 missing=date", "IMP1 missing=ls");
        assert_eq!(parse_probe(&duplicate).unwrap_err(), Invalid);
        assert_eq!(parse_install(&empty_facts).unwrap_err(), Invalid);

        let add_marker = |record: &str| {
            empty_facts.replace(
                "IMP1 begin=install\n",
                &format!("IMP1 begin=install\nIMP1 {record}\n"),
            )
        };
        let unsafe_path =
            add_marker("refused=unsafe_paths").replace("verdict=eligible", "verdict=unsafe_paths");
        assert!(matches!(
            parse_install(&unsafe_path),
            Ok(SetupOutcome::Refused { .. })
        ));
        let refused_with_wrong_verdict =
            unsafe_path.replace("verdict=unsafe_paths", "verdict=eligible");
        assert_eq!(
            parse_install(refused_with_wrong_verdict).unwrap_err(),
            Invalid
        );
        for reason in [
            "symlink",
            "missing",
            "not_regular",
            "not_owned",
            "not_writable",
            "invalid_path",
        ] {
            let wire = add_marker(&format!("invalid_startup_file={reason}"))
                .replace("lock=absent", "lock=held");
            let response = serde_json::to_value(parse_install(&wire).unwrap()).unwrap();
            assert_eq!(
                response,
                serde_json::json!({ "result": "invalid_startup_file", "reason": reason })
            );
        }
        let arbitrary_reason =
            add_marker("invalid_startup_file=/home/user/.tfrc").replace("lock=absent", "lock=held");
        assert_eq!(parse_install(&arbitrary_reason).unwrap_err(), Invalid);
        let missing_preseed = add_marker("preseed_missing=1").replace("lock=absent", "lock=held");
        assert!(matches!(
            parse_install(missing_preseed),
            Ok(SetupOutcome::PreseedMissing)
        ));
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
            let wire = reply(
                &[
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
                ],
                |key| key.starts_with("r_"),
            );
            assert_eq!(attempt(&wire).state, "failed_no_changes");
            let wrong_hash = if hash == DIGEST { "none" } else { DIGEST };
            let wire = wire.replace(
                &format!("o_archive_sha256={hash}"),
                &format!("o_archive_sha256={wrong_hash}"),
            );
            assert_eq!(parse_install(wire).unwrap_err(), Invalid);
        }
    }

    #[test]
    fn failed_install_needs_durable_report_evidence_to_allow_retry() {
        let failure = |exit, reason, report, mutation, rollback, state| {
            reply(
                &[
                    ("o_stage", "install"),
                    ("o_transaction", "not_completed"),
                    ("o_reason", reason),
                    ("o_install_exit", exit),
                    ("o_report", report),
                    ("o_mutation", mutation),
                    ("o_rollback", rollback),
                    (
                        "o_capture",
                        if report == "ok" {
                            "not_reached"
                        } else {
                            "unknown"
                        },
                    ),
                    ("o_verified", "not_reached"),
                    ("o_services", "not_reached"),
                    ("o_health", "not_reached"),
                    ("o_disposition", state),
                    (
                        "r_version",
                        if mutation == "none" {
                            "unknown"
                        } else {
                            VERSION
                        },
                    ),
                    ("r_transaction", "not_completed"),
                    ("r_exit", exit),
                    ("r_mutation", mutation),
                    ("r_rollback", rollback),
                    (
                        "r_startup",
                        if mutation == "none" {
                            "unchanged"
                        } else {
                            "restored"
                        },
                    ),
                    (
                        "r_hook",
                        if mutation == "none" {
                            "not_reached"
                        } else {
                            "inserted"
                        },
                    ),
                    ("r_services", "not_reached"),
                    ("r_relay_health", "not_reached"),
                    ("r_linger", "not_reached"),
                    ("attempt_state", state),
                    (
                        "verdict",
                        if state == "unresolved" {
                            "needs_recovery"
                        } else {
                            "existing_installation"
                        },
                    ),
                ],
                |key| report != "ok" && key.starts_with("r_"),
            )
        };
        for (exit, reason) in [
            ("1", "installer_refused"),
            ("3", "installer_refused"),
            ("75", "installer_busy"),
            ("76", "installer_refused"),
        ] {
            let wire = failure(
                exit,
                reason,
                "ok",
                "none",
                "not_needed",
                "failed_no_changes",
            );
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
        assert_eq!(attempt(&exit_four).capture, "inserted");
        let no_report = reply(
            &[
                ("o_install_exit", "4"),
                ("o_report", "missing"),
                ("o_capture", "unknown"),
                ("o_services", "inactive"),
                ("o_health", "failed"),
                ("imp_version", "2.3.4"),
            ],
            |key| key.starts_with("r_"),
        );
        let summary = attempt(&no_report);
        assert_eq!(summary.state, "installed");
        assert_eq!(summary.capture, "unknown");
        assert_eq!(summary.report_quality, "missing");
        assert_eq!(summary.historical_verification, "yes");
        assert_eq!(summary.services, "inactive");
        assert_eq!(summary.health, "failed");
        assert!(matches!(
            summary.current_verification,
            CurrentVerification::NotVerified
        ));
        let invalid_report = no_report
            .replace("o_install_exit=4", "o_install_exit=0")
            .replace("o_report=missing", "o_report=invalid");
        assert_eq!(attempt(&invalid_report).capture, "unknown");
        for (wire, quality) in [(&no_report, "missing"), (&invalid_report, "invalid")] {
            let report = probe_report(&as_probe(wire, "no"));
            assert_eq!(report["lastAttempt"]["historicalVerification"], "yes");
            assert_eq!(report["lastAttempt"]["currentVerification"], "not_verified");
            assert_eq!(report["lastAttempt"]["reportQuality"], quality);
            assert_eq!(report["lastAttempt"]["capture"], "unknown");
        }

        let unverified = reply(
            &[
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
            ],
            |_| false,
        );
        let summary = attempt(&unverified);
        assert_eq!(summary.transaction, "completed");
        assert_eq!(summary.historical_verification, "no");
        assert_eq!(summary.capture, "review_required");
        let history = probe_report(&as_probe(&unverified, "yes"));
        assert_eq!(history["lastAttempt"]["capture"], "review_required");
        assert_eq!(history["lastAttempt"]["historicalVerification"], "no");
        assert_eq!(history["lastAttempt"]["manuallyResolved"], true);
        let no_recovery =
            unverified.replace("verdict=needs_recovery", "verdict=existing_installation");
        assert_eq!(parse_install(no_recovery).unwrap_err(), Invalid);

        let unpublished = reply(
            &[
                ("attempt_state", "unresolved"),
                ("verdict", "needs_recovery"),
            ],
            |key| key.starts_with("o_") || key.starts_with("r_"),
        );
        let summary = attempt(&unpublished);
        assert_eq!(summary.state, "unresolved");
        assert_eq!(summary.transaction, "unknown");
        assert_eq!(summary.historical_verification, "unknown");
        let no_outcome_but_installed =
            unpublished.replace("attempt_state=unresolved", "attempt_state=installed");
        assert_eq!(
            parse_install(no_outcome_but_installed).unwrap_err(),
            Invalid
        );
    }

    #[test]
    fn history_compares_candidate_and_footprint_without_claiming_current_binding() {
        let report = probe_report(HISTORY);
        let attempt = &report["lastAttempt"];
        assert_eq!(attempt["historyBinding"], "matches_candidate");
        assert_eq!(attempt["discrepancy"], "none");
        assert_eq!(attempt["historicalVerification"], "yes");
        assert_eq!(attempt["currentVerification"], "not_verified");
        assert_eq!(attempt["health"], "ok");
        assert_eq!(attempt["services"], "active");
        assert_eq!(report["installation"]["health"], "unchecked");
        assert_eq!(report["installation"]["relay"], "inactive");

        let older = HISTORY.replace("r_version=1.2.3", "r_version=1.0.0");
        let report = probe_report(&older);
        assert_eq!(report["lastAttempt"]["historyBinding"], "different_version");
        assert_eq!(report["lastAttempt"]["discrepancy"], "version_mismatch");
        assert_eq!(report["lastAttempt"]["currentVerification"], "not_verified");

        let digest = "b".repeat(64);
        let other_candidate = HISTORY.replace(DIGEST, &digest);
        let report = probe_report(&other_candidate);
        assert_eq!(report["lastAttempt"]["historyBinding"], "different_digest");
        assert_eq!(report["lastAttempt"]["currentVerification"], "not_verified");
        assert!(!report.to_string().contains(digest.as_str()));

        let uninstalled = HISTORY
            .replace("imp=present", "imp=absent")
            .replace("imp_version=1.2.3", "imp_version=none")
            .replace("feed=active", "feed=inactive")
            .replace("verdict=existing_installation", "verdict=eligible");
        let report = probe_report(&uninstalled);
        assert_eq!(report["verdict"], "eligible");
        assert_eq!(report["lastAttempt"]["discrepancy"], "installation_absent");
        assert_eq!(report["lastAttempt"]["historicalVerification"], "yes");
        assert_eq!(report["lastAttempt"]["currentVerification"], "not_verified");
    }

    #[test]
    fn unresolved_attempt_is_not_attributed_to_shared_lock_and_can_be_manually_resolved() {
        let observations = [
            ("imp", "absent"),
            ("imp_version", "none"),
            ("relay", "inactive"),
            ("feed", "inactive"),
            ("health", "unchecked"),
            ("attempt_state", "unresolved"),
            ("verdict", "install_in_progress"),
        ];
        let wire = reply(&observations, |key| {
            key.starts_with("o_") || key.starts_with("r_")
        });
        let probe = as_probe(&wire, "no");
        let report = probe_report(&probe);
        assert_eq!(report["lock"], "held");
        assert_eq!(report["lastAttempt"]["state"], "unresolved");
        assert_eq!(report["lastAttempt"]["manuallyResolved"], false);
        assert_eq!(report["lastAttempt"]["transaction"], "unknown");
        assert_eq!(report["lastAttempt"]["historicalVerification"], "unknown");

        let eligible = probe
            .replace("lock=held", "lock=free")
            .replace("verdict=install_in_progress", "verdict=eligible");
        assert_eq!(parse_probe(&eligible).unwrap_err(), Invalid);
        let resolved = eligible.replace("attempt_resolved=no", "attempt_resolved=yes");
        let report = probe_report(&resolved);
        assert_eq!(report["lastAttempt"]["state"], "unresolved");
        assert_eq!(report["lastAttempt"]["manuallyResolved"], true);
        assert_eq!(report["lastAttempt"]["currentVerification"], "not_verified");
    }
}
