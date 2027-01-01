//! Whole runs of the command `twinlex`, as the app starts it, with a stand-in for the model provider: nothing is paid for.
//!
//! Needs the model gateway (`npm run build --workspace @twinlex/gateway`). The layout model is downloaded when it is not there yet.

mod append;
mod command;
mod documents;
mod errors;
mod first_run;
mod golden;
mod maps;
mod progress;
mod rebuild;
mod records;
mod retranslate;
mod secrets;
/// The HTTP server of the unit tests. It names these modules of the crate.
#[allow(dead_code, reason = "not every helper of the unit tests is needed here")]
#[path = "../../src/tests/support.rs"]
mod server;
mod stop_and_continue;
mod stub;

use twinlex_engine::{drawing, env};
