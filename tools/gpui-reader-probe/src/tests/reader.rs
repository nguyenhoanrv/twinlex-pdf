//! The window: what the mouse and keys do.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Entity, MouseButton, PinchEvent, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    TouchPhase, Window, WindowBounds, WindowOptions, point, px, size,
};

use super::data::{map_json, record};
use super::pdf::{Files, Page};
use crate::Side;
use crate::highlights::HighlightColor;
use crate::reader::{Files as Paths, Reader, bind_keys};
use crate::theme;

const PAGES: usize = 12;

struct Ui<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    reader: Entity<Reader>,
    _files: Files,
}

/// Three paragraphs on every page: `p<page>-0` at 100 pt, `-1` at 300 pt and `-2` at 700 pt below the top. The translation's pages are
/// shorter, and its paragraphs further down.
fn paragraphs() -> String {
    let b = |top: f32, height: f32| [100.0 / 600.0, (top - 14.0) / height, 500.0 / 600.0, (top + 26.0) / height];
    let records: Vec<_> = (1..=PAGES)
        .flat_map(|page| {
            [(0, 100.0, 120.0), (1, 300.0, 330.0), (2, 700.0, 560.0)]
                .map(|(i, source, translation)| record(&format!("p{page}-{i}"), page, b(source, 800.0), &[b(translation, 600.0)]))
        })
        .collect();
    map_json(&records)
}

fn source_page() -> Page {
    Page::new(&[
        (100, 700, "First paragraph, line one"),
        (100, 680, "and line two"),
        (100, 500, "Second paragraph"),
        (100, 100, "Third paragraph"),
    ])
}

fn translated_page() -> Page {
    Page { size: (600, 600), ..Page::new(&[(100, 480, "Doan mot"), (100, 270, "Doan hai"), (100, 40, "Doan ba")]) }
}

