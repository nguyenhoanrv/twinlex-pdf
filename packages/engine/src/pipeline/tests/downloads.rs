//! What a download does to the run that needs it.

use super::*;
use crate::pipeline::run::elapsed;

/// The app learns from a run how long the next one will take.
#[test]
fn the_time_of_a_download_is_not_that_of_the_translation() {
    let clock = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
    assert_eq!((elapsed(clock, 0.0), elapsed(clock, 45.0), elapsed(clock, 90.0)), (60, 15, 0));
}

/// Also one that failed, whose run is in the list of runs all the same.
#[test]
fn a_run_adds_up_its_downloads() {
    let (place, home) = (folder(&[]), folder(&[]));
    let spent = Mutex::new(Vec::new());
    let (error, result) = failed_run(place.path(), |mut job| {
        job.home = home.path().to_owned();
        for _ in 0..2 {
            assert!(job.get(&PACKAGE).is_err());
            spent.lock().unwrap().push(job.run.download_s);
        }
        std::fs::write(home.path().join("models/a.onnx"), "abc").unwrap();
        job.get(&PACKAGE)?; // nothing is missing, so it takes no time
        spent.lock().unwrap().push(job.run.download_s);
        anyhow::bail!("đủ rồi")
    });
    let spent = spent.into_inner().unwrap();
    assert!(0.0 < spent[0] && spent[0] < spent[1] && spent[1] == spent[2], "{spent:?}");
    assert!(error.to_string().contains("đủ rồi") && result["elapsed_s"].is_u64());
}
