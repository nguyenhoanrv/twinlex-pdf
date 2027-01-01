//! Throwaway probe: can Twinlex's Python core be replaced by Rust on BabelDOC's own crates? See README.md.

mod edits;
mod images;
mod layout;
mod pdf;
mod pipeline;

use anyhow::{Result, bail};
use std::path::PathBuf;

const USAGE: &str = "engine-probe translate SOURCE.pdf OUT_DIR TRANSLATIONS.json [--provider cpu|coreml] [--capture] [--as-before] [--layouts FILE] [--prepared FILE]";

/// Largest memory use of this process so far, in MB.
#[cfg(unix)]
fn peak_mb() -> f64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
    usage.ru_maxrss as f64 / if cfg!(target_os = "macos") { 1e6 } else { 1e3 }
}
#[cfg(not(unix))]
fn peak_mb() -> f64 {
    0.0
}

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut option = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.remove(at);
        Some(args.remove(at))
    };
    let provider = option("--provider").unwrap_or_else(|| if cfg!(target_os = "macos") { "coreml" } else { "cpu" }.into());
    let (layouts, prepared) = (option("--layouts").map(PathBuf::from), option("--prepared").map(PathBuf::from));
    let mut flag = |name: &str| args.iter().position(|a| a == name).map(|at| args.remove(at)).is_some();
    let (capture, as_before) = (flag("--capture"), flag("--as-before"));
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["version"] => println!("engine-probe {}", env!("CARGO_PKG_VERSION")),
        ["translate", source, out, table] => {
            let translations = serde_json::from_slice(&std::fs::read(table)?)?;
            let options = pipeline::Options { source: source.into(), out: out.into(), translations, provider, capture, as_before, layouts, prepared };
            let mut report = pipeline::run(&options)?;
            report["peak_rss_mb"] = peak_mb().round().into();
            std::fs::write(options.out.join("timing.json"), serde_json::to_vec_pretty(&report)?)?;
            println!("{report}");
        }
        ["read", models, out, pictures @ ..] => images::read(models.as_ref(), out.as_ref(), pictures)?,
        ["image-ops", recorded] => images::repeat(recorded.as_ref())?,
        ["pdf-read", source, out] => edits::read(source.as_ref(), out.as_ref())?,
        ["pdf-edit", plan, out] => edits::edit(plan.as_ref(), out.as_ref())?,
        ["layout", source, out] => {
            let out = PathBuf::from(out);
            let cache = out.parent().unwrap_or(&out).join("coreml-rust");
            let began = std::time::Instant::now();
            let mut model = layout::Model::load(&pipeline::layout_model(), &provider, &cache)?;
            let load_ms = began.elapsed().as_secs_f64() * 1e3;
            let pages = model.inspect(source.as_ref(), &out)?;
            let report = serde_json::json!({"provider": provider, "load_ms": load_ms, "pages": pages, "peak_rss_mb": peak_mb()});
            std::fs::write(out.join("layout.json"), serde_json::to_vec(&report)?)?;
        }
        _ => bail!("{USAGE}"),
    }
    Ok(())
}