impl<'a> Ui<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        Self::with(cx, vec![source_page(); PAGES], Some(paragraphs()))
    }

    fn with(cx: &'a mut TestAppContext, source: Vec<Page>, map: Option<String>) -> Self {
        let files = Files::new();
        let paths = Paths {
            source: files.pdf("source.pdf", &source),
            translation: files.pdf("translation.pdf", &vec![translated_page(); PAGES]),
            paragraphs: map.map(|map| files.write("paragraphs.json", map)),
        };
        let opened = Rc::new(RefCell::new(None));
        let _opening = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx).unwrap();
            bind_keys(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Default::default(), size: size(px(1200.0), px(844.0)) })),
                ..TitleBar::window_options()
            };
            let opened = opened.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                let reader = cx.new(|cx| {
                    let mut reader = Reader::new(window, cx);
                    reader.set_stats(false, cx);
                    reader.open(paths, cx);
                    reader
                });
                *opened.borrow_mut() = Some(reader.clone());
                reader
            })
        });
        cx.run_until_parked();
        let window = cx.windows()[0];
        let reader = opened.borrow_mut().take().unwrap();
        let mut ui = Self { cx, window, reader, _files: files };
        ui.settle();
        ui
    }

    fn window<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx.update_window(self.window, |_, window, cx| f(window, cx)).unwrap()
    }

    fn update<R>(&mut self, f: impl FnOnce(&mut Reader, &mut Window, &mut Context<Reader>) -> R) -> R {
        let reader = self.reader.clone();
        self.window(|window, cx| reader.update(cx, |reader, cx| f(reader, window, cx)))
    }

    fn read<R>(&mut self, f: impl FnOnce(&Reader, &App) -> R) -> R {
        let reader = self.reader.clone();
        self.window(|_, cx| f(reader.read(cx), cx))
    }

    fn frame(&mut self) {
        self.window(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    fn settle(&mut self) {
        for _ in 0..40 {
            self.frame();
            self.cx.executor().advance_clock(Duration::from_millis(50));
            self.cx.run_until_parked();
        }
        assert!(self.read(|reader, cx| reader.is_drawn(cx)));
        self.frame();
    }

    fn scroll(&mut self) -> [f32; 2] {
        self.read(|reader, cx| Side::BOTH.map(|side| reader.pane(side).read(cx).scroll_top()))
    }

    fn zoom(&mut self) -> [f32; 2] {
        self.read(|reader, cx| Side::BOTH.map(|side| reader.pane(side).read(cx).layout().zoom()))
    }

    fn aligned(&mut self) -> bool {
        let [a, b] = self.read(|reader, cx| {
            Side::BOTH.map(|side| {
                let pane = reader.pane(side).read(cx);
                pane.layout().position(pane.scroll_top())
            })
        });
        a.page == b.page && (a.fraction - b.fraction).abs() < 0.01
    }

    /// A point of a page (PDF points from its top left corner) in the window.
    fn at(&mut self, side: Side, page: usize, x: f32, y: f32) -> Point<Pixels> {
        self.read(|reader, cx| {
            let pane = reader.pane(side).read(cx);
            let size = pane.page_info(page).unwrap().size;
            let (x, y) = (x / size.width, y / size.height);
            let r = pane.on_screen(page, [x, y, x, y]).unwrap();
            point(px(r.left), px(r.top))
        })
    }

    fn move_to(&mut self, at: Point<Pixels>) {
        self.window(|window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() }),
                cx,
            );
        });
        self.frame();
    }

    fn click(&mut self, at: Point<Pixels>) {
        self.move_to(at);
        self.window(|window, cx| {
            window.pointer_down(at, MouseButton::Left, cx);
            window.pointer_up(at, MouseButton::Left, cx);
        });
        self.cx.run_until_parked();
        self.frame();
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.window(|window, cx| window.drag(from, to, cx));
        self.cx.run_until_parked();
        self.frame();
    }

    fn wheel(&mut self, side: Side, dy: f32) {
        // In a corner, where no card is.
        let position = self.read(|reader, cx| reader.pane(side).read(cx).bounds().bottom_left() + point(px(30.0), px(-30.0)));
        self.move_to(position);
        self.window(|window, cx| {
            let event = ScrollEvent { position, delta: ScrollDelta::Pixels(point(px(0.0), px(-dy))), ..Default::default() };
            window.dispatch_event(gpui_kit::PlatformInput::Scroll(event), cx);
            window.render_frame(cx);
        });
    }

    fn press(&mut self, key: &str) {
        self.window(|window, cx| window.press(key, cx));
        self.cx.run_until_parked();
        self.frame();
    }

    fn type_text(&mut self, text: &str) {
        self.window(|window, cx| window.input(text, cx));
        self.frame();
    }

    fn card(&mut self) -> Option<String> {
        self.read(|reader, _| reader.card_paragraph().map(str::to_owned))
    }

    fn linked(&mut self) -> Option<String> {
        self.read(|reader, _| reader.linked().map(str::to_owned))
    }

    fn note(&mut self) -> String {
        self.read(|reader, cx| reader.note().read(cx).value().to_string())
    }

    fn clipboard(&mut self) -> Option<String> {
        self.cx.read_from_clipboard().and_then(|item| item.text())
    }
}

fn main_key(key: &str) -> String {
    format!("{}-{key}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" })
}

#[gpui_kit::test]
fn the_wheel_moves_both_panes_in_one_frame(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    for side in Side::BOTH {
        for _ in 0..5 {
            let before = ui.scroll();
            ui.wheel(side, 233.0);
            let after = ui.scroll();
            assert!((after[side.index()] - before[side.index()] - 233.0).abs() < 1.0, "{before:?} {after:?}");
            assert!(ui.aligned());
            ui.frame();
            ui.frame();
            assert_eq!(ui.scroll(), after);
        }
    }
}

