const BINDING_KEYS: [&str; 6] = [
    "IMP_SERVER_VERSION",
    "IMP_SERVER_ARCHIVE",
    "IMP_SERVER_ARCHIVE_SHA256",
    "IMP_SERVER_ARCHIVE_BYTES",
    "IMP_SERVER_EXTRACTED_BYTES",
    "IMP_SERVER_SOURCE",
];

#[cfg(not(test))]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(imp_server_binding)");
    let values = BINDING_KEYS.map(|key| {
        println!("cargo:rerun-if-env-changed={key}");
        match std::env::var(key) {
            Ok(value) => Some(value),
            Err(std::env::VarError::NotPresent) => None,
            Err(std::env::VarError::NotUnicode(_)) => panic!("{key} must be UTF-8"),
        }
    });
    if let Some(binding) = binding_values(values.each_ref().map(Option::as_deref), env!("CARGO_PKG_VERSION")) {
        println!("cargo:rustc-cfg=imp_server_binding");
        for (key, value) in BINDING_KEYS.into_iter().zip(binding) {
            println!("cargo:rustc-env={key}={value}");
        }
    }

    tauri_build::build()
}

fn binding_values<'a>(
    values: [Option<&'a str>; BINDING_KEYS.len()],
    package_version: &str,
) -> Option<[&'a str; BINDING_KEYS.len()]> {
    if values.iter().all(Option::is_none) {
        return None;
    }
    let binding = values.map(|value| value.expect("server binding requires all IMP_SERVER_* fields"));
    let [version, archive, digest, bytes, extracted, source] = binding;
    assert!(
        version == package_version
            && version.split('.').count() == 3
            && version.split('.').all(canonical_decimal),
        "IMP_SERVER_VERSION must be a canonical X.Y.Z matching CARGO_PKG_VERSION"
    );
    assert!(
        archive
            .strip_prefix("imp-server-")
            .and_then(|name| name.strip_suffix("-linux-x86_64.tar.gz"))
            == Some(version),
        "IMP_SERVER_ARCHIVE must match the server release filename"
    );
    assert!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
        "IMP_SERVER_ARCHIVE_SHA256 must be 64 lowercase hex characters"
    );
    for (key, value) in BINDING_KEYS[3..5].iter().zip([bytes, extracted]) {
        assert!(
            canonical_decimal(value) && value != "0" && value.parse::<u64>().is_ok(),
            "{key} must be a positive canonical u64"
        );
    }
    assert!(
        matches!(source, "release" | "preseeded"),
        "IMP_SERVER_SOURCE must be release or preseeded"
    );
    Some(binding)
}

fn canonical_decimal(value: &str) -> bool {
    !value.is_empty()
        && (value == "0" || !value.starts_with('0'))
        && value.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
#[path = "tests/support/server_binding.rs"]
mod tests;
