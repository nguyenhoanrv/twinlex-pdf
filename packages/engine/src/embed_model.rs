//! The embedding model of the search in a book: its files, downloaded when first needed, and the vectors it gives.
//!
//! Without a network the user can put both files into the folder by hand; the error message says which, from where and where to.

use std::path::Path;

use ort::session::Session;
use ort::value::Tensor;
use tokenizers::{PaddingParams, Tokenizer, TruncationParams};

use crate::cancel::{CancellationToken, Cancelled};
use crate::downloads::{self, EMBEDDING_MODEL, EnsureError};
use crate::onnx::{self, OnnxError};

/// Changes whenever the vectors change: the folders and metadata of the indexes carry it.
pub const MODEL_ID: &str = "e5-small-int8";
const WIDTH: usize = 384;
const MAX_TOKENS: usize = 512;

/// What a text is: the model wants to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Query,
    Passage,
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum EmbedError {
    /// The model cannot be made available; the message is meant for the user.
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    /// It is there, and failed at its work.
    #[error(transparent)]
    Failed(#[from] OnnxError),
}

pub trait Embedder: Send + Sync {
    fn model_id(&self) -> &str;

    /// The length of its vectors.
    fn width(&self) -> usize;

    /// One vector of length 1 per text. Blocks until they are there.
    fn embed(&self, texts: &[&str], kind: Kind) -> Result<Vec<Vec<f32>>, EmbedError>;
}

/// At most 4 and half of the processors, so that indexing a book does not take the whole machine.
fn threads() -> usize {
    (std::thread::available_parallelism().map_or(2, usize::from) / 2).clamp(1, 4)
}

/// multilingual-e5-small: the mean over the tokens of a text, scaled to length 1.
pub struct E5 {
    /// Several books and questions share one session, which works for one of them at a time. This lock serves them in the order they came:
    /// a question waits for one batch of an index at most.
    session: tokio::sync::Mutex<Session>,
    tokenizer: Tokenizer,
    has_token_types: bool,
}

impl E5 {
    pub fn open(folder: &Path) -> Result<Self, EmbedError> {
        let refused = |e: &dyn std::fmt::Display| EmbedError::Unavailable(format!("không nạp được model tìm kiếm trong {}: {e}", folder.display()));
        let [model, tokenizer] = EMBEDDING_MODEL.files else { unreachable!("the package has two files") };
        let session = onnx::session().map_err(|e| refused(&e))?.with_intra_threads(threads()).map_err(|e| refused(&e))?;
        let session = { session }.commit_from_file(folder.join(model.name)).map_err(|e| refused(&e))?;
        let mut tokenizer = Tokenizer::from_file(folder.join(tokenizer.name)).map_err(|e| refused(&e))?;
        tokenizer.with_truncation(Some(TruncationParams { max_length: MAX_TOKENS, ..TruncationParams::default() })).map_err(|e| refused(&e))?;
        tokenizer.with_padding(Some(PaddingParams::default()));
        let has_token_types = session.inputs().iter().any(|input| input.name() == "token_type_ids");
        Ok(Self { session: session.into(), tokenizer, has_token_types })
    }
}

impl Embedder for E5 {
    fn model_id(&self) -> &str {
        MODEL_ID
    }

    fn width(&self) -> usize {
        WIDTH
    }

    fn embed(&self, texts: &[&str], kind: Kind) -> Result<Vec<Vec<f32>>, EmbedError> {
        let prefix = match kind {
            Kind::Query => "query: ",
            Kind::Passage => "passage: ",
        };
        let texts: Vec<String> = texts.iter().map(|text| format!("{prefix}{text}")).collect();
        let encoded = self.tokenizer.encode_batch(texts, true).map_err(OnnxError::of)?;
        let shape = [encoded.len(), encoded.first().map_or(0, |text| text.get_ids().len())];
        let numbers = |of: fn(&tokenizers::Encoding) -> &[u32]| -> Vec<i64> {
            encoded.iter().flat_map(|text| of(text).iter().map(|number| i64::from(*number))).collect()
        };
        let mask = numbers(tokenizers::Encoding::get_attention_mask);
        let mut inputs = ort::inputs![
            "input_ids" => Tensor::from_array((shape, numbers(tokenizers::Encoding::get_ids))).map_err(OnnxError::of)?,
            "attention_mask" => Tensor::from_array((shape, mask.clone())).map_err(OnnxError::of)?,
        ];
        if self.has_token_types {
            let types = Tensor::from_array((shape, vec![0_i64; mask.len()])).map_err(OnnxError::of)?;
            inputs.push(("token_type_ids".into(), types.into()));
        }
        let mut session = self.session.blocking_lock();
        let outputs = session.run(inputs).map_err(OnnxError::of)?;
        let (shape, hidden) = outputs[0].try_extract_tensor::<f32>().map_err(OnnxError::of)?;
        let width = usize::try_from(shape[2]).map_err(OnnxError::of)?;
        let length = mask.len() / encoded.len();
        Ok(hidden.chunks_exact(length * width).zip(mask.chunks_exact(length)).map(|(tokens, mask)| mean(tokens, mask, width)).collect())
    }
}

/// The mean of the vectors of the real tokens, scaled to length 1.
fn mean(tokens: &[f32], mask: &[i64], width: usize) -> Vec<f32> {
    let mut mean = vec![0_f32; width];
    for (token, _) in tokens.chunks_exact(width).zip(mask).filter(|(_, real)| **real != 0) {
        mean.iter_mut().zip(token).for_each(|(sum, value)| *sum += value);
    }
    let count = mask.iter().sum::<i64>().max(1) as f32;
    mean.iter_mut().for_each(|value| *value /= count);
    let length = mean.iter().map(|value| value * value).sum::<f32>().sqrt().max(1e-12);
    mean.iter_mut().for_each(|value| *value /= length);
    mean
}

/// Downloads the model when needed (size and hash are checked each time), then opens it.
pub async fn load(home: &Path, report: &mut (dyn FnMut(u64, u64) + Send), cancel: &CancellationToken) -> Result<E5, EmbedError> {
    let folder = downloads::ensure(&EMBEDDING_MODEL, home, report, cancel).await.map_err(|e| match e {
        EnsureError::Cancelled(cancelled) => cancelled.into(),
        EnsureError::Download(e) => EmbedError::Unavailable(e.to_string()),
        EnsureError::Disk(e) => {
            EmbedError::Unavailable(format!("không ghi được model tìm kiếm vào {}: {e}", home.join(EMBEDDING_MODEL.folder).display()))
        }
    })?;
    crate::cancel::check(cancel)?;
    tokio::task::spawn_blocking(move || E5::open(&folder)).await.map_err(OnnxError::of)?
}