#[gpui_kit::test]
fn with_sync_off_only_the_pane_under_the_pointer_moves(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.press(&main_key("shift-l"));
    assert!(!ui.read(|reader, _| reader.sync_enabled()));
    ui.wheel(Side::Translation, 700.0);
    let [source, translation] = ui.scroll();
    assert_eq!(source, 0.0);
    assert!(translation > 600.0);
    ui.press(&main_key("shift-l"));
    ui.frame();
    assert_eq!(ui.scroll(), [0.0; 2]);
}

#[gpui_kit::test]
fn zoom_keys_keep_the_place_and_both_panes_at_one_scale(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.update(|reader, _, cx| reader.go_to_page(5, cx));
    ui.settle();
    let middle = |ui: &mut Ui| {
        ui.read(|reader, cx| {
            let pane = reader.pane(Side::Source).read(cx);
            let (w, h) = pane.layout().viewport();
            pane.layout().locate(w / 2.0, pane.scroll_top() + h / 2.0)
        })
    };
    let before = middle(&mut ui);
    let fit = ui.zoom();
    for _ in 0..4 {
        ui.press(&main_key("="));
    }
    let after = middle(&mut ui);
    assert_eq!(after.page, before.page);
    assert!((after.y - before.y).abs() < 2.0, "{before:?} {after:?}");
    let [a, b] = ui.zoom();
    assert!((a / fit[0] - 1.1f32.powi(4)).abs() < 0.01);
    assert_eq!(a, b);
    assert!(ui.aligned());
    ui.press(&main_key("0"));
    assert_eq!(ui.zoom(), fit);
    ui.settle();
}

#[gpui_kit::test]
fn a_pinch_keeps_what_is_under_the_pointer(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.update(|reader, _, cx| reader.go_to_page(3, cx));
    ui.settle();
    let at = ui.at(Side::Translation, 3, 250.0, 200.0);
    ui.move_to(at);
    for _ in 0..5 {
        ui.window(|window, cx| {
            let event = PinchEvent { position: at, delta: 0.1, modifiers: Default::default(), phase: TouchPhase::Moved };
            window.dispatch_event(gpui_kit::PlatformInput::Pinch(event), cx);
            window.render_frame(cx);
        });
    }
    let now = ui.at(Side::Translation, 3, 250.0, 200.0);
    assert!((now.y - at.y).abs() < px(2.0) && (now.x - at.x).abs() < px(2.0), "{at:?} {now:?}");
    assert!(ui.aligned());
}

#[gpui_kit::test]
fn a_click_lights_a_paragraph_on_both_sides_and_opens_its_card(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    assert_eq!(ui.card().as_deref(), Some("p1-0"));
    assert_eq!(ui.linked().as_deref(), Some("p1-0"));
    // The same paragraph from the other side.
    ui.press("escape");
    assert_eq!(ui.card(), None);
    let at = ui.at(Side::Translation, 0, 150.0, 330.0);
    ui.click(at);
    assert_eq!(ui.card().as_deref(), Some("p1-1"));
    // Outside every paragraph.
    let at = ui.at(Side::Source, 0, 300.0, 500.0);
    ui.click(at);
    assert_eq!(ui.card(), None);
}

#[gpui_kit::test]
fn a_click_shows_the_counterpart_when_it_is_out_of_view(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.press(&main_key("shift-l"));
    ui.wheel(Side::Translation, 3000.0);
    let source = ui.scroll()[0];
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    ui.frame();
    let (top, bottom) = ui.read(|reader, cx| {
        let pane = reader.pane(Side::Translation).read(cx);
        (pane.bounds().top().as_f32(), pane.bounds().bottom().as_f32())
    });
    let shown = ui.at(Side::Translation, 0, 150.0, 120.0).y.as_f32();
    assert!(shown > top && shown < bottom);
    assert_eq!(ui.scroll()[0], source);
    // Being scrolled by the program does not close the card.
    assert!(ui.card().is_some());
}

