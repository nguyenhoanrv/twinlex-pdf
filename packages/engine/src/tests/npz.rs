//! Reads the arrays numpy saved, which hold what the Python libraries returned.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

/// The arrays of an `.npz` file: shape and values.
pub struct Arrays(BTreeMap<String, (Vec<usize>, Vec<f64>)>);

impl Arrays {
    pub fn read(file: &[u8]) -> Self {
        let mut archive = zip::ZipArchive::new(Cursor::new(file)).expect("an .npz file is a zip archive");
        let arrays = (0..archive.len()).map(|n| {
            let mut entry = archive.by_index(n).expect("an entry");
            let name = entry.name().trim_end_matches(".npy").to_string();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).expect("an array");
            (name, array(&bytes))
        });
        Self(arrays.collect())
    }

    pub fn shape(&self, name: &str) -> &[usize] {
        &self.0[name].0
    }

    pub fn values(&self, name: &str) -> &[f64] {
        &self.0[name].1
    }
}

fn array(bytes: &[u8]) -> (Vec<usize>, Vec<f64>) {
    let file = npyz::NpyFile::new(bytes).expect("an .npy file");
    let shape = file.shape().iter().map(|n| *n as usize).collect();
    fn all<T: npyz::Deserialize + Into<f64>>(file: npyz::NpyFile<&[u8]>) -> Vec<f64> {
        file.into_vec::<T>().expect("numbers of one kind").into_iter().map(Into::into).collect()
    }
    let values = match file.dtype().descr().trim_matches('\'') {
        "|u1" => all::<u8>(file),
        "<i4" => all::<i32>(file),
        "<f4" => all::<f32>(file),
        "<f8" => all::<f64>(file),
        other => panic!("unknown kind of number: {other}"),
    };
    (shape, values)
}
