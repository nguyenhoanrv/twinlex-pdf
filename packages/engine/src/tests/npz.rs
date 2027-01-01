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
    let length = usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    let header = std::str::from_utf8(&bytes[10..10 + length]).expect("a header");
    let between = |from: &str, to: char| {
        let rest = &header[header.find(from).expect("a field of the header") + from.len()..];
        rest[..rest.find(to).expect("its end")].to_string()
    };
    assert!(header.contains("'fortran_order': False"));
    let shape = between("'shape': (", ')').split(',').filter_map(|n| n.trim().parse().ok()).collect();
    let data = &bytes[10 + length..];
    fn all<const N: usize>(data: &[u8], read: fn([u8; N]) -> f64) -> Vec<f64> {
        data.as_chunks::<N>().0.iter().map(|v| read(*v)).collect()
    }
    let values = match between("'descr': '", '\'').as_str() {
        "|u1" => all(data, |[v]| f64::from(v)),
        "<i4" => all(data, |v| f64::from(i32::from_le_bytes(v))),
        "<f4" => all(data, |v| f64::from(f32::from_le_bytes(v))),
        "<f8" => all(data, f64::from_le_bytes),
        other => panic!("unknown kind of number: {other}"),
    };
    (shape, values)
}
