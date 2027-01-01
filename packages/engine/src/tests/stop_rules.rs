use super::models::{Script, answers, batch, error, single};
use crate::translator::{Setup, Translator};

const ONE: &str = "Paragraph one of the text.";
const TWO: &str = "Paragraph two of the text.";

#[test]
fn no_model_is_called_after_an_error_nobody_can_get_past() {
    for code in ["auth", "plan_limit", "billing", "gateway"] {
        let model = Script::new([Err(error("hết", code))]);
        let translator = Translator::new(Setup::new(model.model(), None));
        for number in 0..3 {
            let error = translator.answer(&batch(&[&format!("Paragraph number {number} of the text.")])).unwrap_err();
            assert!(error.stops_run());
        }
        assert_eq!((model.calls(), translator.stop_error().unwrap().message.as_str()), (1, "hết"));
    }
}

#[test]
fn the_review_can_stop_the_run_too() {
    let (draft, review) = (Script::of(&[&answers(&["Đoạn một của bài."])]), Script::new([Err(error("hết hạn mức", "plan_limit"))]));
    let translator = Translator::new(Setup::new(draft.model(), Some(review.model())));
    assert!(translator.answer(&batch(&[ONE])).is_err() && translator.stop_error().is_some());
    assert!(translator.memory().is_empty(), "the draft nobody reviewed is not kept");
}

#[test]
fn an_error_of_one_request_does_not_stop_the_others() {
    let model = Script::new([Err(error("mất mạng", "network")), Ok(answers(&["Đoạn hai."]))]);
    let translator = Translator::new(Setup::new(model.model(), None));
    assert!(translator.answer(&batch(&[ONE])).is_err() && translator.stop_error().is_none());
    assert!(translator.answer(&batch(&[TWO])).is_ok());
}

#[test]
fn a_paragraph_without_an_answer_fails_the_run() {
    for code in ["network", "rate_limit", "internal"] {
        let model = Script::new([Ok(answers(&["Đoạn một."])), Err(error("hỏng", code))]);
        let translator = Translator::new(Setup::new(model.model(), None));
        translator.answer(&batch(&[ONE])).unwrap();
        assert!(translator.failure().is_none());
        translator.answer(&batch(&[TWO])).unwrap_err();
        let failure = translator.failure().unwrap();
        assert_eq!(failure.code.as_deref(), Some(code));
        assert_eq!(failure.message, "1 đoạn chưa dịch được vì request tới nhà cung cấp bị lỗi: hỏng");
    }
}

#[test]
fn a_failure_that_a_later_request_repaired_does_not_count() {
    let model = Script::new([Err(error("mất mạng", "network")), Ok("Đoạn một.".into())]);
    let translator = Translator::new(Setup::new(model.model(), None));
    translator.answer(&batch(&[ONE])).unwrap_err();
    translator.answer(&single(ONE)).unwrap();
    assert!(translator.failure().is_none() && translator.stat("errors") == 1);
}

#[test]
fn refused_content_stays_as_it_is() {
    let refused = || Err(error("flagged", "bad_request"));
    let model = Script::new([Ok(answers(&["Đoạn một."])), refused()]);
    let translator = Translator::new(Setup::new(model.model(), None));
    translator.answer(&batch(&[ONE])).unwrap();
    translator.answer(&batch(&[TWO])).unwrap_err();
    assert!(translator.failure().is_none(), "asking again would end the same way");

    let nothing = Translator::new(Setup::new(Script::new([refused(), refused()]).model(), None));
    nothing.answer(&batch(&[ONE])).unwrap_err();
    nothing.answer(&batch(&[TWO])).unwrap_err();
    assert_eq!(nothing.failure().unwrap().code.as_deref(), Some("bad_request"), "a wrong model name, for example");
}
