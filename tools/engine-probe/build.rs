//! Compiles the C functions that call MuPDF where neither `mupdf` nor the wrapper in `mupdf-sys` reaches it. They need MuPDF's headers, whose
//! place `mupdf-sys` does not tell: `cargo metadata` does.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/shim.c");
    let run = Command::new(env::var("CARGO").unwrap())
        .args(["metadata", "--format-version", "1", "--offline", "--manifest-path", "Cargo.toml"])
        // the packages of other platforms are not downloaded
        .args(["--filter-platform", &env::var("TARGET").unwrap()])
        .output()
        .expect("cargo metadata");
    let text = String::from_utf8(run.stdout).unwrap();
    let at = text.find("mupdf-sys-").expect("mupdf-sys among the packages");
    let start = text[..at].rfind('"').unwrap() + 1;
    let end = at + text[at..].find(['/', '\\']).unwrap();
    let root = PathBuf::from(text[start..end].replace("\\\\", "\\"));
    cc::Build::new().file("src/shim.c").include(root.join("mupdf/include")).warnings(false).compile("probe_shim");
}
