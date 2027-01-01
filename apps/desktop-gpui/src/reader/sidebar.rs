//! The column of icons beside the pages, and the panel of the one that is open: table of contents, search, pictures of the pages.

use std::cell::Cell;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, FontWeight, Global, HighlightStyle, ObjectFit, RenderImage, Role, ScrollStrategy, SharedString, StyledText, Task,
    UniformListScrollHandle, Window, div, img, px, uniform_list,
};

use super::outline::{self, Outline};
use super::page_cache::{PageCache, Picture, Spot};
use crate::page_set::PageSet;
use crate::ui::{self, Button};
use super::{BAR, MARGIN, Reader, ReaderEvent, Side};
use crate::actions::hint;
use crate::notes::{COLORS, HighlightColor, page_of};
use crate::theme::{MONO, ReaderColors};
use crate::translate::Want;

const RAIL: f32 = 48.0;
const PANEL: f32 = 300.0;
/// In a window up to 1180 px wide.
const PANEL_SMALL: f32 = 248.0;
/// A window up to this wide has no room for the panel beside the pages: it lies over them.
const OVER_PAGES: f32 = 900.0;

/// Memory for the pictures of the pages tab: about a hundred of them.
const PICTURES_BYTES: u64 = 32 * 1024 * 1024;
/// Width of a picture on screen, and in pixels.
const PICTURE_WIDTH: f32 = 112.0;
const PICTURE_PIXELS: f32 = 224.0;
const PICTURE_ROW: f32 = 176.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Outline,
    Find,
    Pages,
    Notes,
    Glossary,
    Report,
    Chat,
}

const TABS: [(Tab, &str, IconName); 7] = [
    (Tab::Outline, "Mục lục", IconName::TextAlignStart),
    (Tab::Find, "Tìm trong tài liệu", IconName::TextSearch),
    (Tab::Pages, "Các trang", IconName::LayoutGrid),
    (Tab::Notes, "Ghi chú", IconName::StickyNote),
    (Tab::Glossary, "Thuật ngữ", IconName::BookA),
    (Tab::Report, "Bản dịch", IconName::ClipboardCheck),
    (Tab::Chat, "Hỏi AI", IconName::MessageCircle),
];

/// The panel stays as it was left when another document opens.
#[derive(Clone, Copy)]
struct Remembered {
    open: bool,
    tab: Tab,
}

impl Global for Remembered {}

pub(super) struct Panel {
    open: bool,
    tab: Tab,
    over_pages: bool,
    width: f32,
    outline: Outline,
    outline_list: UniformListScrollHandle,
    /// The entry the list was last scrolled to.
    outline_at: Option<usize>,
    pictures: PageCache,
    pictures_list: UniformListScrollHandle,
    picture_job: Option<Task<()>>,
    /// Pages whose picture could not be drawn.
    failed: Vec<usize>,
    /// The page the menu was opened on.
    menu_page: std::rc::Rc<Cell<usize>>,
}

impl Panel {
    pub fn new(cx: &mut Context<Reader>) -> Self {
        let Remembered { open, tab } = cx.try_global().copied().unwrap_or(Remembered { open: false, tab: Tab::Outline });
        Self {
            open,
            tab,
            over_pages: false,
            width: PANEL,
            outline: Outline::default(),
            outline_list: UniformListScrollHandle::new(),
            outline_at: None,
            pictures: PageCache::new(PICTURES_BYTES),
            pictures_list: UniformListScrollHandle::new(),
            picture_job: None,
            failed: Vec::new(),
            menu_page: Default::default(),
        }
    }

    /// Where the pages start in a window this wide.
    pub fn place(&mut self, window: f32, cx: &mut Context<Reader>) -> f32 {
        let over_pages = window <= OVER_PAGES;
        if over_pages && !self.over_pages && self.open {
            // It would cover the pages.
            self.open = false;
            cx.notify();
        }
        self.over_pages = over_pages;
        self.width = if window <= 1180.0 { PANEL_SMALL } else { PANEL };
        if self.open && !over_pages { RAIL + self.width + MARGIN } else { RAIL }
    }

    pub fn is_over_pages(&self) -> bool {
        self.open && self.over_pages
    }

