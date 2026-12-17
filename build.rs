fn main() {
    // The prebuilt Windows ONNX Runtime includes the DirectML EP. We only use the CPU EP,
    // so delay-load DirectML.dll: the exe then starts without it.
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows-msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:DirectML.dll");
        println!("cargo:rustc-link-lib=delayimp");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
