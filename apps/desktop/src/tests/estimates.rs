//! What a translation will take, the pages typed for it, and the language of a document.

use std::collections::BTreeMap;

use desktop_core::sidecar_files::{RunKind, RunRecord, RunStatus};
use serde_json::Value;

use crate::page_set::PageSet;
use crate::translate::estimate::{Amount, Basis, Estimate, wall_seconds};
use crate::translate::page_input;
use crate::translate::source_lang::{Guess, Lang, Scripts, guess, guess_pages};

const M: &str = "openrouter/deepseek/deepseek-chat";

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * b.abs().max(1.0)
}

/// 20,000 characters on 20 pages, reviewed, in `seconds`.
pub fn run(seconds: i64) -> RunRecord {
    let time = |s: i64| chrono::DateTime::from_timestamp(1_795_000_000 + s, 0).unwrap().to_rfc3339();
    let timing = [("ocr_s", None), ("glossary_s", Some(40.0)), ("translate_s", Some(500.0)), ("map_s", Some(20.0))];
    RunRecord {
        source_lang: None,
        run_id: "r".into(),
        kind: RunKind::Translate,
        status: RunStatus::Ok,
        started_at: time(0),
        finished_at: time(seconds),
        model: Some(M.into()),
        review_model: Some(M.into()),
        pages: "1-20".into(),
        page_count: 20,
        chars: 20_000,
        usage: BTreeMap::new(),
        cost_usd: Some(0.6),
        billing: None,
        timing: timing.into_iter().map(|(step, s)| (step.to_owned(), s)).collect(),
        download_s: None,
        reviewed_items: 0,
        changed_items: 0,
    }
}

fn estimate(history: &[RunRecord], model: &str, review: bool, lang: Lang, chars: impl Fn(usize) -> usize) -> Estimate {
    let history: Vec<&RunRecord> = history.iter().collect();
    let basis = Basis { history: &history, model: Some(model), review, lang };
    basis.estimate(&PageSet::whole(10), &PageSet::default(), |page| Some(chars(page))).unwrap()
}

fn reviewed(history: &[RunRecord], chars: impl Fn(usize) -> usize) -> Estimate {
    estimate(history, M, true, Lang::En, chars)
}

#[test]
fn downloads_of_the_first_run_do_not_slow_down_estimates() {
    assert_eq!(wall_seconds(&run(600)), Some(600.0));
    assert_eq!(wall_seconds(&RunRecord { download_s: Some(480.5), ..run(600) }), Some(119.5));
    assert_eq!(wall_seconds(&RunRecord { finished_at: "hỏng".into(), ..run(600) }), None);
}

#[test]
fn text_is_counted_and_pictures_guessed() {
    let some = |spec: &str| PageSet::parse(spec, 20).unwrap();
    assert_eq!(Amount::of(&some("1-3,10"), Lang::En, |_| Some(1000)), Some(Amount { chars: 4000, image_pages: 0 }));
    assert_eq!(Amount::of(&some("1-3"), Lang::En, |page| (page != 1).then_some(1000)), None);
    assert_eq!(Amount::of(&some("1-2"), Lang::En, |page| Some([5000, 3][page])), Some(Amount { chars: 5000 + 3919, image_pages: 1 }));
    assert_eq!(Amount::of(&some("1-2"), Lang::Ja, |_| Some(0)), Some(Amount { chars: 6400, image_pages: 2 }));
}

#[test]
fn price_and_time_are_learned_from_runs_of_the_same_kind() {
    let history = [run(600), RunRecord { chars: 10_000, cost_usd: Some(0.2), ..run(300) }];
    let e = reviewed(&history, |_| 1000);
    assert_eq!((e.pages, e.chars, e.rough, e.image_pages, e.runs), (10, 10_000, false, 0, 2));
    assert!(close(e.usd.unwrap(), 10_000.0 * 0.8 / 30_000.0) && close(e.seconds, 10_000.0 * 900.0 / 30_000.0));

    let others = [
        RunRecord { kind: RunKind::Rebuild, cost_usd: Some(0.001), ..run(600) },
        RunRecord { status: RunStatus::Error, ..run(600) },
        RunRecord { status: RunStatus::Cancelled, ..run(600) },
        RunRecord { model: Some("openai/gpt-4o".into()), cost_usd: Some(9.0), ..run(600) },
        RunRecord { review_model: None, cost_usd: Some(0.3), ..run(600) },
        RunRecord { source_lang: Some("ja".into()), cost_usd: Some(1.2), ..run(600) },
        RunRecord { kind: RunKind::Append, chars: 10_000, cost_usd: Some(0.3), ..run(300) },
    ];
    let e = reviewed(&others, |_| 1000);
    assert_eq!(e.runs, 1);
    assert!(close(e.usd.unwrap(), 0.3));
    assert!(close(estimate(&others, M, false, Lang::En, |_| 1000).usd.unwrap(), 0.15));
    assert!(close(estimate(&others, M, true, Lang::Ja, |_| 1000).usd.unwrap(), 0.6));
}

#[test]
fn steps_are_learned_and_ocr_goes_by_pictures() {
    let timing = |ocr, glossary, translate, map| {
        let steps = [("ocr_s", ocr), ("glossary_s", glossary), ("translate_s", translate), ("map_s", map)];
        RunRecord { timing: steps.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(), ..run(600) }
    };
    let history = [timing(Some(60.0), Some(40.0), Some(500.0), Some(20.0)), timing(None, Some(20.0), Some(300.0), None)];
    let steps = reviewed(&history, |_| 1000).steps.unwrap();
    assert!(close(steps.glossary.unwrap(), 15.0) && close(steps.translate.unwrap(), 200.0) && close(steps.map.unwrap(), 10.0));
    assert_eq!(steps.ocr, None);
    let scanned = reviewed(&history, |page| if page < 4 { 0 } else { 1000 });
    assert_eq!(scanned.image_pages, 4);
    assert!(close(scanned.steps.unwrap().ocr.unwrap(), 12.0));
    assert!(scanned.line().contains("có trang ảnh"));
}

