//! What a download does to the run that needs it.

use super::*;
use crate::pipeline::run::elapsed;
use crate::tests::support::{FakeServer, Reply};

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

/// The models that read the language of a scan come before the language is known. The app shows that this goes on, and not a finished download.
#[test]
fn reading_the_language_is_announced_after_a_download() {
    let server = FakeServer::start(|_| Reply::new(200, "abc"));
    let address: &'static str = server.url("/a.onnx").leak();
    let package = Package { sources: vec![Source::Mirror(vec![address].leak())].leak(), ..PACKAGE };
    let home = folder(&[]);
    let stages = || {
        let out = Out::default();
        let progress = Progress::writing_to(out.clone());
        in_a_run(&CancellationToken::new(), |blocking| assets::get_for_language(&package, home.path(), &progress, blocking)).unwrap();
        let stages = out.events().into_iter().filter(|event| event["type"] == "stage");
        stages.map(|event| event["stage"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(stages(), ["prepare", "ocr"]);
    assert!(stages().is_empty(), "the models are there");
}