#[gpui_kit::test]
fn scrolling_closes_the_card_unless_a_note_is_unsaved(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    ui.wheel(Side::Source, 50.0);
    ui.frame();
    assert_eq!(ui.card(), None);

    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    ui.press("n");
    ui.type_text("chưa lưu");
    ui.wheel(Side::Source, 50.0);
    let elsewhere = ui.at(Side::Source, 0, 300.0, 500.0);
    ui.click(elsewhere);
    assert_eq!(ui.card().as_deref(), Some("p1-0"));
    assert_eq!(ui.note(), "chưa lưu");
}

#[gpui_kit::test]
fn a_note_in_vietnamese_is_saved_on_a_highlight_of_the_paragraph(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    ui.press("n");
    // H, N and the arrows are letters and caret moves in here.
    ui.press("h");
    ui.press("backspace");
    ui.type_text("Đoạn này hay, nhớ đọc lại");
    ui.press("left");
    assert_eq!(ui.scroll(), [0.0; 2]);
    assert!(ui.read(|reader, _| reader.highlights().all().is_empty()));
    ui.press(&main_key("enter"));
    ui.read(|reader, _| {
        let [highlight] = reader.highlights().all() else { panic!("one highlight") };
        assert_eq!(highlight.note, "Đoạn này hay, nhớ đọc lại");
        assert_eq!(highlight.paragraph.as_deref(), Some("p1-0"));
        // Its two lines, not the whole box.
        assert_eq!(highlight.parts[0].1.len(), 2);
    });
    // The note is there again on the next click.
    ui.press("escape");
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    assert_eq!(ui.note(), "Đoạn này hay, nhớ đọc lại");
}

#[gpui_kit::test]
fn a_drag_selects_text_to_copy_and_is_not_a_click(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (from, to) = (ui.at(Side::Source, 0, 99.0, 96.0), ui.at(Side::Source, 0, 400.0, 116.0));
    ui.drag(from, to);
    assert!(ui.read(|reader, _| reader.has_bar()));
    assert_eq!(ui.card(), None);
    // The translation of the paragraph lights up.
    assert_eq!(ui.linked().as_deref(), Some("p1-0"));
    ui.press(&main_key("c"));
    assert_eq!(ui.clipboard().as_deref(), Some("First paragraph, line one\nand line two"));
}

#[gpui_kit::test]
fn a_highlight_keeps_its_text_in_one_line_and_the_card_copies_the_translation(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (from, to) = (ui.at(Side::Source, 0, 99.0, 96.0), ui.at(Side::Source, 0, 400.0, 116.0));
    ui.drag(from, to);
    ui.press("h");
    assert_eq!(ui.read(|reader, _| reader.highlights().all()[0].text.clone()), "First paragraph, line one and line two");
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    ui.window(|window, cx| window.click("card-copy", cx));
    assert_eq!(ui.clipboard().as_deref(), Some("bản dịch của p1-0"));
}

#[gpui_kit::test]
fn a_double_click_selects_a_word(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let at = ui.at(Side::Source, 0, 110.0, 97.0);
    ui.click(at);
    ui.window(|window, cx| {
        for input in [
            gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                click_count: 2,
                ..Default::default()
            }),
            gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                click_count: 2,
                ..Default::default()
            }),
        ] {
            window.dispatch_event(input, cx);
        }
    });
    ui.cx.run_until_parked();
    ui.frame();
    assert!(ui.read(|reader, _| reader.has_bar()));
    ui.press(&main_key("c"));
    assert_eq!(ui.clipboard().as_deref(), Some("First"));
}

#[gpui_kit::test]
fn a_drag_over_nothing_opens_nothing(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.update(|reader, _, cx| reader.set_map(Default::default(), cx));
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    assert!(ui.read(|reader, _| reader.card_paragraph().is_none() && !reader.has_bar()));
}

