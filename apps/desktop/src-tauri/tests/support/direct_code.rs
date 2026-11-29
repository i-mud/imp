//! Native phases of the authenticated Direct connection-code fixture
//! (`scripts/test-direct-code-e2e.py`): `direct-code PHASE CONFIG ENDPOINT`, CONFIG being the fixture's
//! disposable `tunnel.json`. Secrets arrive on stdin and leave only on stdout; failures print a fixed
//! category, never a value. Refusal cases stay in the `tunnel_config` unit tests.

use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;

use crate::managed_check::ManagedCheck;
use crate::tunnel_config::{
    load, ConnectionConfigStore, ConnectionSettingsUpdate, LoadedConfig, RuntimeConnectionMode,
    SaveOutcome, TunnelMode,
};

fn check(condition: bool, category: &str) {
    if !condition {
        eprintln!("E2E-FAIL {category}");
        std::process::exit(1);
    }
}

fn stdin_lines() -> Vec<String> {
    let mut input = String::new();
    check(std::io::stdin().read_to_string(&mut input).is_ok(), "stdin");
    input.lines().map(str::to_owned).collect()
}

/// One desktop lifetime: boots a page on the saved route, saves and connects the update read from stdin
/// (a code, a URL and token, or `local`), then boots the replacement page. The retired page's replayed
/// request and an equivalent save must not activate anything.
fn switch(path: &Path, endpoint: &str) {
    let lines = stdin_lines();
    let update = match lines.as_slice() {
        [local] if local == "local" => json!({"mode": "local"}),
        [code] => json!({"mode": "direct", "connectionCode": code}),
        [url, token] => json!({"mode": "direct", "remoteUrl": url, "pairingToken": token}),
        _ => return check(false, "stdin shape"),
    };
    let update = serde_json::from_value::<ConnectionSettingsUpdate>(update);
    check(update.is_ok(), "update shape");
    let update = update.unwrap_or_else(|_| unreachable!());

    let running = load(path);
    check(
        matches!(&running, LoadedConfig::Unconfigured)
            || matches!(&running, LoadedConfig::Configured(config) if config.mode == TunnelMode::Direct),
        "unexpected starting route",
    );
    let store = ConnectionConfigStore::new(path.to_path_buf(), running);
    let check_state = Arc::new(ManagedCheck::default());
    let before = store.boot();
    check(before.is_ok(), "first page boot");
    let before = before.unwrap_or_else(|_| unreachable!());

    let outcome = store.apply(
        &check_state,
        before.generation,
        update.clone(),
        true,
        |_| {},
    );
    check(
        matches!(outcome, Ok(SaveOutcome::Activated { .. })),
        "the replacement route was not activated",
    );
    check(
        matches!(
            store.apply(
                &check_state,
                before.generation,
                update.clone(),
                true,
                |_| {}
            ),
            Ok(SaveOutcome::Stale)
        ),
        "the retired page could change settings",
    );
    let after = store.boot();
    check(after.is_ok(), "replacement page boot");
    let after = after.unwrap_or_else(|_| unreachable!());
    check(
        after.generation > before.generation,
        "page generation did not advance",
    );
    let expected = match after.config.mode {
        RuntimeConnectionMode::Direct => after.config.state_url.as_deref() == Some(endpoint),
        RuntimeConnectionMode::Local => {
            after.config.state_url.is_none() && after.config.authentication_token.is_none()
        }
        _ => false,
    };
    check(
        expected,
        "the replacement page does not use the requested route",
    );
    check(
        matches!(
            store.apply(&check_state, after.generation, update, true, |_| {
                panic!("equivalent route activated")
            }),
            Ok(SaveOutcome::Unchanged { .. })
        ),
        "an equivalent save was not unchanged",
    );

    for (label, page) in [("E2E-BEFORE", before), ("E2E-AFTER", after)] {
        println!(
            "{label} {}",
            serde_json::to_string(&page.config).unwrap_or_default()
        );
    }
}

/// A new process stands for the restart: only the saved file decides the runtime transport. The runtime
/// config is released only when it is exactly the endpoint argument and the token expected on stdin.
fn restart(path: &Path, endpoint: &str) {
    let expected = stdin_lines();
    check(expected.len() == 1, "stdin shape");
    let runtime = load(path).runtime_connection_config();
    check(
        matches!(runtime.mode, RuntimeConnectionMode::Direct)
            && runtime.state_url.as_deref() == Some(endpoint)
            && runtime.authentication_token.as_deref() == Some(expected[0].as_str()),
        "restarted runtime differs from the expected endpoint and token",
    );
    println!(
        "E2E-RUNTIME {}",
        serde_json::to_string(&runtime).unwrap_or_default()
    );
}

pub fn run(args: &[OsString]) {
    check(args.len() == 3, "arguments");
    let (path, endpoint) = (Path::new(&args[1]), args[2].to_str().unwrap_or_default());
    match args[0].to_str().unwrap_or_default() {
        "switch" => switch(path, endpoint),
        "restart" => restart(path, endpoint),
        _ => check(false, "unknown phase"),
    }
}
