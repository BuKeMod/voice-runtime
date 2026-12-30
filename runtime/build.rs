use std::{env, path::PathBuf};

fn required_path(name: &str) -> PathBuf {
    println!("cargo:rerun-if-env-changed={name}");
    PathBuf::from(env::var_os(name).unwrap_or_else(|| {
        panic!("{name} is missing. Build using python3 scripts/build-runtime.py")
    }))
}

fn main() {
    let tiny = required_path("VOICE_TINY_SOURCE");
    let tiny_lib = required_path("VOICE_TINY_LIB");
    let ort = required_path("VOICE_ORT");
    let native = PathBuf::from("../native");
    for name in ["engine.h", "engine.c"] {
        println!("cargo:rerun-if-changed={}", native.join(name).display());
    }
    println!("cargo:rerun-if-changed={}", tiny_lib.display());
    cc::Build::new()
        .include(tiny.join("include"))
        .include(ort.join("include"))
        .file(native.join("engine.c"))
        .std("c11")
        .opt_level(3)
        .compile("voice_engine");
    println!("cargo:rustc-link-search=native={}", tiny_lib.display());
    println!("cargo:rustc-link-lib=static=tinyasr");
    let ort_lib = ort.join("lib");
    println!("cargo:rustc-link-search=native={}", ort_lib.display());
    println!("cargo:rustc-link-lib=dylib=onnxruntime");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", ort_lib.display());
    }
}
