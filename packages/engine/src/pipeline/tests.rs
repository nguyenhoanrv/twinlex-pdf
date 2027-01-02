use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use babeldoc_engine::{Hooks, Stage};
use serde_json::{Value, json};

use super::book::files_to_place;
use super::pictures::each_apart;
use super::run::{Job, Part, WorkFolder, has_outputs, is_made_with, prune_review_log, run_steps};
use super::stages::{Stages, finishing};
use super::*;
use crate::cancel::CancellationToken;
use crate::downloads::{File, Hash, Package, Source};
use crate::file_errors::code_of;
use crate::glossary::GlossaryError;
use crate::llm::LlmError;
use crate::memory::Memory;
use crate::tests::support::{TEXT_PDF, variables};

mod downloads;

/// The events of a run.
#[derive(Clone, Default)]
struct Out(Arc<Mutex<Vec<u8>>>);

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Out {
    fn events(&self) -> Vec<Value> {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }
}

/// A folder with these files.
fn folder(files: &[(&str, String)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    files.iter().for_each(|(name, text)| std::fs::write(folder.path().join(name), text).unwrap());
    folder
}

/// What `work` returns, on a thread of its own while this one drives the calls, as in a run.
fn in_a_run<T: Send>(cancel: &CancellationToken, work: impl FnOnce(&Blocking) -> T + Send) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (done, finished) = tokio::sync::oneshot::channel();
    std::thread::scope(|scope| {
        runtime.block_on(async {
            let blocking = Blocking::new(cancel.clone());
            scope.spawn(move || drop(done.send(work(&blocking))));
            finished.await.unwrap()
        })
    })
}

/// One figure that cannot be read or drawn leaves the others in the translation.
#[test]
fn a_failure_of_one_figure_is_its_own() {
    let work = |_: usize, figure: &i32| match figure {
        0 => anyhow::bail!("the picture cannot be read"),
        1 => panic!("a bug"),
        figure => Ok(figure * 2),
    };
    let results = each_apart(&[3, 0, 1, 4], |_| false, work).unwrap();
    let texts: Vec<String> = results.iter().map(|result| result.as_ref().map_or_else(ToString::to_string, ToString::to_string)).collect();
    assert_eq!(texts, ["6", "the picture cannot be read", "lỗi bên trong chương trình: a bug", "8"]);
    let error = each_apart(&[3, 0, 1, 4], |error| error.to_string().contains("read"), work).unwrap_err();
    assert_eq!(error.to_string(), "the picture cannot be read", "an error that ends the run");
}

#[test]
fn the_output_folder_lies_beside_the_pdf() {
    let place = folder(&[("bài báo.pdf", String::new())]);
    let root = dunce::canonicalize(place.path()).unwrap();
    let of = |out: Option<&str>| Options { pdf: place.path().join("bài báo.pdf"), out: out.map(|out| root.join(out)), ..Default::default() }.out_dir();
    assert_eq!((of(None), of(Some("x/y"))), (root.join("bài báo-vi"), root.join("x/y")));
}

#[test]
fn a_part_of_the_book_does_not_replace_the_whole() {
    let book = |segments: Value| json!({"status": "ok", "finished_at": "t", "pages": "1-6", "total_pages": 10, "segments": segments}).to_string();
    let check = |result: String, pages| check_not_overwriting(folder(&[("result.json", result)]).path(), 10, pages);
    let two = book(json!([{}, {}]));
    let message = check(two.clone(), Some("1-4,8")).unwrap_err().to_string();
    assert!(message.contains("2 phần (trang 1-6)") && message.contains("không phủ trang 5-6") && message.contains("--append"), "{message}");
    assert!(check(two.clone(), Some("1-7")).is_ok() && check(two.clone(), None).is_ok(), "all of its pages again");
    assert!(check(book(json!([{}])), Some("1")).is_ok(), "a book translated in one go may be translated again in part");
    assert!(check(two.replace("\"ok\"", "\"error\""), Some("1")).is_ok() && check("{".into(), Some("1")).is_ok(), "no good translation there");
}