#[test]
fn runs_without_a_price_say_nothing_about_money() {
    let unknown = RunRecord { cost_usd: None, ..run(600) };
    let none = reviewed(std::slice::from_ref(&unknown), |_| 1000);
    assert_eq!((none.usd, none.rough), (None, false));
    assert!(none.line().contains("chưa biết giá"));
    assert!(close(reviewed(&[unknown, RunRecord { chars: 10_000, cost_usd: Some(0.2), ..run(600) }], |_| 1000).usd.unwrap(), 0.2));
}

#[test]
fn without_runs_the_estimate_is_rough() {
    for history in [vec![], vec![RunRecord { model: Some("khac".into()), ..run(1) }], vec![RunRecord { review_model: None, ..run(1) }]] {
        let e = reviewed(&history, |_| 6271);
        assert_eq!((e.rough, e.runs, e.steps), (true, 0, None));
        assert!(close(e.usd.unwrap(), 0.2734) && close(e.seconds, 306.0));
        assert_eq!(e.line(), "10 trang · khoảng 0,27 USD · khoảng 5 phút (ước tính thô, đo từ một bài với model mặc định)");
    }
    let ja = estimate(&[], M, true, Lang::Ja, |_| 3200);
    assert!(close(ja.usd.unwrap(), 0.1536) && close(ja.seconds, 288.0));
    let small = reviewed(&[], |_| 41);
    assert!(small.line().starts_with("10 trang · khoảng dưới 0,01 USD · dưới 2 phút"));
}

#[test]
fn a_plan_is_named_instead_of_a_price() {
    let model = "claude/claude-x";
    let paid = RunRecord { model: Some(model.into()), cost_usd: None, ..run(600) };
    for history in [vec![], vec![paid]] {
        let e = estimate(&history, model, true, Lang::En, |_| 1000);
        assert_eq!((e.usd, e.plan), (None, Some("Claude")));
        assert!(e.line().starts_with("10 trang · dùng gói Claude · "));
    }
}

#[test]
fn pages_from_memory_take_time_but_no_money() {
    let history = [&run(600)];
    let basis = Basis { history: &history, model: Some(M), review: true, lang: Lang::En };
    let count = |_| Some(1000);
    let e = basis.estimate(&PageSet::whole(10), &PageSet::whole(4), count).unwrap();
    assert!(close(e.usd.unwrap(), 0.18) && close(e.seconds, 300.0));
    let whole = basis.estimate(&PageSet::whole(4), &PageSet::whole(4), count).unwrap();
    assert_eq!(whole.usd, Some(0.0));
    assert_eq!(basis.estimate(&PageSet::whole(4), &PageSet::default(), |_| None), None);
}

#[test]
fn pages_typed_by_the_user() {
    let read = |text| page_input::read(text, 26);
    let pages = |spec| Ok(PageSet::parse(spec, 26).unwrap());
    assert_eq!(read("1-3, 7"), pages("1-3,7"));
    assert_eq!(read(" 5 – 9 ,"), pages("5-9"));
    assert_eq!(read("3,1-2"), pages("1-3"));
    assert_eq!(read("   "), Ok(PageSet::default()));
    let hint = "Dùng dấu phẩy hoặc gạch ngang, ví dụ 1-3, 7.";
    for (text, why) in [
        ("40", "Trang 40 vượt quá 26 trang của tài liệu.".into()),
        ("20-40", "Trang 40 vượt quá 26 trang của tài liệu.".into()),
        ("9-3", "Khoảng 9-3 bị ngược. Viết số nhỏ trước, ví dụ 3-9.".into()),
        ("0-2", "Số trang bắt đầu từ 1.".into()),
        ("1;3", format!("“1;3” không phải số trang. {hint}")),
        ("1,,3", format!("“,” không phải số trang. {hint}")),
        ("5-", format!("“5-” không phải số trang. {hint}")),
    ] {
        assert_eq!(read(text), Err(why));
    }
}

#[test]
fn the_language_is_guessed_like_the_core_does() {
    let cases: Value = serde_json::from_str(include_str!("../../../../packages/contracts/fixtures/source-lang-cases.json")).unwrap();
    let cases = cases["cases"].as_array().unwrap();
    for case in cases {
        let found = match guess(Scripts::of(case["text"].as_str().unwrap())) {
            Guess::Lang(lang) => Some(lang.code()),
            _ => None,
        };
        assert_eq!(found, case["expect"].as_str(), "{}", case["name"]);
    }
    let chinese = cases.iter().find(|case| case["name"].as_str().unwrap().starts_with("kanji only")).unwrap();
    assert_eq!(guess(Scripts::of(chinese["text"].as_str().unwrap())), Guess::OtherCjk);
    assert_eq!(Scripts::of("APIの設計ー"), Scripts { kana: 2, kanji: 2, latin: 3 });
    // Pages with a few characters say nothing.
    let ja = Scripts::of(cases[0]["text"].as_str().unwrap());
    assert_eq!(guess_pages([(10, Scripts::default()), (300, ja)]), Guess::Lang(Lang::Ja));
    assert_eq!(guess_pages([(10, ja)]), Guess::Unknown);
    assert_eq!([None, Some("ja"), Some("fr")].map(Lang::of), [Lang::En, Lang::Ja, Lang::En]);
}
