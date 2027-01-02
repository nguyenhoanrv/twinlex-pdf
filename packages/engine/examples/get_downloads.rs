//! Downloads every model and font the engine may need into the cache of this user, as the engine does when it needs them:
//!
//! ```text
//! cargo run --example get_downloads
//! ```
//!
//! For CI, so that the tests find them there and the network is asked in one place.

use std::error::Error;

use twinlex_engine::cancel::CancellationToken;
use twinlex_engine::downloads::{EMBEDDING_MODEL, JAPANESE_FONTS, LAYOUT_MODEL, OCR_MODELS, ensure, home};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    for package in [LAYOUT_MODEL, OCR_MODELS, JAPANESE_FONTS, EMBEDDING_MODEL] {
        println!("{}", ensure(&package, &home()?, &mut |_, _| {}, &CancellationToken::new()).await?.display());
    }
    Ok(())
}
