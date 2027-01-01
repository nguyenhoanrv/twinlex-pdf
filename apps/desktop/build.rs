fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Windows gives the main thread 1 MB of stack, too little to lay out a window; macOS and Linux give it 8 MB.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo::rustc-link-arg-bins=/STACK:{}", 8 * 1024 * 1024);
    }
}
