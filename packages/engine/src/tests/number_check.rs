use super::models::{Script, answers, batch, outputs, single};
use crate::number_check::missing_numbers;
use crate::translator::{Setup, Translator};

const SAME: [(&str, &str, &str); 23] = [
    ("en", "It has 4.5 million rows.", "Có 4,5 triệu dòng."),
    ("en", "It has 4.5 million rows.", "Có 4.500.000 dòng."),
    ("en", "About 1,000 pages.", "Khoảng 1.000 trang."),
    ("en", "About 1,000 pages.", "Khoảng một nghìn (1\u{a0}000) trang."),
    ("en", "A 36M parameter model.", "Mô hình 36 triệu tham số."),
    ("en", "A 36M parameter model.", "Mô hình 36M tham số."),
    ("en", "It costs $1.5 billion.", "Chi phí 1,5 tỷ đô la."),
    ("en", "It is 10m long.", "Nó dài 10M."),
    ("en", "See [1, 2] and [3,4].", "Xem [1, 2] và [3,4]."),
    ("en", "Version 3.1.4 of Figure 2.", "Phiên bản 3.1.4 của Hình 2."),
    ("en", "We run 2 passes in March.", "Chúng tôi chạy hai lượt trong tháng 3."),
    ("en", "In 2 of five cases.", "Trong 2 trên 5 trường hợp."),
    ("en", "The 1990s saw 90.5% growth.", "Thập niên 90 tăng trưởng 90,5%."),
    ("en", "The {v1} of <style id='2'>GPT</style> is 12.", "{v1} của <style id='2'>GPT</style> là 12."),
    ("en", "LAION-5B is large. LAION-5B is public.", "LAION-5B rất lớn và công khai."),
    ("en", "The 4th layer.", "Lớp thứ tư."),
    ("ja", "約2500万枚の画像", "khoảng 25 triệu ảnh"),
    ("ja", "約1億2000万人", "khoảng 120 triệu người"),
    ("ja", "50億枚のLAION-5B", "5 tỷ ảnh của LAION-5B"),
    ("ja", "この10年の発展", "sự phát triển trong thập kỷ qua"),
    ("ja", "約<style id='1'>6 </style>割", "khoảng 60%"),
    ("ja", "令和５年度", "năm tài khóa 2023"),
    ("ja", "第４版の2,3ページ", "bản thứ 4, trang 2,3"),
];

const DIFFERENT: [(&str, &str, &str, &str); 8] = [
    ("en", "It has 4.5 million rows.", "Có 4,5 nghìn dòng.", "4.5 million"),
    ("en", "About 1,000 pages.", "Khoảng 100 trang.", "1,000"),
    ("en", "Accuracy rose to 92.4.", "Độ chính xác tăng lên 94,2.", "92.4"),
    ("en", "Use 12 layers and 12 heads.", "Dùng 12 lớp và nhiều đầu.", "12"),
    ("en", "The GPT-3 model has 3 parts.", "Mô hình GPT-3 có nhiều phần.", "3"),
    ("ja", "約2500万枚", "khoảng 2500 triệu ảnh", "2500万"),
    ("ja", "200万ステップ", "200 nghìn bước", "200万"),
    ("ja", "50億枚のLAION-5B", "50 tỷ ảnh của LAION-5B", "50億"),
];

#[test]
fn the_same_value_written_another_way_is_not_reported() {
    for (lang, source, output) in SAME {
        assert_eq!(missing_numbers(source, output, lang), [""; 0], "{source} -> {output}");
    }
}

#[test]
fn a_changed_or_lost_number_is_reported() {
    for (lang, source, output, missing) in DIFFERENT {
        assert_eq!(missing_numbers(source, output, lang), [missing], "{source} -> {output}");
    }
}

#[test]
fn a_paragraph_with_a_wrong_number_is_translated_once_more() {
    let model = Script::of(&["Có 45 dòng.", "Có 4,5 triệu dòng."]);
    let translator = Translator::new(Setup::new(model.model(), None));
    assert_eq!(translator.answer(&single("It has 4.5 million rows.")).unwrap(), "Có 4,5 triệu dòng.");
    assert!(model.prompts()[1].contains("4.5 million"), "the reminder names the number");
    assert_eq!((translator.stat("number_retries"), translator.stat("number_fixed")), (1, 1));
}

#[test]
fn the_draft_stays_when_the_retry_is_still_wrong() {
    let model = Script::of(&["Có 45 dòng.", "Có 450 dòng."]);
    let translator = Translator::new(Setup::new(model.model(), None));
    assert_eq!(translator.answer(&single("It has 4.5 million rows.")).unwrap(), "Có 45 dòng.");
    assert!(model.calls() == 2 && !translator.stats().contains_key("number_fixed"), "only one more try");
}

#[test]
fn only_the_wrong_paragraphs_of_a_batch_are_sent_again() {
    let model = Script::of(&[&answers(&["Có 3 lớp.", "Có 80 đầu."]), r#"[{"id": 1, "output": "Có 8 đầu."}]"#]);
    let translator = Translator::new(Setup::new(model.model(), None));
    let answer = translator.answer(&batch(&["It has 3 layers.", "It has 8 heads."])).unwrap();
    assert_eq!(outputs(&answer), ["Có 3 lớp.", "Có 8 đầu."]);
    assert!(!model.prompts()[1].contains("3 layers"));
}

#[test]
fn a_placeholder_fix_is_kept_even_if_no_number_is_at_stake() {
    let model = Script::of(&["Có giá trị.", "Có giá trị {v1}."]);
    assert_eq!(Translator::new(Setup::new(model.model(), None)).answer(&single("The value {v1}.")).unwrap(), "Có giá trị {v1}.");
}

#[test]
fn with_the_review_on_numbers_are_left_to_the_reviewer() {
    let model = Script::of(&["Có 45 dòng.", "Có 45 dòng."]);
    let translator = Translator::new(Setup::new(model.model(), Some(model.model())));
    translator.answer(&single("It has 4.5 million rows.")).unwrap();
    assert!(!translator.stats().contains_key("number_retries"));
}
