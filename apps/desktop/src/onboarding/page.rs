//! The left half of the Welcome screen: a real page, the original and its translation, compared by a bar that moves across it.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Bounds, Context, CursorStyle, Entity, Image, ImageFormat, MouseButton, ObjectFit, Pixels, Point, Subscription, Window, canvas, div, img, px, relative, rgb};

use crate::library::hero::{DONE, QUIET};
use crate::page_pictures::{PagePicture, PagePictures, Shot};
use crate::theme::ReaderColors;
use crate::ui::{self, Button};

static SAMPLE: LazyLock<[Arc<Image>; 2]> = LazyLock::new(|| {
    let image = |bytes: &[u8]| Arc::new(Image::from_bytes(ImageFormat::Webp, bytes.to_vec()));
    [image(include_bytes!("../../assets/welcome/sample-page-src.webp")), image(include_bytes!("../../assets/welcome/sample-page-dst.webp"))]
});

/// Width to height of the page that comes with the app, and of any page until it is drawn.
const RATIO: f32 = 0.773;
const WIDEST: f32 = 720.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// The page that comes with the app, translated already.
    Sample,
    /// The first page of the trial, and its translation once there is one.
    Trial { pdf: String, translation: Option<String> },
}

pub struct ComparedPage {
    shown: Shown,
    /// In percent, while the trial runs.
    progress: Option<f32>,
    /// Where the bar is, in percent of the width: the translation shows right of it.
    slider: Entity<SliderState>,
    at: f32,
    pictures: Entity<PagePictures>,
    /// The page on the screen.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    _subscriptions: [Subscription; 2],
}

impl ComparedPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let slider = cx.new(|_| SliderState::new().min(0.0).max(100.0).default_value(50.0));
        let pictures = cx.new(|_| PagePictures::new(4));
        let subscriptions = [
            cx.subscribe(&slider, |this, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    this.at = value.end();
                    cx.notify();
                }
            }),
            cx.observe(&pictures, |_, _, cx| cx.notify()),
        ];
        Self { shown: Shown::Sample, progress: None, slider, at: 50.0, pictures, bounds: Rc::default(), _subscriptions: subscriptions }
    }

    pub fn show(&mut self, shown: Shown, progress: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        self.progress = progress;
        if self.shown != shown {
            self.shown = shown;
            self.move_to(50.0, window, cx);
        }
        cx.notify();
    }

    pub fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pictures.update(cx, |pictures, cx| pictures.clear(window, cx));
    }

    fn move_to(&mut self, at: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.at = at.clamp(0.0, 100.0);
        self.slider.update(cx, |slider, cx| slider.set_value(self.at, window, cx));
        cx.notify();
    }

    fn follow_pointer(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = self.bounds.get();
        if bounds.size.width > px(0.0) {
            self.move_to((position.x - bounds.left()) / bounds.size.width * 100.0, window, cx);
        }
    }

    fn has_both(&self) -> bool {
        matches!(self.shown, Shown::Sample | Shown::Trial { translation: Some(_), .. })
    }

    fn drawn(&self, file: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<PagePicture> {
        let shot = Shot::page(file, 0, WIDEST);
        self.pictures.update(cx, |pictures, cx| pictures.get(shot, window, cx))
    }
}

impl Render for ComparedPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (images, ratio): ([Option<AnyElement>; 2], f32) = match self.shown.clone() {
            Shown::Sample => (SAMPLE.each_ref().map(|image| Some(img(image.clone()).size_full().object_fit(ObjectFit::Fill).into_any_element())), RATIO),
            Shown::Trial { pdf, translation } => {
                let pages = [Some(pdf), translation].map(|file| file.and_then(|file| self.drawn(&file, window, cx)));
                let ratio = pages[0].as_ref().map_or(RATIO, |page| page.ratio);
                (pages.map(|page| page.map(|page| img(page.image).size_full().object_fit(ObjectFit::Fill).into_any_element())), ratio)
            }
        };
        let [source, translation] = images;
        let colors = ReaderColors::of(cx);
        let theme = cx.theme();
        // As large as the room allows, with the lines above and below it.
        let room = window.viewport_size();
        let half = if f32::from(room.width) <= super::NARROW { f32::from(room.width) } else { f32::from(room.width) * 0.52 };
        let width = (half - 80.0).min(WIDEST).min((f32::from(room.height) - 190.0) * ratio).max(120.0);
        let height = width / ratio;
        let left = self.at / 100.0;
        let side = |label: &'static str, to: f32| {
            Button::new(label).link().text_color(rgb(QUIET)).label(label).on_click(cx.listener(move |this, _, window, cx| this.move_to(to, window, cx)))
        };
        let head = if self.has_both() {
            h_flex().justify_between().child(side("Bản gốc", 100.0)).child(side("Bản dịch", 0.0))
        } else {
            h_flex().h(px(24.0)).text_sm().text_color(rgb(QUIET)).child("Bản gốc")
        };
        let bounds = self.bounds.clone();
        let sheet = div()
            .id("compared-page")
            .relative()
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .bg(colors.paper)
            .shadow(ui::sheet(cx))
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .children(source.map(|image| div().absolute().inset_0().child(image)))
            .when(self.has_both(), |sheet| {
                sheet
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &gpui_kit::MouseDownEvent, window, cx| this.follow_pointer(event.position, window, cx)))
                    .on_mouse_move(cx.listener(|this, event: &gpui_kit::MouseMoveEvent, window, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.follow_pointer(event.position, window, cx);
                        }
                    }))
                    // What is right of the bar: the picture stays where it is, only its frame moves.
                    .child(
                        div().absolute().top_0().bottom_0().right_0().left(relative(left)).overflow_hidden().bg(colors.paper).children(
                            translation.map(|image| div().absolute().top_0().left(px(-left * width)).w(px(width)).h(px(height)).child(image)),
                        ),
                    )
                    .child(div().absolute().top_0().bottom_0().left(px(left * width - 1.0)).w(px(2.0)).bg(theme.primary))
                    .child(
                        div()
                            .absolute()
                            .top(relative(0.5))
                            .left(px(left * width - 17.0))
                            .p_2()
                            .rounded_full()
                            .bg(theme.primary)
                            .text_color(theme.primary_foreground)
                            .child(Icon::new(IconName::ArrowLeftRight).with_size(px(18.0))),
                    )
            })
            .children(self.progress.map(|percent| {
                let done = percent.clamp(0.0, 100.0) / 100.0;
                div().absolute().top_0().left_0().right_0().h(relative(done)).bg(theme.primary.opacity(0.1)).border_b_2().border_color(theme.primary)
            }));
        let slider = self.has_both().then(|| Slider::new(&self.slider).bg(rgb(DONE)).text_color(rgb(0xffffff)).accessibility_label("Kéo để so bản gốc với bản dịch"));
        v_flex().w(px(width)).gap_2().child(head).child(sheet).children(slider)
    }
}