    fn set(&mut self, open: bool, tab: Tab, cx: &mut Context<Reader>) {
        (self.open, self.tab, self.outline_at) = (open, tab, None);
        cx.set_global(Remembered { open: open && !self.over_pages, tab });
        cx.notify();
    }

    pub fn open(&mut self, tab: Tab, cx: &mut Context<Reader>) {
        self.set(true, tab, cx);
    }

    pub fn close(&mut self, cx: &mut Context<Reader>) {
        self.set(false, self.tab, cx);
    }

    pub fn toggle(&mut self, cx: &mut Context<Reader>) {
        self.set(!self.open, self.tab, cx);
    }

    /// After going somewhere from a panel that covers the pages.
    pub fn went(&mut self, cx: &mut Context<Reader>) {
        if self.over_pages {
            self.close(cx);
        }
    }

    pub fn tab(&self) -> Option<Tab> {
        self.open.then_some(self.tab)
    }

    pub fn outline(&self) -> &Outline {
        &self.outline
    }

    pub fn set_outline(&mut self, outline: Outline) {
        self.outline = outline;
        self.outline_at = None;
    }

    pub fn forget_pictures(&mut self) {
        self.pictures.clear();
        self.picture_job = None;
        self.failed.clear();
    }

    pub fn take_dropped(&self) -> Vec<Arc<RenderImage>> {
        self.pictures.take_dropped()
    }
}

fn note(text: impl Into<SharedString>, cx: &Context<Reader>) -> impl IntoElement {
    div().px_3().text_sm().text_color(cx.theme().muted_foreground).child(text.into())
}

impl Reader {
    pub fn tab(&self) -> Option<Tab> {
        self.panel.tab()
    }

