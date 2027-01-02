//! What the app and the engine share: the shapes of their files and streams, the text rules both must apply the same way, and
//! what both do before they start a child process.
//!
//! The shapes describe well-formed files. Each side reads a file a person or an older version may have damaged in its own tolerant way,
//! and uses these types for the parts that are sound.

/// Types generated from `packages/contracts/schema/` (do not edit; `npm run gen --workspace @twinlex/contracts`).
/// The generated files cannot carry the allowance themselves: the `done` event holds a whole `result.json` next to small variants.
#[allow(clippy::large_enum_variant)]
mod generated;

pub mod cjk;
pub mod env_file;
pub mod own_files;
pub mod source_lang;
pub mod term_match;

pub use generated::*;
