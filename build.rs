use std::process::Command;

fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows-msvc") {
        // The prebuilt Windows ONNX Runtime includes the DirectML EP. We only use the CPU EP,
        // so delay-load DirectML.dll: the exe then starts without it.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:DirectML.dll");
        println!("cargo:rustc-link-lib=delayimp");
    }
    if target.contains("apple-darwin") {
        // ORT's CoreML code uses @available(), which needs ___isPlatformVersionAtLeast
        // from the clang runtime that rustc does not link by default.
        if let Ok(out) = Command::new("xcrun").args(["clang", "--print-runtime-dir"]).output() {
            let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let lib = std::path::Path::new(&dir).join("libclang_rt.osx.a");
            if lib.exists() {
                println!("cargo:rustc-link-arg-bins={}", lib.display());
            } else {
                println!("cargo:warning=libclang_rt.osx.a not found in '{dir}'; link may fail");
            }
        }
    }
    // app icon in the exe (only when building on Windows: the resource compiler is Windows-only)
    if target.contains("windows") && cfg!(windows) {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/logo/subordinate.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon not embedded: {e}");
        }
    }
    println!("cargo:rerun-if-changed=assets/logo/subordinate.ico");
    println!("cargo:rerun-if-changed=build.rs");
}