#[gpui_kit::test]
fn four_colours_and_the_last_one_again_with_a_key(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (from, to) = (ui.at(Side::Source, 0, 99.0, 96.0), ui.at(Side::Source, 0, 180.0, 96.0));
    for color in HighlightColor::ALL {
        ui.drag(from, to);
        ui.window(|window, cx| window.click(("mark", color as usize), cx));
        ui.frame();
        let last = ui.read(|reader, _| reader.highlights().all().last().unwrap().color);
        assert_eq!(last, color);
        assert!(!ui.read(|reader, _| reader.has_bar()));
    }
    ui.drag(from, to);
    ui.press("h");
    ui.read(|reader, _| {
        let all = reader.highlights().all();
        assert_eq!(all.len(), 5);
        assert_eq!(all[4].color, HighlightColor::Green);
        // Exactly the selected text, on the side it is on.
        assert_eq!(all[4].side, Side::Source);
        assert!(all[4].text.starts_with("First"));
    });
}

#[gpui_kit::test]
fn the_card_recolours_and_removes_the_highlight_under_it(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    ui.update(|reader, _, cx| reader.mark(HighlightColor::Blue, cx));
    ui.press("escape");
    ui.click(at);
    ui.window(|window, cx| window.click(("mark", HighlightColor::Red as usize), cx));
    ui.read(|reader, _| {
        let [highlight] = reader.highlights().all() else { panic!("recoloured, not added") };
        assert_eq!(highlight.color, HighlightColor::Red);
    });
    ui.window(|window, cx| window.click("card-unmark", cx));
    assert!(ui.read(|reader, _| reader.highlights().all().is_empty()));
}

#[gpui_kit::test]
fn the_pointer_lights_a_paragraph_and_leaves_an_open_card_alone(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (first, second) = (ui.at(Side::Source, 0, 150.0, 98.0), ui.at(Side::Source, 0, 150.0, 298.0));
    ui.move_to(first);
    assert_eq!(ui.linked().as_deref(), Some("p1-0"));
    assert_eq!(ui.card(), None);
    let nothing = ui.at(Side::Source, 0, 300.0, 500.0);
    ui.move_to(nothing);
    assert_eq!(ui.linked(), None);
    ui.click(second);
    ui.move_to(first);
    assert_eq!(ui.linked().as_deref(), Some("p1-1"));
}

#[gpui_kit::test]
fn paragraphs_of_a_turned_page(cx: &mut TestAppContext) {
    let mut ui = Ui::with(cx, vec![Page { rotate: 90, ..source_page() }; PAGES], Some(paragraphs()));
    // 150 pt from the left and 98 pt from the top of the page before it is turned.
    let at = ui.at(Side::Source, 0, 800.0 - 98.0, 150.0);
    ui.click(at);
    assert_eq!(ui.card().as_deref(), Some("p1-0"));
}

#[gpui_kit::test]
fn the_divider_moves_by_keys_mouse_and_returns_on_a_double_click(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let split = |ui: &mut Ui| ui.read(|reader, _| reader.split());
    assert_eq!(split(&mut ui), 0.5);
    let handle = point(px(600.0), px(500.0));
    ui.click(handle);
    ui.press("left");
    assert!((split(&mut ui) - 0.45).abs() < 1e-4);
    ui.press("right");
    ui.press("right");
    assert!((split(&mut ui) - 0.55).abs() < 1e-4);
    ui.press("home");
    assert_eq!(split(&mut ui), 0.25);
    ui.press("end");
    assert_eq!(split(&mut ui), 0.75);
    ui.press("enter");
    assert_eq!(split(&mut ui), 0.5);

    ui.drag(handle, point(px(420.0), px(500.0)));
    assert!((split(&mut ui) - 0.35).abs() < 0.01, "{}", split(&mut ui));
    ui.drag(point(px(420.0), px(500.0)), point(px(20.0), px(500.0)));
    assert_eq!(split(&mut ui), 0.25);
    let handle = point(px(300.0), px(500.0));
    ui.window(|window, cx| {
        for click_count in 1..=2 {
            let (button, position) = (MouseButton::Left, handle);
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button, position, click_count, ..Default::default() }),
                cx,
            );
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button, position, click_count, ..Default::default() }),
                cx,
            );
        }
    });
    ui.frame();
    assert_eq!(split(&mut ui), 0.5);
}

