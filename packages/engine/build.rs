//! Links what ONNX Runtime needs on macOS.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "macos") {
        // Its Core ML part asks for the version of the system through clang's runtime library, which Rust leaves out (`-nodefaultlibs`).
        println!("cargo:rustc-link-arg=-fapple-link-rtlib");
    }
}