#[test]
fn a_segment_has_the_time_of_the_steps_and_the_money_of_the_passes() {
    let result = json!({
        "model": "m", "elapsed_s": 12, "timing": {"glossary_s": 2.0, "translate_s": 5.55, "map_s": null, "pages": 9},
        "usage": {"glossary": {"calls": 0, "cost_usd": null}, "draft": {"calls": 2, "cost_usd": 0.25}, "review": {"calls": 1, "cost_usd": 0.1}},
    });
    let segment = segment_of(&result, Some("1-2".into()), "now");
    assert_eq!((&segment["pages"], &segment["model"], &segment["finished_at"]), (&json!("1-2"), &json!("m"), &json!("now")));
    assert_eq!((segment["translate_s"].as_f64(), segment["setup_s"].as_f64()), (Some(7.5), Some(4.5)));
    assert_eq!((segment["glossary_usd"].as_f64(), segment["translate_usd"].as_f64()), (Some(0.0), Some(0.35)), "a pass without calls costs nothing");
    let unknown = json!({"usage": {"draft": {"calls": 1, "cost_usd": null}, "review": {"calls": 1, "cost_usd": 0.1}}});
    assert_eq!(segment_of(&unknown, None, "")["translate_usd"], Value::Null, "an unknown price makes the sum unknown");
}

#[test]
fn only_the_review_lines_of_the_finished_run_stay() {
    let place = folder(&[("review.jsonl", "{\"run_id\": \"a\", \"n\": 1}\nhỏng\n{\"run_id\": \"b\", \"n\": 2}\n".into())]);
    prune_review_log(place.path(), "b").unwrap();
    assert_eq!(std::fs::read_to_string(place.path().join("review.jsonl")).unwrap(), "{\"run_id\": \"b\", \"n\": 2}\n");
    prune_review_log(folder(&[]).path(), "b").unwrap(); // a run without a review has no log
}

#[test]
fn a_result_counts_when_one_of_its_files_is_there() {
    let place = folder(&[("a.pdf", String::new())]);
    let with = |paths: &[&Path]| has_outputs(&json!({"outputs": paths}));
    assert!(with(&[&place.path().join("gone.pdf"), &place.path().join("a.pdf")]));
    assert!(!with(&[&place.path().join("gone.pdf")]) && !has_outputs(&json!({})));
}

#[test]
fn the_work_folder_starts_empty_and_goes_away() {
    let place = folder(&[]);
    let path = place.path().join("work");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("old"), "x").unwrap(); // from a run that was killed
    let work = WorkFolder::new(path.clone()).unwrap();
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 0);
    drop(work);
    assert!(!path.exists());
}

#[test]
fn the_bar_of_the_translation_never_goes_back() {
    let (out, lines) = (Out::default(), Mutex::new(Vec::new()));
    let progress = Progress::writing_to(out.clone());
    let cancel = CancellationToken::new();
    in_a_run(&cancel, |blocking| {
        let log = |line: String| lines.lock().unwrap().push(line);
        let stages = Stages::new(&progress, blocking, &log, 1.0);
        for (stage, done, total) in [(Stage::Parse, 0, 2), (Stage::Parse, 1, 2), (Stage::Parse, 2, 2), (Stage::Translate, 0, 40), (Stage::Translate, 40, 40)] {
            Hooks::progress(&stages, stage, done, total);
        }
        Hooks::progress(&stages, Stage::DetectScan, 0, 0); // reported late
        stages.saving();
        stages.saved();
        assert!(!stages.is_cancelled());
        cancel.cancel();
        assert!(stages.is_cancelled());
    });
    finishing(&progress, "Ghi kết quả", 1.0);
    let events = out.events();
    let percents: Vec<f64> = events.iter().map(|event| event["percent"].as_f64().unwrap()).collect();
    assert!(percents.is_sorted(), "{percents:?}");
    assert_eq!((percents[percents.len() - 2], percents[percents.len() - 1]), (95.0, 100.0));
    let translating = events.iter().find(|event| event["total"] == 40).unwrap();
    assert_eq!((&translating["stage"], &translating["message"]), (&json!("translate"), &json!("AI đang dịch: 0/40 đoạn")));
    assert_eq!(events.iter().filter(|event| event["message"] == "Đang đọc nội dung PDF").count(), 2, "what follows at once is left out");
    let lines = lines.into_inner().unwrap();
    assert_eq!((lines.len(), &*lines[0]), (4, "   [  0%] Đang đọc nội dung PDF"), "one line a stage: {lines:?}");
}