    pub fn open_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.panel.open(tab, cx);
    }

    pub fn outline(&self) -> &Outline {
        self.panel.outline()
    }

    pub(super) fn sidebar(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rail = v_flex().id("tools").test_support().role(Role::Toolbar).aria_label("Công cụ").w(px(RAIL)).h_full().flex_none().items_center().gap_1().py_2().children(TABS.map(
            |(tab, label, icon)| {
                let tip = if tab == Tab::Find { hint(label, &["⌘", "F"]) } else { label.into() };
                Button::new(label)
                    .ghost()
                    .size(px(36.0))
                    .icon(Icon::new(icon))
                    .accessibility_label(label)
                    .tooltip(tip)
                    .selected(self.panel.tab() == Some(tab))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.panel.tab() == Some(tab) {
                            this.panel.close(cx);
                        } else if tab == Tab::Find {
                            this.open_find(window, cx);
                        } else if tab == Tab::Chat {
                            this.open_chat(None, window, cx);
                        } else {
                            this.panel.open(tab, cx);
                        }
                    }))
            },
        ));
        let panel = self.panel.tab().map(|tab| {
            let (title, content) = match tab {
                Tab::Outline => ("Mục lục", self.outline_tab(cx)),
                Tab::Find => ("Tìm trong tài liệu", self.find_tab(cx)),
                Tab::Pages => ("Các trang", self.pages_tab(cx)),
                Tab::Notes => ("Ghi chú", self.notes_tab(cx)),
                Tab::Glossary => ("Thuật ngữ", self.glossary_tab(cx)),
                Tab::Report => ("Bản dịch", self.report_tab(cx)),
                Tab::Chat => ("Hỏi AI", self.chat_tab(cx)),
            };
            let action = (tab == Tab::Notes).then(|| self.export_button(cx)).flatten();
            let theme = cx.theme();
            v_flex()
                .id("panel").test_support()
                .occlude()
                .w(px(self.panel.width))
                .h_full()
                .pb_2()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .when(self.panel.over_pages, |panel| panel.shadow(ui::floating(cx)))
                .child(
                    h_flex().flex_none().h(px(44.0)).px_3().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).child(title)).children(action),
                )
                .child(content)
        });
        let bottom = if self.narrow { 0.0 } else { MARGIN };
        div().absolute().left_0().top(px(BAR)).bottom(px(bottom)).flex().child(rail).children(panel)
    }

    /// Goes to an entry of the table of contents, or to its heading when it was made from one.
    fn go_to_entry(&mut self, page: usize, paragraph: Option<&str>, cx: &mut Context<Self>) {
        match paragraph.and_then(|id| self.map.get(id)).cloned() {
            Some(paragraph) => {
                self.go_to_page(page, cx);
                for side in Side::BOTH {
                    self.bring_into_view(&paragraph, side, cx);
                }
            }
            None => self.go_to_page(page, cx),
        }
        self.panel.went(cx);
    }

    fn outline_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.panel.outline.entries.is_empty() {
            return v_flex()
                .items_start()
                .gap_3()
                .child(note("Không tìm thấy mục lục hay tiêu đề nào trong tài liệu này.", cx))
                .child(
                    div().px_3().child(
                        Button::new("to-pages")
                            .outline()
                            .small()
                            .icon(Icon::new(IconName::LayoutGrid))
                            .label("Xem các trang")
                            .on_click(cx.listener(|this, _, _, cx| this.panel.open(Tab::Pages, cx))),
                    ),
                )
                .into_any_element();
        }
        let page = self.reading_page(cx);
        let entries = outline::flatten(&self.panel.outline.entries);
        let (count, active) = (entries.len(), outline::active(&entries, page));
        if self.panel.outline_at != active {
            self.panel.outline_at = active;
            if let Some(active) = active {
                self.panel.outline_list.scroll_to_item(active, ScrollStrategy::Center);
            }
        }
        let rows = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| {
            let theme = cx.theme();
            let entries = outline::flatten(&this.panel.outline.entries);
            let rows = range.filter_map(|i| Some((i, *entries.get(i)?)));
            rows.map(|(i, (depth, entry))| {
                let on = Some(i) == active;
                let title = SharedString::from(entry.title.clone());
                let (page, paragraph) = (entry.page, entry.paragraph.clone());
                let full = title.clone();
                div().h(px(32.0)).px_2().child(
                    h_flex()
                        .id(("entry", i)).test_support()
                        .role(Role::TreeItem)
                        .aria_label(title.clone())
                        .aria_selected(on)
                        .h(px(30.0))
                        .pl(px(8.0 + 14.0 * depth.min(8) as f32))
                        .pr_2()
                        .gap_2()
                        .rounded(theme.radius)
                        .text_sm()
                        .text_color(if on { theme.foreground } else { theme.muted_foreground })
                        .when(on, |row| row.bg(theme.popover).font_weight(FontWeight::SEMIBOLD))
                        .when(page.is_none(), |row| row.opacity(0.5))
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .children(page.map(|page| div().flex_none().font_family(MONO).text_xs().child((page + 1).to_string())))
                        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(window, cx))
                        .when_some(page, |row, page| {
                            row.cursor_pointer()
                                .hover(|row| row.bg(theme.sidebar_accent))
                                .on_click(cx.listener(move |this, _, _, cx| this.go_to_entry(page, paragraph.as_deref(), cx)))
                        }),
                )
            })
            .collect::<Vec<_>>()
        });
        let list = &self.panel.outline_list;
        v_flex()
            .flex_1()
            .min_h_0()
            .when(self.panel.outline.generated, |tab| tab.child(div().pb_2().child(note("Tự tạo từ các tiêu đề: tài liệu không có mục lục sẵn.", cx))))
            .child(
                div()
                    .id("outline")
                    .role(Role::Tree)
                    .aria_label("Mục lục")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(uniform_list("outline-rows", count, rows).track_scroll(list).size_full())
                    .child(Scrollbar::vertical(list)),
            )
            .into_any_element()
    }

    fn find_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let find = &self.find;
        let (count, side) = (find.results.len(), find.side());
        let name = |side: Side| side.label().to_lowercase();
        let status: SharedString = match find.active {
            _ if find.query.is_empty() => "Gõ không dấu cũng tìm được chữ có dấu.".into(),
            Some(active) => format!("{} / {count}{}", active + 1, if find.running { "…" } else { "" }).into(),
            None if find.running => "Đang tìm…".into(),
            None => format!("Không thấy “{}” trong {}.", find.query, name(side)).into(),
        };
        let nothing = !find.query.is_empty() && !find.running && count == 0;
        let translated = self.document.is_translated();
        let sides = [Side::Translation, Side::Source];
        let input = ui::input(&find.input, cx).aria_label("Từ cần tìm").prefix(Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground));
        let step = |id: &'static str, label: &'static str, keys: &[&'static str], icon: IconName, forward: bool, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .accessibility_label(label)
                .tooltip(hint(label, keys))
                .disabled(count == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.find_step(forward, cx)))
        };
        let rows = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            let colors = ReaderColors::of(cx);
            let theme = cx.theme();
            let rows = range.filter_map(|i| Some((i, this.find.results.get(i)?)));
            rows.map(|(i, place)| {
                let on = this.find.active == Some(i);
                let text = format!("{}{}{}", place.before, place.text, place.after);
                let matched = place.before.len()..place.before.len() + place.text.len();
                let style = HighlightStyle { background_color: Some(colors.found), color: Some(theme.foreground), ..Default::default() };
                div().h(px(64.0)).px_2().child(
                    v_flex()
                        .id(("found", i)).test_support()
                        .h(px(60.0))
                        .px_2()
                        .py_1()
                        .rounded(theme.radius)
                        .cursor_pointer()
                        .text_color(theme.muted_foreground)
                        .when(on, |row| row.bg(theme.popover).text_color(theme.foreground))
                        .hover(|row| row.bg(theme.sidebar_accent))
                        // 4 + 16 + 2 × 18 + 4 px fill the row: text that is squeezed loses the marks under its last line.
                        .child(div().flex_none().text_xs().line_height(px(16.0)).child(format!("Trang {}", place.page + 1)))
                        .child(div().id("found-words").test_support().flex_none().text_sm().line_height(px(18.0)).line_clamp(2).text_ellipsis().child(StyledText::new(text).with_highlights([(matched, style)])))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show_found(i, cx);
                            this.panel.went(cx);
                        })),
                )
            })
            .collect::<Vec<_>>()
        });
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(div().px_3().child(input))
            .when(translated, |tab| {
                tab.child(
                    div().px_3().child(
                        ui::segmented("find-side", cx)
                            .accessibility_label("Tìm trong")
                            .children(sides.map(|s| ui::segment(s.label(), None, s == side, cx)))
                            .on_click(cx.listener(move |this, checked: &Vec<bool>, _, cx| {
                                if let Some(i) = checked.iter().position(|on| *on) {
                                    this.find_in(sides[i], cx);
                                }
                            })),
                    ),
                )
            })
            .child(
                h_flex()
                    .px_3()
                    .gap_1()
                    .child(div().id("find-status").role(Role::Status).flex_1().min_w_0().text_sm().text_color(cx.theme().muted_foreground).child(status))
                    .child(step("find-previous", "Kết quả trước", &["⇧", "⌘", "G"], IconName::ChevronUp, false, cx))
                    .child(step("find-next", "Kết quả sau", &["⌘", "G"], IconName::ChevronDown, true, cx)),
            )
            .when(nothing && translated, |tab| {
                tab.child(
                    div().px_3().child(
                        Button::new("find-other-side")
                            .outline()
                            .small()
                            .label(format!("Tìm trong {}", name(side.other())))
                            .on_click(cx.listener(move |this, _, _, cx| this.find_in(side.other(), cx))),
                    ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(uniform_list("found-rows", count, rows).track_scroll(&self.find.list).size_full())
                    .child(Scrollbar::vertical(&self.find.list)),
            )
            .into_any_element()
    }

    /// The side the pictures of the pages are of.
    fn pictured_side(&self) -> Side {
        let side = self.solo().unwrap_or(Side::Source);
        if self.document.is_translated() { side } else { Side::Source }
    }

    /// Draws one missing picture among `pages`; the next one after it.
    fn draw_picture(&mut self, side: Side, pages: Range<usize>, cx: &mut Context<Self>) {
        if self.panel.picture_job.is_some() {
            return;
        }
        let Some(document) = self.pane(side).read(cx).document().cloned() else { return };
        let missing = |page: &usize| self.panel.pictures.page(side, *page).is_none() && !self.panel.failed.contains(page);
        let Some(page) = pages.into_iter().find(missing) else { return };
        let Some(info) = document.pages().get(page) else { return };
        // A very long page is as high as three wide ones here.
        let scale = PICTURE_PIXELS / info.size.width.max(info.size.height / 3.0);
        let drawing = cx.background_spawn(async move { document.picture(page, scale, &AtomicBool::new(false)) });
        self.panel.picture_job = Some(cx.spawn(async move |this, cx| {
            let picture = drawing.await;
            let _ = this.update(cx, |this, cx| {
                this.panel.picture_job = None;
                match picture {
                    Ok(Some(image)) => this.panel.pictures.insert(Spot { side, page, tile: None }, Picture { image, scale, version: 0 }),
                    Ok(None) => {}
                    Err(error) => {
                        eprintln!("page {}: cannot draw its picture: {error:#}", page + 1);
                        this.panel.failed.push(page);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn pages_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let side = self.pictured_side();
        let pages = self.pane(side).read(cx).layout().page_count();
        let columns = 2;
        let rows = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| {
            this.draw_picture(side, range.start * columns..(range.end * columns).min(pages), cx);
            let now = this.reading_page(cx);
            range
                .map(|row| {
                    let pages = (row * columns..((row + 1) * columns).min(pages)).map(|page| this.page_picture(side, page, page == now, cx));
                    h_flex().h(px(PICTURE_ROW)).px_2().gap_2().justify_center().children(pages.collect::<Vec<_>>())
                })
                .collect::<Vec<_>>()
        });
        let (menu_page, reader) = (self.panel.menu_page.clone(), cx.weak_entity());
        let translated = if self.document.is_translated() { self.translated_pages(pages).unwrap_or_else(|| PageSet::whole(pages)) } else { PageSet::default() };
        let list = &self.panel.pictures_list;
        div()
            .id("pages-tab")
            .relative()
            .flex_1()
            .min_h_0()
            .child(uniform_list("page-rows", pages.div_ceil(columns), rows).track_scroll(list).size_full())
            .child(Scrollbar::vertical(list))
            .context_menu(move |menu, _, _| {
                let (page, reader) = (menu_page.get(), reader.clone());
                let label = if translated.has(page) { "Dịch lại trang này…" } else { "Dịch trang này…" };
                menu.item(PopupMenuItem::new(label).icon(Icon::new(IconName::Languages)).on_click(move |_, _, cx| {
                    let _ = reader.update(cx, |_, cx| cx.emit(ReaderEvent::Translate(Want::Page(page))));
                }))
            })
            .into_any_element()
    }

    fn page_picture(&self, side: Side, page: usize, now: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = ReaderColors::of(cx);
        let picture = self.panel.pictures.page(side, page);
        let marked = |color: HighlightColor| self.highlights(cx).iter().any(|h| h.color == color && page_of(h) == page);
        let dots = COLORS.into_iter().filter(|color| marked(*color)).map(|color| {
            div().size(px(8.0)).rounded_full().border_1().border_color(colors.paper).bg(colors.highlight(color).opacity(1.0))
        });
        let theme = cx.theme();
        let menu_page = self.panel.menu_page.clone();
        v_flex()
            .id(("page", page)).test_support()
            .role(Role::Button)
            .aria_label(format!("Trang {}", page + 1))
            .items_center()
            .gap_1()
            .p_1()
            .rounded(theme.radius)
            .cursor_pointer()
            .hover(|cell| cell.bg(theme.sidebar_accent))
            .child(
                div()
                    .relative()
                    .w(px(PICTURE_WIDTH))
                    .h(px(PICTURE_WIDTH * 1.29))
                    .overflow_hidden()
                    .bg(colors.paper)
                    .border_2()
                    .border_color(if now { theme.primary } else { theme.border })
                    .children(picture.map(|picture| img(picture.image).size_full().object_fit(ObjectFit::Contain)))
                    .child(div().absolute().bottom(px(3.0)).right(px(3.0)).flex().gap(px(2.0)).children(dots)),
            )
            .child(div().text_xs().text_color(if now { theme.primary } else { theme.muted_foreground }).child((page + 1).to_string()))
            .on_mouse_down(gpui_kit::MouseButton::Right, move |_, _, _| menu_page.set(page))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.go_to_page(page, cx);
                this.panel.went(cx);
            }))
            .into_any_element()
    }
}
