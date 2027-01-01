//! ONNX Runtime, which runs the models of this engine: one set-up for the whole process.
//!
//! It is part of the executable, except with the feature `onnxruntime-beside` (the Linux package), where it is loaded from the library next to
//! the executable.

use std::sync::{Mutex, PoisonError};

use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::{AutoDevicePolicy, SessionBuilder};

#[cfg(feature = "onnxruntime-beside")]
const LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else if cfg!(target_os = "macos") {
    "libonnxruntime.dylib"
} else {
    "libonnxruntime.so"
};

/// ONNX Runtime cannot be loaded, or refuses a model.
#[derive(Clone, Debug, thiserror::Error)]
#[error("ONNX Runtime: {0}")]
pub struct OnnxError(pub String);

impl OnnxError {
    pub fn of(error: impl std::fmt::Display) -> Self {
        Self(error.to_string())
    }
}

#[cfg(feature = "onnxruntime-beside")]
fn start() -> Result<Environment, OnnxError> {
    let library = crate::install::executable()
        .and_then(|executable| Some(executable.parent()?.join(LIBRARY)))
        .ok_or_else(|| OnnxError(format!("không biết {LIBRARY} nằm ở đâu")))?;
    ort::init_from(library).map_err(OnnxError::of)?.with_telemetry(false).build().map_err(OnnxError::of)
}

#[cfg(not(feature = "onnxruntime-beside"))]
fn start() -> Result<Environment, OnnxError> {
    ort::init().with_telemetry(false).build().map_err(OnnxError::of)
}

/// The options of a new session, which runs on the processor unless an execution provider is added.
///
/// The device is always named: left to itself, ONNX Runtime takes Core ML on macOS, and a GPU or NPU elsewhere, whose answers differ.
pub fn session() -> Result<SessionBuilder, OnnxError> {
    static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);
    let mut environment = ENVIRONMENT.lock().unwrap_or_else(PoisonError::into_inner);
    if environment.is_none() {
        *environment = Some(start()?);
    }
    let environment = environment.as_ref().expect("just set");
    Session::builder(environment).map_err(OnnxError::of)?.with_auto_device(AutoDevicePolicy::PreferCPU).map_err(OnnxError::of)
}