#[gpui_kit::test]
fn one_side_alone_and_back_to_the_same_split(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.update(|reader, _, cx| reader.set_split(0.4, cx));
    let width = |ui: &mut Ui, side: Side| ui.read(|reader, cx| reader.pane(side).read(cx).bounds().size.width.as_f32());
    ui.press(&main_key("shift-2"));
    assert_eq!(ui.read(|reader, _| reader.solo()), Some(Side::Translation));
    assert_eq!(width(&mut ui, Side::Translation), 1200.0);
    ui.press(&main_key("shift-1"));
    assert_eq!(ui.read(|reader, _| reader.solo()), Some(Side::Source));
    ui.press(&main_key("shift-1"));
    assert_eq!(ui.read(|reader, _| reader.solo()), None);
    assert_eq!(width(&mut ui, Side::Source), 480.0);
    // Esc closes the card first, then the single view.
    ui.press(&main_key("shift-1"));
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    ui.press("escape");
    assert_eq!((ui.card(), ui.read(|reader, _| reader.solo())), (None, Some(Side::Source)));
    ui.press("escape");
    assert_eq!(ui.read(|reader, _| reader.solo()), None);
}

#[gpui_kit::test]
fn keys_turn_the_pages_of_both_panes(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let page = |ui: &mut Ui| ui.read(|reader, cx| Side::BOTH.map(|side| reader.pane(side).read(cx).reading_page()));
    ui.press("right");
    assert_eq!(page(&mut ui), [1, 1]);
    ui.press("space");
    assert_eq!(page(&mut ui), [2, 2]);
    ui.press("left");
    assert_eq!(page(&mut ui), [1, 1]);
}

#[gpui_kit::test]
fn a_file_that_cannot_be_opened_says_so_and_the_other_pane_works(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let bad = ui._files.write("bad.pdf", "not a pdf");
    let (source, translation) = (ui._files.pdf("ok.pdf", &[source_page(), source_page()]), bad);
    ui.update(|reader, _, cx| reader.open(Paths { source, translation, paragraphs: None }, cx));
    ui.frame();
    ui.frame();
    ui.read(|reader, cx| {
        assert!(reader.pane(Side::Translation).read(cx).error().unwrap().contains("bad.pdf"));
        assert_eq!(reader.pane(Side::Source).read(cx).layout().page_count(), 2);
    });
    ui.wheel(Side::Source, 100.0);
    assert!(ui.scroll()[0] > 0.0);
}

#[gpui_kit::test]
fn a_fast_scroll_stays_within_the_page_cache_and_draws_where_it_stops(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    for _ in 0..3 {
        for _ in 0..40 {
            ui.wheel(Side::Source, 700.0);
        }
        for _ in 0..40 {
            ui.wheel(Side::Source, -700.0);
        }
    }
    ui.settle();
    ui.read(|reader, _| assert!(reader.cache().bytes() <= crate::page_cache::LIMIT_BYTES));
}

#[gpui_kit::test]
fn a_highlight_is_exact_on_its_side_and_the_whole_paragraph_faintly_on_the_other(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (from, to) = (ui.at(Side::Source, 0, 99.0, 96.0), ui.at(Side::Source, 0, 180.0, 96.0));
    ui.drag(from, to);
    ui.press("h");
    let nothing = ui.at(Side::Source, 0, 300.0, 500.0);
    ui.move_to(nothing);
    let marks = |ui: &mut Ui| ui.read(|reader, cx| Side::BOTH.map(|side| reader.pane(side).read(cx).marks().to_vec()));
    let [source, translation] = marks(&mut ui);
    assert_eq!((source.len(), translation.len()), (1, 1));
    // One line, not the box of the paragraph.
    assert!(source[0].boxes[0][2] < 0.35);
    assert!((translation[0].boxes[0][2] - 500.0 / 600.0).abs() < 1e-4);
    assert!(translation[0].color.a < source[0].color.a);
    // The same place after a zoom, in the colours of the theme after a change of it.
    ui.press(&main_key("="));
    assert_eq!(marks(&mut ui), [source.clone(), translation.clone()]);
    ui.press(&main_key("shift-d"));
    let [dark, _] = marks(&mut ui);
    assert_eq!(dark[0].boxes, source[0].boxes);
    assert_ne!(dark[0].color, source[0].color);
}

