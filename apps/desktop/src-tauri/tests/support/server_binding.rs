use std::{fs, path::Path, process::Command};

use super::{BINDING_KEYS, binding_values};

const VERSION: &str = "1.2.3";
const BINDING: [&str; 6] = [
    VERSION,
    "imp-server-1.2.3-linux-x86_64.tar.gz",
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "123",
    "456",
    "release",
];

#[test]
fn validates_binding() {
    assert_eq!(binding_values([None; 6], VERSION), None);
    assert_eq!(binding_values(BINDING.map(Some), VERSION), Some(BINDING));
    for i in 0..BINDING.len() {
        let mut partial = BINDING.map(Some);
        partial[i] = None;
        assert!(std::panic::catch_unwind(|| binding_values(partial, VERSION)).is_err());
    }
    for (i, value) in [
        (0, "1.2.4"),
        (1, "../imp-server-1.2.3-linux-x86_64.tar.gz"),
        (2, "0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF"),
        (2, "0123456789abcdef"),
        (3, "0"),
        (3, "+1"),
        (3, "18446744073709551616"),
        (4, "0456"),
        (4, ""),
        (5, "other"),
    ] {
        let mut invalid = BINDING.map(Some);
        invalid[i] = Some(value);
        assert!(std::panic::catch_unwind(|| binding_values(invalid, VERSION)).is_err());
    }
    for version in ["1.02.3", "1.2", "1.2.3-rc.1", "1.2.٣"] {
        let archive = format!("imp-server-{version}-linux-x86_64.tar.gz");
        let mut invalid = BINDING.map(Some);
        invalid[0] = Some(version);
        invalid[1] = Some(&archive);
        assert!(std::panic::catch_unwind(|| binding_values(invalid, version)).is_err());
    }

    let mut candidate = BINDING;
    candidate[3] = "18446744073709551615";
    candidate[5] = "preseeded";
    assert_eq!(binding_values(candidate.map(Some), VERSION), Some(candidate));
}

#[test]
fn optimized_executable_contains_one_complete_binding_marker() {
    let module = Path::new(file!())
        .parent()
        .unwrap()
        .join("../../src/server_artifact.rs")
        .canonicalize()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("imp-server-binding-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let fixture = dir.join("fixture.rs");
    let exe = dir.join("fixture.exe");
    fs::write(
        &fixture,
        format!(
            "#[cfg(imp_server_binding)] #[path = {module:?}] mod server_artifact;\n\
             fn main() {{ #[cfg(imp_server_binding)] server_artifact::retain_marker(); }}\n"
        ),
    )
    .unwrap();

    for binding in [None, Some(BINDING)] {
        let mut rustc = Command::new("rustc");
        rustc.args(["--edition=2021", "-O", "-C", "lto=fat", "-C", "strip=symbols"]);
        if let Some(binding) = binding {
            rustc.args(["--cfg", "imp_server_binding"]);
            rustc.envs(BINDING_KEYS.into_iter().zip(binding));
        } else {
            for key in BINDING_KEYS {
                rustc.env_remove(key);
            }
        }
        assert!(rustc.arg(&fixture).arg("-o").arg(&exe).status().unwrap().success());
        let bytes = fs::read(&exe).unwrap();
        let prefix = b"IMP-SERVER-BINDING/1";
        let marker = b"IMP-SERVER-BINDING/1 version=1.2.3 archive=imp-server-1.2.3-linux-x86_64.tar.gz sha256=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef bytes=123 extracted=456 source=release end";
        assert_eq!(bytes.windows(prefix.len()).filter(|w| *w == prefix).count(), usize::from(binding.is_some()));
        assert_eq!(bytes.windows(marker.len()).any(|w| w == marker), binding.is_some());
    }
    fs::remove_dir_all(dir).unwrap();
}