/// A file that is three bytes long, at an address nobody answers.
static PACKAGE: Package = Package {
    what: "phần thử",
    folder: "models",
    files: &[File { name: "a.onnx", size: 3, hash: Hash::Sha256("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad") }],
    sources: &[Source::Mirror(&["http://127.0.0.1:9/a.onnx"])],
};

#[test]
fn what_is_there_is_not_downloaded_and_what_cannot_be_had_ends_the_run() {
    let (place, out) = (folder(&[]), Out::default());
    let progress = Progress::writing_to(out.clone());
    let get = |cancel: &CancellationToken| in_a_run(cancel, |blocking| assets::get(&PACKAGE, place.path(), &progress, blocking).map_err(|(e, _)| e));

    let error = get(&CancellationToken::new()).unwrap_err();
    assert_eq!(code_of(&error).as_deref(), Some("asset_download"));
    assert!(error.to_string().contains("a.onnx"), "says which file to get by hand: {error}");
    let event = &out.events()[0];
    assert_eq!((&event["type"], &event["stage"], &event["message"]), (&json!("stage"), &json!("prepare"), &json!("Đang tải phần thử (0 MB, chỉ một lần)")));

    let seen = out.events().len();
    std::fs::write(place.path().join("models/a.onnx"), "abc").unwrap();
    assert!(get(&CancellationToken::new()).unwrap().is_zero());
    assert_eq!(out.events().len(), seen, "nothing is said when nothing is missing");
}

