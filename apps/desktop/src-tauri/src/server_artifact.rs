#[derive(Clone, Copy)]
pub(crate) struct ServerBinding {
    pub(crate) version: &'static str,
    pub(crate) sha256: &'static str,
    pub(crate) source: &'static str,
    pub(crate) required_kb: u64,
}

pub(crate) fn binding() -> Option<ServerBinding> {
    #[cfg(imp_server_binding)]
    {
        let archive = env!("IMP_SERVER_ARCHIVE_BYTES").parse::<u64>().unwrap();
        let extracted = env!("IMP_SERVER_EXTRACTED_BYTES").parse::<u64>().unwrap();
        let bytes = u128::from(archive) + 2 * u128::from(extracted);
        Some(ServerBinding {
            version: env!("IMP_SERVER_VERSION"),
            sha256: env!("IMP_SERVER_ARCHIVE_SHA256"),
            source: env!("IMP_SERVER_SOURCE"),
            required_kb: bytes.div_ceil(1024) as u64 + 16384,
        })
    }
    #[cfg(not(imp_server_binding))]
    {
        None
    }
}

#[cfg(imp_server_binding)]
#[used]
static BINDING_MARKER: &str = concat!(
    "IMP-SERVER-BINDING/1 version=",
    env!("IMP_SERVER_VERSION"),
    " archive=",
    env!("IMP_SERVER_ARCHIVE"),
    " sha256=",
    env!("IMP_SERVER_ARCHIVE_SHA256"),
    " bytes=",
    env!("IMP_SERVER_ARCHIVE_BYTES"),
    " extracted=",
    env!("IMP_SERVER_EXTRACTED_BYTES"),
    " source=",
    env!("IMP_SERVER_SOURCE"),
    " end",
);

#[cfg(imp_server_binding)]
#[allow(dead_code)] // Not used by the runtime acceptance binary.
pub(super) fn retain_marker() {
    // #[used] retains the static in the object; a reachable read retains it through LTO and linking.
    std::hint::black_box(BINDING_MARKER);
}
