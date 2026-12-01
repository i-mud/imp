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

pub(super) fn retain_marker() {
    // #[used] retains the static in the object; a reachable read retains it through LTO and linking.
    std::hint::black_box(BINDING_MARKER);
}