/// What `work` returns with the tools of a run.
fn with_tools<T: Send>(options: &Options, work: impl FnOnce(Tools<'_>) -> T + Send) -> T {
    let settings = Settings::from_variables(&mut variables(&[("OPENAI_API_KEY", "stub")]), Some("openai/stub")).unwrap();
    in_a_run(&CancellationToken::new(), |blocking| {
        let (gateways, progress) = (Gateways::new(variables(&[])), Progress::writing_to(Out::default()));
        work(Tools { options, settings: &settings, gateways: &gateways, progress: &progress, blocking })
    })
}

/// The error of a run into `out` whose steps are `work`.
fn error_of_run(out: &Path, work: impl FnOnce(Job<'_>) -> anyhow::Result<()> + Send) -> anyhow::Error {
    let pdf = PathBuf::from(TEXT_PDF);
    let text = page_text::read(&pdf).unwrap();
    with_tools(&Options { image_mode: "auto", ..Options::default() }, |tools| {
        let input = Input { pdf, out_dir: out.to_owned(), text, selected: None, lang: "en", part: None };
        let mut run = Run::new("translate", Some(out.to_owned()));
        let finished = run_steps(input, tools, &mut run, work);
        run.write("error").unwrap();
        finished.map(drop).unwrap_err()
    })
}

/// The same with what the run left in `result.json`.
fn failed_run(out: &Path, work: impl FnOnce(Job<'_>) -> anyhow::Result<()> + Send) -> (anyhow::Error, Value) {
    let error = error_of_run(out, work);
    (error, serde_json::from_str(&std::fs::read_to_string(out.join("result.json")).unwrap()).unwrap())
}

#[test]
fn an_error_that_stops_the_glossary_keeps_its_code() {
    let place = folder(&[]);
    let stop = LlmError { message: "hết lượt".into(), code: Some("plan_limit".into()), retry_after: None };
    let (error, result) = failed_run(place.path(), |_| Err(GlossaryError::from(stop).cause()));
    assert_eq!((code_of(error.as_ref()).as_deref(), &result["error_code"]), (Some("plan_limit"), &json!("plan_limit")));
    let partial: Value = serde_json::from_str(&std::fs::read_to_string(place.path().join(".resume.json")).unwrap()).unwrap();
    assert_eq!(partial["stopped"], "plan_limit", "another model may go on");

    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    assert_eq!(code_of(GlossaryError::from(denied).cause().as_ref()).as_deref(), Some("file_access"));
}

#[test]
fn a_panic_leaves_the_records_of_the_run() {
    let place = folder(&[]);
    let (error, result) = failed_run(place.path(), |_| panic!("chỉ số {} ngoài mảng", 7));
    assert!(error.to_string().contains("chỉ số 7 ngoài mảng"), "{error}");
    assert_eq!((&result["status"], &result["cost_usd"]), (&json!("error"), &json!(0)));
    let ledger = std::fs::read_to_string(place.path().join("runs.jsonl")).unwrap();
    assert_eq!(ledger.lines().count(), 1, "{ledger}");
}

#[test]
fn a_repair_that_fails_is_left_out() {
    let place = folder(&[("broken.pdf", "not a PDF".into())]);
    let records = vec![json!({"page": 1, "kind": "body", "src_text": "a"})];
    let (error, result) = failed_run(place.path(), |mut job| {
        let mut left = records.clone();
        job.retouch(&place.path().join("broken.pdf"), &mut left, Default::default())?;
        assert_eq!(left, records);
        anyhow::bail!("tới bước sau")
    });
    assert!(error.to_string().contains("tới bước sau"), "{error:#}");
    assert!(result["timing"]["retouch_s"].is_number());
}

#[test]
fn the_memory_answers_only_for_the_table_it_was_made_with() {
    let result = |glossary: &Path| json!({"status": "ok", "finished_at": "t", "glossary": glossary}).to_string();
    let place = folder(&[("a.glossary.csv", "source,target\n".into()), ("other.csv", "source,target\n".into())]);
    std::fs::write(place.path().join("translations.json"), "{}").unwrap();
    let (own, other) = (place.path().join("a.glossary.csv"), place.path().join("other.csv"));
    let mut memory = Memory::new(None, "en");
    let fits = |memory: &Memory, glossary: &Path| is_made_with(memory, glossary, "h1", place.path());

    memory.glossary = Some("h1".into());
    assert!(fits(&memory, &own) && fits(&memory, &other), "the content counts, not the file");
    memory.glossary = Some("h0".into());
    assert!(!fits(&memory, &own));

    memory.glossary = None; // made by the Python core
    assert!(!fits(&memory, &own), "no finished translation");
    std::fs::write(place.path().join("result.json"), result(Path::new("/moved/a.glossary.csv"))).unwrap();
    assert!(fits(&memory, &own) && !fits(&memory, &other));
    std::fs::File::options().write(true).open(&own).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(9)).unwrap();
    assert!(!fits(&memory, &own), "the table was made again since");
}

#[test]
fn files_that_cannot_be_put_in_place_make_no_good_translation() {
    let place = folder(&[]);
    let (_, result) = failed_run(place.path(), |job| {
        job.run.result["status"] = "ok".into(); // as just before the files are put in place
        anyhow::bail!("không thay được a.vi.mono.pdf")
    });
    assert!(result["status"] == "error" && !is_good(&result), "{result}");
}

#[test]
fn a_record_that_cannot_be_written_does_not_hide_why_the_run_ended() {
    let place = folder(&[]);
    std::fs::create_dir_all(place.path().join("result.json/inside")).unwrap(); // nothing can take its place
    let error = error_of_run(place.path(), |_| {
        Err(LlmError { message: "hết lượt".into(), code: Some("plan_limit".into()), retry_after: None }.into())
    });
    assert_eq!(code_of(error.as_ref()).as_deref(), Some("plan_limit"), "{error:#}");
}

#[test]
fn the_map_takes_its_place_first() {
    let names = ["a.vi.mono.pdf", "paragraphs.json", "zz.json", "notes.json", "run.log", "glossary-user.applied.json", "translations.json"];
    let work = folder(&names.map(|name| (name, String::new())));
    for (is_append, count) in [(true, 4), (false, 5)] {
        let files = files_to_place(work.path(), Path::new("home"), is_append).unwrap();
        assert_eq!((files[0].place.as_path(), files.len()), (Path::new("home/paragraphs.json"), count));
    }
}

/// What `change` does to a translation of `text.pdf` with these files beside `result`, and the folder afterwards.
fn change_book<T: Send>(
    options: Options,
    result: Value,
    files: &[(&str, Value)],
    change: impl FnOnce(&mut book::Job<'_>) -> T + Send,
) -> (T, tempfile::TempDir) {
    let place = tempfile::tempdir().unwrap();
    let home = place.path().join("text-vi");
    std::fs::create_dir(&home).unwrap();
    let pdf = home.join("text.vi.mono.pdf");
    std::fs::copy(TEXT_PDF, &pdf).unwrap();
    let mut whole = json!({"status": "ok", "finished_at": "t", "pages": "1", "total_pages": 2, "outputs": [pdf]});
    whole.as_object_mut().unwrap().extend(result.as_object().unwrap().clone());
    std::fs::write(home.join("text.glossary.csv"), "source,target,tgt_lng\n").unwrap();
    for (name, content) in files.iter().chain([&("result.json", whole)]) {
        std::fs::write(home.join(name), content.to_string()).unwrap();
    }
    let text = page_text::read(Path::new(TEXT_PDF)).unwrap();
    let options = Options { out: Some(home.clone()), ..options };
    let done = with_tools(&options, |tools| {
        let mut run = Run::new("rebuild", Some(home.clone()));
        change(&mut book::Job::new(tools, &mut run, TEXT_PDF.into(), home, text, "en"))
    });
    (done, place)
}

#[test]
fn a_rebuild_refuses_another_edition_of_the_pdf() {
    for (result, why) in [(json!({"total_pages": 9}), "bản dịch làm từ file 9 trang"), (json!({"source_sha256": "0".repeat(64)}), "khác sha256")] {
        let (error, _place) = change_book(Options::default(), result, &[], |job| job.rebuild().map(drop).unwrap_err());
        assert!(error.to_string().contains(why), "{error:#}");
    }
}

fn memory_of(entries: &[(&str, &str)]) -> Value {
    let items: serde_json::Map<String, Value> = entries.iter().map(|(key, out)| ((*key).to_owned(), json!({"src": key, "out": out}))).collect();
    json!({"version": 1, "model": "openai/stub", "source_lang": "en", "items": items})
}

fn map_of(paragraphs: &[(&str, &str)]) -> Value {
    let record = |(key, drawn): &(&str, &str)| json!({"page": 1, "kind": "body", "source_key": key, "src_raw": key, "dst_raw": drawn});
    json!({"version": 1, "paragraphs": paragraphs.iter().map(record).collect::<Value>()})
}

/// Its paragraph had an edit when it was translated last, and the edit is gone: the memory never got a translation of it.
#[test]
fn an_append_says_before_it_costs_anything_that_a_rebuild_has_to_come_first() {
    let options = || Options { pages: Some("2".into()), ..Options::default() };
    let append = |map: Value| {
        let files = [("translations.json", memory_of(&[("a", "A")])), ("paragraphs.json", map)];
        let (error, place) = change_book(options(), json!({}), &files, |job| job.append(None).map(drop).unwrap_err());
        (format!("{error:#}"), place.path().join("text-vi/last-run.json").exists())
    };
    let (error, started) = append(map_of(&[("a", "A"), ("b", "BẢN SỬA")]));
    assert!(error.contains("1 đoạn đã bỏ chỗ sửa tay") && !started, "{error}");
}

#[test]
fn a_panic_while_pages_are_joined_leaves_a_record() {
    let (error, place) = change_book(Options::default(), json!({}), &[], |job| {
        job.run.result = json!({"status": "ok", "cost_usd": 0.5, "error": null});
        job.noting_failure::<()>(Path::new("work"), |_| panic!("trang lạ")).unwrap_err()
    });
    assert!(error.to_string().contains("trang lạ"), "{error:#}");
    let record: Value = serde_json::from_str(&std::fs::read_to_string(place.path().join("text-vi/last-run.json")).unwrap()).unwrap();
    assert_eq!((&record["status"], &record["cost_usd"]), (&json!("error"), &json!(0.5)));
}

/// BabelDOC has laid out a contents page as prose, and the request for its titles failed.
#[test]
fn prose_does_not_take_the_place_of_a_contents_page() {
    let map = json!({"version": 1, "paragraphs": [{"page": 1, "kind": "toc"}, {"page": 2, "kind": "body"}]});
    let (answers, _place) = change_book(Options::default(), json!({}), &[("paragraphs.json", map)], |job| {
        let part = || Part { home: job.home.clone(), table: PathBuf::new(), is_append: true, new_pages: BTreeSet::new(), is_spliced: true };
        let text = job.text.clone();
        [&[1][..], &[2], &[]].map(|skipped| {
            let work = tempfile::tempdir().unwrap();
            let input =
                Input { pdf: TEXT_PDF.into(), out_dir: work.path().into(), text: text.clone(), selected: None, lang: "en", part: Some(part()) };
            let mut answer = None;
            let steps = |job: Job<'_>| {
                answer = Some(job.ensure_no_prose(skipped).is_ok());
                Ok(())
            };
            run_steps(input, job.tools, job.run, steps).unwrap();
            answer.unwrap()
        })
    });
    assert_eq!(answers, [false, true, true]);
}
