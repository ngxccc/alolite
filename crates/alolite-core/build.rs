#![allow(
    clippy::print_stdout,
    reason = "Cargo build script directives must be printed to stdout"
)]
#![allow(
    clippy::expect_used,
    reason = "Build script must fail fast when required native dependencies are missing"
)]

fn main() {
    println!("cargo:rustc-check-cfg=cfg(alolite_call_native)");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_CALL");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let is_supported_os = matches!(target_os.as_str(), "linux" | "windows");
    if std::env::var_os("CARGO_FEATURE_CALL").is_some() && is_supported_os {
        println!("cargo:rustc-cfg=alolite_call_native");
        #[cfg(feature = "call")]
        link_call_media_libs(&target_os);
    }
}

#[cfg(feature = "call")]
fn link_call_media_libs(target_os: &str) {
    if target_os == "linux" {
        pkg_config::Config::new().probe("opus").expect(
            "system library `opus` (libopus-dev) is required when feature `call` is enabled",
        );

        pkg_config::Config::new()
            .probe("libpulse-simple")
            .expect(
                "system library `libpulse-simple` (libpulse-dev) is required on Linux when feature `call` is enabled",
            );
    }

    compile_openh264(target_os);
}

#[cfg(feature = "call")]
fn compile_openh264(target_os: &str) {
    println!("cargo:rerun-if-changed=src/services/call_media/c_openh264.cpp");
    println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .file("src/services/call_media/c_openh264.cpp");

    if let Ok(lib) = pkg_config::Config::new()
        .cargo_metadata(false)
        .probe("openh264")
    {
        for inc in &lib.include_paths {
            build.include(inc);
        }
        build.define("HAS_OPENH264", None);
        build.compile("alolite_openh264");
        if let Err(err) = pkg_config::Config::new().probe("openh264") {
            println!("cargo:warning=failed to emit openh264 link metadata: {err}");
        }
    } else {
        // Windows uses native Media Foundation (`MfH264Encoder`/`MfH264Decoder`) by default,
        // so compiling OpenH264 stubs when pkg-config has no `openh264` is expected there.
        if target_os != "windows" {
            println!("cargo:warning=openh264 not found via pkg-config; compiling OpenH264 stubs");
        }
        build.compile("alolite_openh264");
    }
}
