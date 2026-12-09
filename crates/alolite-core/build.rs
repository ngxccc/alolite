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

    let is_linux = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux");
    if std::env::var_os("CARGO_FEATURE_CALL").is_some() && is_linux {
        println!("cargo:rustc-cfg=alolite_call_native");
        #[cfg(feature = "call")]
        link_call_media_libs();
    }
}

#[cfg(feature = "call")]
fn link_call_media_libs() {
    pkg_config::Config::new()
        .probe("opus")
        .expect("system library `opus` (libopus-dev) is required when feature `call` is enabled");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        pkg_config::Config::new()
            .probe("libpulse-simple")
            .expect(
                "system library `libpulse-simple` (libpulse-dev) is required on Linux when feature `call` is enabled",
            );
    }

    compile_webrtc_apm();
    compile_openh264();
}

#[cfg(feature = "call")]
fn compile_webrtc_apm() {
    println!("cargo:rerun-if-changed=src/services/call_media/c_apm.cpp");

    let pkg_name = if std::process::Command::new("pkg-config")
        .args(["--exists", "webrtc-audio-processing-1"])
        .status()
        .is_ok_and(|s| s.success())
    {
        Some(("webrtc-audio-processing-1", false))
    } else if std::process::Command::new("pkg-config")
        .args(["--exists", "webrtc-audio-processing"])
        .status()
        .is_ok_and(|s| s.success())
    {
        Some(("webrtc-audio-processing", true))
    } else {
        None
    };

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .warnings(false)
        .file("src/services/call_media/c_apm.cpp");

    if let Some((pkg, is_v03)) = pkg_name {
        let cflags_out = std::process::Command::new("pkg-config")
            .args(["--cflags", pkg])
            .output()
            .ok();
        let mut added_include = false;
        if let Some(out) = cflags_out.filter(|o| o.status.success()) {
            for flag in String::from_utf8_lossy(&out.stdout).split_whitespace() {
                if let Some(inc) = flag.strip_prefix("-I") {
                    build.include(inc);
                    if let Some(parent) = std::path::Path::new(inc).parent() {
                        build.include(parent);
                    }
                    added_include = true;
                }
            }
        }
        if !added_include {
            build.include(if is_v03 {
                "/usr/include/webrtc_audio_processing"
            } else {
                "/usr/include/webrtc-audio-processing-1"
            });
        }

        if is_v03 {
            build.define("HAS_WEBRTC_APM_03", None);
        }
        build
            .define("HAS_WEBRTC_APM", None)
            .define("WEBRTC_POSIX", None)
            .define("WEBRTC_LIBRARY_IMPL", None)
            .define("NOMINMAX", None);
        build.compile("alolite_apm");

        let libdir = std::process::Command::new("pkg-config")
            .args(["--variable=libdir", pkg])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map_or_else(String::new, |o| {
                String::from_utf8_lossy(&o.stdout).trim().to_string()
            });
        let is_static = !libdir.is_empty()
            && std::path::Path::new(&libdir)
                .join(format!("lib{pkg}.a"))
                .exists()
            && !std::path::Path::new(&libdir)
                .join(format!("lib{pkg}.so"))
                .exists();

        let libs_args = if is_static {
            vec!["--libs", "--static", pkg]
        } else {
            vec!["--libs", pkg]
        };
        let libs_out = std::process::Command::new("pkg-config")
            .args(&libs_args)
            .output()
            .ok();
        let mut added_lib = false;
        if let Some(out) = libs_out.filter(|o| o.status.success()) {
            for flag in String::from_utf8_lossy(&out.stdout).split_whitespace() {
                if let Some(dir) = flag.strip_prefix("-L") {
                    println!("cargo:rustc-link-search=native={dir}");
                } else if let Some(lib) = flag.strip_prefix("-l") {
                    if is_static && lib == pkg {
                        println!("cargo:rustc-link-lib=static={lib}");
                    } else {
                        println!("cargo:rustc-link-lib={lib}");
                    }
                    added_lib = true;
                }
            }
        }
        if !added_lib {
            println!("cargo:rustc-link-lib={pkg}");
        }
    } else {
        println!(
            "cargo:warning=webrtc-audio-processing-1 / webrtc-audio-processing not found via pkg-config; compiling APM stubs"
        );
        build.compile("alolite_apm");
    }
}

#[cfg(feature = "call")]
fn compile_openh264() {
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
        println!("cargo:warning=openh264 not found via pkg-config; compiling OpenH264 stubs");
        build.compile("alolite_openh264");
    }
}
