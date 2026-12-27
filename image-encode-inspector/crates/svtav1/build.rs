//! Builds SVT-AV1-HDR (https://github.com/juliobbv-p/svt-av1-hdr) from its release source with CMake, and the small
//! C shim around its API (src/shim.c), both linked statically. The same way as crates\aom.
//!
//! The source: `SVT_AV1_HDR_SRC` (an unpacked tree), else the pinned release, downloaded once by CMake (SHA-256
//! checked) into the build folder. To use another release, change VERSION and SHA256.
//! Needs CMake (`CMAKE` names it, else `cmake` on PATH) and a C compiler; with the `asm` feature also nasm.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

const VERSION: &str = "4.3.2";
const SHA256: &str = "7f63d1e8e36617a7f90b6e9b1e0a9f505c6f73a642dbc3a52a193a902bee4e99";

fn source(out: &Path) -> PathBuf {
    println!("cargo:rerun-if-env-changed=SVT_AV1_HDR_SRC");
    if let Ok(src) = env::var("SVT_AV1_HDR_SRC") {
        return PathBuf::from(src);
    }
    let dir = out.join(format!("SVT-AV1-HDR-{VERSION}"));
    if dir.join("CMakeLists.txt").exists() {
        return dir;
    }
    let url = format!("https://github.com/juliobbv-p/svt-av1-hdr/archive/refs/tags/v{VERSION}.tar.gz");
    let script = out.join("fetch.cmake");
    let text = format!(
        "file(DOWNLOAD \"{url}\" \"${{OUT}}/source.tar.gz\" EXPECTED_HASH SHA256={SHA256} STATUS st TLS_VERIFY ON)\n\
         list(GET st 0 code)\n\
         if(NOT code EQUAL 0)\n  message(FATAL_ERROR \"downloading {url} failed: ${{st}}\")\nendif()\n\
         file(ARCHIVE_EXTRACT INPUT \"${{OUT}}/source.tar.gz\" DESTINATION \"${{OUT}}\")\n"
    );
    std::fs::write(&script, text).expect("write the fetch script");
    let status = Command::new(env::var("CMAKE").unwrap_or_else(|_| "cmake".into()))
        .arg(format!("-DOUT={}", out.display().to_string().replace('\\', "/")))
        .arg("-P")
        .arg(&script)
        .status()
        .expect("CMake not found: install it (Visual Studio's \"C++ CMake tools\", or cmake.org)");
    assert!(status.success(), "getting SVT-AV1-HDR's source failed");
    dir
}

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let src = source(&out);
    let lib = out.join("lib");
    let static_crt = env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default().split(',').any(|f| f == "crt-static");

    let mut cfg = cmake::Config::new(&src);
    cfg.profile("Release") // also in debug builds of the app
        .define("BUILD_SHARED_LIBS", "OFF")
        .define("BUILD_APPS", "OFF")
        .define("BUILD_TESTING", "OFF")
        // link time optimization would need the same compiler as the linker's
        .define("SVT_AV1_LTO", "OFF")
        .define("CMAKE_OUTPUT_DIRECTORY", &lib)
        .static_crt(static_crt)
        .define("CMAKE_MSVC_RUNTIME_LIBRARY", if static_crt { "MultiThreaded" } else { "MultiThreadedDLL" })
        .build_target("SvtAv1Enc");
    if env::var_os("CARGO_FEATURE_ASM").is_none() {
        println!("cargo:warning=SVT-AV1-HDR built without assembly (no `asm` feature / nasm): it is much slower");
        cfg.define("COMPILE_C_ONLY", "ON");
    }
    cfg.build();
    // multi-config generators add a folder of their own
    for dir in [lib.join("Release"), lib] {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }

    cc::Build::new()
        .file("src/shim.c")
        .include(src.join("Source/API"))
        .static_crt(static_crt)
        .warnings(true)
        .compile("svt_av1_hdr_shim");
    println!("cargo:rustc-link-lib=static=SvtAv1Enc");
    if env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("unix") {
        println!("cargo:rustc-link-lib=m");
        println!("cargo:rustc-link-lib=pthread");
    }
    println!("cargo:rerun-if-changed=src/shim.c");
    println!("cargo:rerun-if-changed=build.rs");
}
