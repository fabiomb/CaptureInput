#[test]
fn video_wgsl_parses_and_validates_with_naga() {
    let wgsl = include_str!("../src/render/video.wgsl");
    let module = naga::front::wgsl::parse_str(wgsl).unwrap_or_else(|err| {
        panic!("WGSL parse failed:\n{}", err.emit_to_string(wgsl));
    });

    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    );
    validator.validate(&module).unwrap_or_else(|err| {
        panic!("WGSL validation failed: {err:?}");
    });
}