#[gpui_kit::test]
fn an_open_card_leaves_only_its_paragraph_clear(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let spotlight = |ui: &mut Ui| ui.read(|reader, cx| Side::BOTH.map(|side| reader.pane(side).read(cx).spotlight().map(|(page, _)| page)));
    assert_eq!(spotlight(&mut ui), [None, None]);
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    assert_eq!(spotlight(&mut ui), [Some(0), Some(0)]);
    ui.press("escape");
    assert_eq!(spotlight(&mut ui), [None, None]);
}

#[gpui_kit::test]
fn the_old_picture_stays_until_the_new_scale_is_drawn(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let picture = |ui: &mut Ui| ui.read(|reader, _| reader.cache().get(Side::Source, 0).map(|p| p.scale)).unwrap();
    let before = picture(&mut ui);
    ui.press(&main_key("="));
    assert_eq!(picture(&mut ui), before);
    ui.settle();
    assert!((picture(&mut ui) / before - 1.1).abs() < 0.01);
}

#[gpui_kit::test]
fn colours_say_what_they_mean(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (from, to) = (ui.at(Side::Source, 0, 99.0, 96.0), ui.at(Side::Source, 0, 180.0, 96.0));
    ui.drag(from, to);
    ui.window(|window, _| {
        for color in HighlightColor::ALL {
            let label = format!("Highlight {}: {}", color.name(), color.meaning());
            assert_eq!(window.find(("mark", color as usize)).label(), Some(label.as_str()));
        }
    });
    // Copy from the bar takes the selected text.
    ui.window(|window, cx| window.click("bar-copy", cx));
    assert!(ui.clipboard().unwrap().starts_with("First"));
    assert!(!ui.read(|reader, _| reader.has_bar()));
}

#[gpui_kit::test]
fn selecting_on_one_side_drops_the_selection_of_the_other(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (from, to) = (ui.at(Side::Source, 0, 99.0, 96.0), ui.at(Side::Source, 0, 180.0, 96.0));
    ui.drag(from, to);
    let (from, to) = (ui.at(Side::Translation, 0, 99.0, 326.0), ui.at(Side::Translation, 0, 180.0, 326.0));
    ui.drag(from, to);
    ui.read(|reader, cx| {
        assert!(reader.pane(Side::Source).read(cx).selection().is_empty());
        assert_eq!(reader.pane(Side::Translation).read(cx).selection().text, "Doan hai");
    });
}

#[gpui_kit::test]
fn a_pane_is_empty_while_its_file_opens_and_then_shows_it(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (source, translation) = (ui._files.pdf("next.pdf", &vec![source_page(); 3]), ui._files.pdf("next.vi.pdf", &vec![translated_page(); 3]));
    ui.update(|reader, _, cx| {
        reader.open(Paths { source, translation, paragraphs: None }, cx);
        for side in Side::BOTH {
            let pane = reader.pane(side).read(cx);
            assert!(pane.document().is_none() && pane.error().is_none());
        }
    });
    ui.settle();
    assert_eq!(ui.read(|reader, cx| reader.pane(Side::Source).read(cx).layout().page_count()), 3);
}

#[gpui_kit::test]
fn one_side_alone_does_not_light_pairs(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.press(&main_key("shift-1"));
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click(at);
    assert_eq!(ui.card().as_deref(), Some("p1-0"));
    ui.read(|reader, cx| {
        let pane = reader.pane(Side::Source).read(cx);
        assert!(pane.marks().is_empty() && pane.spotlight().is_none());
    });
}
