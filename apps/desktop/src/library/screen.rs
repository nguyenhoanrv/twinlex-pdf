//! The Library screen: what is being read, and every document on shelves, with a filter, an order and a search.

use std::collections::BTreeSet;
use std::rc::Rc;

use desktop_core::recents::Relink;
use desktop_core::settings::LibrarySort;
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FontWeight, ListAlignment, ListState, MouseButton, PathPromptOptions, Role, SharedString, Subscription, TestSupportExt as _,
    WeakEntity, Window, div, linear_color_stop, linear_gradient, list, px, rgba,
};

use super::Library;
use super::hero::{Hero, ReadOn};
use super::model::{DocView, Filter, SORTS, Status, file_name, reading_now, sort};
use crate::page_pictures::{PagePictures, Shot, page_frame};
use crate::queue::Queue;
use crate::shell::{Room, page_header};
use crate::state::AppState;
use crate::theme::SERIF;
use crate::toasts::Message;
use crate::translate::batch::BatchDoc;
use crate::ui::{self, Button, SlowRead};

/// The widest the content gets, in px.
const WIDEST: f32 = 1360.0;
/// Width to height of the place of a book.
const BOOK: f32 = 1120.0 / 1584.0;
/// The plank the books stand on, and the room over them, in px.
const PLANK: f32 = 8.0;
const OVER: f32 = 12.0;
/// A few screens of covers.
const MOST_COVERS: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub enum LibraryEvent {
    Open { pdf: String },
    Translate { pdf: String },
    TranslateMany(Vec<BatchDoc>),
    PickPdf,
}

/// How the shelves are laid out in a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shelves {
    /// Beside the content.
    margin: f32,
    pub columns: usize,
    pub book: f32,
    gap: f32,
}

impl Shelves {
    pub fn of(window: f32) -> Self {
        let room = Room::of(window);
        let (margin, least, gap) = match room {
            Room::Full => (40.0, 176.0, 44.0),
            Room::Icons => (24.0, 176.0, 44.0),
            Room::Bar => (16.0, 132.0, 24.0),
        };
        let width = room.beside_column(window).min(WIDEST) - 2.0 * margin;
        let columns = (((width + gap) / (least + gap)) as usize).max(1);
        Self { margin, columns, book: ((width + gap) / columns as f32 - gap).floor(), gap }
    }
}

/// What the list shows from its top.
enum Row {
    Hero,
    Tools,
    Shelf(usize),
    Nothing,
}

pub struct LibraryScreen {
    library: Entity<Library>,
    hero: Option<(Entity<Hero>, Subscription)>,
    filter: Filter,
    search: Entity<InputState>,
    /// The documents chosen to be translated together.
    picked: BTreeSet<String>,
    /// The book under the pointer.
    hovered: Option<String>,
    covers: Entity<PagePictures>,
    /// What passes the filter and the search, in order.
    shown: Rc<Vec<DocView>>,
    all: Vec<DocView>,
    list: ListState,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<LibraryEvent> for LibraryScreen {}

impl LibraryScreen {
    pub fn new(filter: Filter, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = Library::global(cx);
        let covers = cx.new(|_| PagePictures::new(MOST_COVERS));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Tìm bài hoặc tác giả"));
        let subscriptions = vec![
            cx.observe(&library, |this, _, cx| this.arrange(cx)),
            cx.observe(&Queue::global(cx), |this, _, cx| this.arrange(cx)),
            cx.observe(&AppState::global(cx), |this, _, cx| this.arrange(cx)),
            // The search looks at the authors too, which come with the covers.
            cx.observe(&covers, |this, _, cx| this.arrange(cx)),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.arrange(cx);
                }
            }),
        ];
        let mut this = Self {
            library,
            hero: None,
            filter,
            search,
            picked: BTreeSet::new(),
            hovered: None,
            covers,
            shown: Rc::default(),
            all: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(600.0)),
            _subscriptions: subscriptions,
        };
        this.arrange(cx);
        this
    }

    pub fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.covers.update(cx, |covers, cx| covers.clear(window, cx));
        if let Some((hero, _)) = self.hero.take() {
            hero.update(cx, |hero, cx| hero.release(window, cx));
        }
    }

    #[cfg(test)]
    pub fn titles(&self) -> Vec<String> {
        self.shown.iter().map(|doc| doc.title.clone()).collect()
    }

    pub fn show(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.arrange(cx);
    }

    fn sort_by(&self, cx: &App) -> LibrarySort {
        AppState::global(cx).read(cx).settings().library_sort
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.all = Library::views(cx);
        let order = self.sort_by(cx);
        sort(&mut self.all, order);
        self.picked.retain(|pdf| self.all.iter().any(|doc| doc.entry.pdf == *pdf));
        let (query, covers) = (self.search.read(cx).value(), self.covers.read(cx));
        let shown = self.all.iter().filter(|doc| doc.matches(self.filter) && doc.found_by(&query, covers.author(&doc.entry.pdf)));
        self.shown = Rc::new(shown.cloned().collect());
        match (reading_now(&self.all).cloned(), &self.hero) {
            (Some(doc), Some((hero, _))) => hero.update(cx, |hero, cx| hero.show(doc, cx)),
            (Some(doc), None) => {
                let hero = cx.new(|cx| Hero::new(doc, cx));
                let read_on = cx.subscribe(&hero, |this, _, ReadOn, cx| {
                    if let Some(doc) = reading_now(&this.all) {
                        cx.emit(LibraryEvent::Open { pdf: doc.entry.pdf.clone() });
                    }
                });
                self.hero = Some((hero, read_on));
            }
            (None, _) => self.hero = None,
        }
        cx.notify();
    }

    fn row(&self, i: usize, columns: usize) -> Option<Row> {
        let i = match (i, &self.hero) {
            (0, Some(_)) => return Some(Row::Hero),
            (i, Some(_)) => i - 1,
            (i, None) => i,
        };
        match i {
            0 => Some(Row::Tools),
            1 if self.shown.is_empty() => Some(Row::Nothing),
            i => ((i - 1) * columns < self.shown.len()).then_some(Row::Shelf(i - 1)),
        }
    }

    fn rows(&self, columns: usize) -> usize {
        usize::from(self.hero.is_some()) + 1 + self.shown.len().div_ceil(columns).max(1)
    }

    /// Takes a document out of the library. Its files stay.
    fn forget(&mut self, doc: &DocView, cx: &mut Context<Self>, window: &mut Window) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let (entry, title, library) = (doc.entry.clone(), doc.title.clone(), self.library.clone());
        let pdf = entry.pdf.clone();
        let removing = state.read(cx).run(async move { backend.remove_recent(pdf).await });
        cx.spawn_in(window, async move |_, cx| {
            let removed = removing.await;
            let _ = cx.update(|window, cx| {
                if let Err(why) = removed {
                    Message::error(why).title(format!("Không bỏ được “{title}” khỏi thư viện")).show(window, cx);
                    return;
                }
                library.update(cx, Library::read);
                let undo = move |_: &mut Window, cx: &mut App| {
                    let state = AppState::global(cx);
                    let (backend, entry, library) = (state.read(cx).backend().clone(), entry.clone(), library.clone());
                    let adding = state.read(cx).run(async move { backend.add_recent(entry).await });
                    cx.spawn(async move |cx| {
                        let added = adding.await.is_ok();
                        library.update(cx, Library::read);
                        added
                    })
                };
                Message::new(format!("Đã bỏ “{title}” khỏi thư viện. File vẫn còn trên máy.")).undo(Rc::new(undo)).show(window, cx);
            });
        })
        .detach();
    }

    /// Asks where the original went.
    fn find_original(&mut self, pdf: String, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Chọn file gốc".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(to) = paths.first().and_then(|path| path.to_str()).map(str::to_owned)
            {
                let _ = this.update_in(cx, |this, window, cx| this.relink(pdf, to, false, window, cx));
            }
        })
        .detach();
    }

    /// Points a document at the new place of its original. Without a translation there the user decides whether that is all right.
    pub fn relink(&mut self, from: String, to: String, untranslated: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let (old, new) = (from.clone(), to.clone());
        let moving = state.read(cx).run(async move { backend.relink_recent(old, new, untranslated).await });
        cx.spawn_in(window, async move |this, cx| {
            let moved = moving.await;
            let _ = this.update_in(cx, |this, window, cx| match moved {
                Ok(Relink::Done) => {
                    this.library.update(cx, Library::read);
                    Message::new(format!("Đã trỏ tới {}.", file_name(&to))).show(window, cx);
                }
                Ok(Relink::NoTranslation) => Self::ask_untranslated(from, to, window, cx),
                Err(why) => Message::error(why).title("Không đổi được chỗ của file gốc").show(window, cx),
            });
        })
        .detach();
    }

    fn ask_untranslated(from: String, to: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (this, from) = (this.clone(), from.clone());
            let why = format!(
                "Cạnh {} không có thư mục bản dịch. Thêm như bài chưa dịch? Trang đang đọc và ngày thêm vẫn được giữ; bản dịch ở chỗ cũ (nếu còn) không bị xóa.",
                file_name(&to)
            );
            let add = Rc::new({
                let to = to.clone();
                move |window: &mut Window, cx: &mut App| {
                    let _ = this.update(cx, |this, cx| this.relink(from.clone(), to.clone(), true, window, cx));
                }
            });
            let press = add.clone();
            let buttons = ui::footer(cx)
                .child(Button::new("cancel-relink").label("Hủy").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(Button::new("relink-anyway").primary().label("Thêm như bài chưa dịch").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    press(window, cx);
                }));
            ui::dialog(dialog, "Không thấy bản dịch cạnh file này", why, cx)
                .overlay_closable(false)
                .on_ok(move |_, window, cx| {
                    add(window, cx);
                    true
                })
                .footer(buttons)
        });
    }

    fn translate_picked(&self, cx: &mut Context<Self>) {
        let skip = |doc: &DocView| match doc.status {
            Status::Done | Status::Partial(_) => Some("Đã dịch. Mở bài để dịch thêm hoặc dịch lại."),
            Status::Waiting | Status::Running => Some("Trong hàng đợi."),
            Status::MissingPdf => Some("Không thấy file gốc."),
            _ => None,
        };
        let docs = self.all.iter().filter(|doc| self.picked.contains(&doc.entry.pdf));
        cx.emit(LibraryEvent::TranslateMany(docs.map(|doc| BatchDoc { pdf: doc.entry.pdf.clone(), title: doc.title.clone(), skip: skip(doc) }).collect()));
    }

    fn tools(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let filters: Vec<_> = Filter::ALL.into_iter().map(|(filter, label)| (filter, label, self.all.iter().filter(|doc| doc.matches(filter)).count())).collect();
        let picker = ui::segmented("library-filter", cx)
            .accessibility_label("Lọc kệ sách")
            .children(filters.iter().map(|(filter, label, count)| ui::segment(*label, Some(*count), *filter == self.filter, cx)))
            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                if let Some(i) = checked.iter().position(|on| *on) {
                    this.show(Filter::ALL[i].0, cx);
                }
            }));
        let now = self.sort_by(cx);
        let label = SORTS.iter().find(|(sort, _)| *sort == now).map_or("", |(_, label)| label);
        let order = Button::new("library-sort").field().w(px(144.0)).label(label).accessibility_label(format!("Sắp xếp kệ sách: {label}")).dropdown_caret(true).dropdown_menu(
            move |menu, _, _| {
                SORTS.into_iter().fold(menu, |menu, (sort, label)| {
                    menu.item(PopupMenuItem::new(label).checked(sort == now).on_click(move |_, _, cx| {
                        AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.library_sort = sort));
                    }))
                })
            },
        );
        let picked = (!self.picked.is_empty()).then(|| {
            h_flex()
                .id("picked")
                .test_support()
                .gap_2()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(format!("Đã chọn {} bài", self.picked.len())))
                .child(Button::new("translate-picked").primary().small().label("Dịch…").on_click(cx.listener(|this, _, _, cx| this.translate_picked(cx))))
                .child(Button::new("unpick").outline().small().label("Bỏ chọn").on_click(cx.listener(|this, _, _, cx| {
                    this.picked.clear();
                    cx.notify();
                })))
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .justify_between()
            .gap_3()
            .pt_8()
            .pb_5()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(div().font_family(SERIF).text_2xl().font_weight(FontWeight::SEMIBOLD).child("Kệ sách"))
                    .children(picked),
            )
            .child(
                h_flex().flex_wrap().gap_2().child(picker).child(order).child(
                    div().w(px(224.0)).when(narrow, |search| search.w_full()).child(
                        ui::input(&self.search, cx)
                            .id("library-search")
                            .cleanable(true)
                            .aria_label("Tìm bài hoặc tác giả")
                            .prefix(Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground)),
                    ),
                ),
            )
            .into_any_element()
    }

    /// What can be done with a document, for its button and the right click.
    fn menu(menu: PopupMenu, doc: &DocView, this: &WeakEntity<Self>) -> PopupMenu {
        let busy = doc.status.is_busy();
        let item = |label: &'static str, run: fn(&mut Self, &DocView, &mut Window, &mut Context<Self>)| {
            let (this, doc) = (this.clone(), doc.clone());
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| run(this, &doc, window, cx));
            })
        };
        let menu = if doc.pdf_exists {
            let menu = menu.item(item("Mở", |_, doc, _, cx| cx.emit(LibraryEvent::Open { pdf: doc.entry.pdf.clone() })));
            menu.when(!busy, |menu| menu.item(item("Dịch…", |_, doc, _, cx| cx.emit(LibraryEvent::Translate { pdf: doc.entry.pdf.clone() }))))
        } else {
            menu.item(item("Tìm lại file gốc…", |this, doc, window, cx| this.find_original(doc.entry.pdf.clone(), window, cx)))
        };
        menu.when(!busy, |menu| menu.separator().item(item("Bỏ khỏi thư viện", |this, doc, window, cx| this.forget(doc, cx, window))))
    }

    fn book(&self, i: usize, doc: &DocView, shelves: Shelves, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pdf = doc.entry.pdf.clone();
        let (width, height) = (shelves.book, shelves.book / BOOK);
        let hovered = self.hovered.as_ref() == Some(&pdf);
        let can_open = doc.pdf_exists;
        let shot = Shot::page(pdf.clone(), 0, width);
        let cover = page_frame(&self.covers, shot.clone(), window, cx).max_h(px(height)).shadow_md();
        let (failed, author) = {
            let covers = self.covers.read(cx);
            (covers.failed(&shot) || !can_open, covers.author(&pdf).map(str::to_owned))
        };
        let cover = cover.when(failed, |cover| {
            let words = div().w_full().line_clamp(4).text_center().font_family(SERIF).text_sm().font_weight(FontWeight::SEMIBOLD).child(doc.title.clone());
            cover.child(v_flex().absolute().inset_0().items_center().gap_2().p_4().text_color(rgba(0x131a2aff)).child(Icon::new(IconName::FileText)).child(words))
        });
        // The first translated page peeks out from behind the cover.
        let peek = (hovered && can_open)
            .then(|| doc.translated_pages().iter().next())
            .flatten()
            .map(|page| div().absolute().left(px(12.0)).bottom(px(4.0)).child(page_frame(&self.covers, Shot::page(doc.translation(), page, width), window, cx).max_h(px(height))));
        let thick = (2.0 + doc.entry.total_pages.unwrap_or(8) as f32 / 8.0).min(9.0);
        let theme = cx.theme();
        let spine = linear_gradient(90.0, linear_color_stop(rgba(0x131a2a33), 0.0), linear_color_stop(rgba(0x131a2a00), 1.0));
        let cover = div()
            .relative()
            .child(cover)
            .child(div().absolute().top_0().bottom_0().left_0().w(px(12.0)).bg(spine))
            .child(div().absolute().top(px(3.0)).bottom_0().left(px(width)).w(px(thick)).rounded_r(px(2.0)).bg(theme.muted).border_1().border_color(theme.border));
        let place = div().relative().w(px(width)).h(px(height)).flex().items_end().children(peek).child(
            div().relative().when(hovered && can_open, |cover| cover.bottom(px(10.0))).when(!can_open, |cover| cover.opacity(0.5)).child(cover),
        );
        let about = author.or_else(|| doc.entry.total_pages.map(|pages| format!("{pages} trang"))).unwrap_or_default();
        let words = v_flex()
            .min_h(px(84.0))
            .pt_4()
            .gap_1()
            .child(div().w_full().line_clamp(2).font_family(SERIF).text_size(px(17.0)).line_height(px(23.0)).font_weight(FontWeight::SEMIBOLD).child(doc.title.clone()))
            .child(div().w_full().truncate().text_sm().text_color(theme.muted_foreground).child(about));
        let ring = theme.ring;
        let open = pdf.clone();
        let face = v_flex()
            .id(("book", i))
            .test_support()
            .role(Role::Button)
            .aria_label(format!("{} {}", if can_open { "Mở" } else { "Không mở được" }, doc.title))
            .w_full()
            .rounded(px(4.0))
            .child(place)
            .child(div().h(px(PLANK)))
            .child(words)
            .when(can_open, |face| {
                face.cursor_pointer()
                    .focusable()
                    .tab_index(0)
                    .focus_visible(move |style| style.border_2().border_color(ring))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(LibraryEvent::Open { pdf: open.clone() })))
            });
        let (menu_doc, this) = (doc.clone(), cx.weak_entity());
        let face = div().id(("book-menu", i)).child(face).context_menu(move |menu, _, _| Self::menu(menu, &menu_doc, &this));
        let actions = (hovered && can_open && !doc.status.is_busy()).then(|| {
            let (read, translate) = (pdf.clone(), pdf.clone());
            let translated = doc.has_translation();
            let label = doc.entry.last_page.map_or("Đọc".into(), |page| format!("Đọc trang {page}"));
            let button = Button::new(("translate-book", i)).small().label(if translated { "Dịch tiếp" } else { "Dịch" });
            let button = if translated { button.outline().bg(cx.theme().popover) } else { button.primary() };
            h_flex()
                // The book under the buttons does not open.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .absolute()
                .left_0()
                .w(px(width))
                .top(px(height - 56.0))
                .justify_center()
                .flex_wrap()
                .gap_1p5()
                .when(translated, |row| {
                    row.child(Button::new(("read-book", i)).primary().small().label(label).on_click(cx.listener(move |_, _, _, cx| cx.emit(LibraryEvent::Open { pdf: read.clone() }))))
                })
                .when(doc.status != Status::Done, |row| row.child(button.on_click(cx.listener(move |_, _, _, cx| cx.emit(LibraryEvent::Translate { pdf: translate.clone() })))))
        });
        let check = (can_open && (hovered || !self.picked.is_empty())).then(|| {
            let pick = pdf.clone();
            let check = Checkbox::new(("pick-book", i)).accessibility_label(format!("Chọn {}", doc.title)).checked(self.picked.contains(&pdf));
            div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).absolute().top_1().left_2().p_1().rounded(px(4.0)).bg(cx.theme().popover).child(check.on_click(cx.listener(move |this, on: &bool, _, cx| {
                if *on { this.picked.insert(pick.clone()) } else { this.picked.remove(&pick) };
                cx.notify();
            })))
        });
        let theme = cx.theme();
        let dot = match &doc.status {
            status if status.is_issue() => theme.danger,
            Status::Running => theme.primary,
            Status::Done | Status::Partial(_) => theme.success,
            _ => theme.muted_foreground.opacity(0.5),
        };
        let (menu_doc, this) = (doc.clone(), cx.weak_entity());
        let foot = h_flex()
            .gap_2()
            .child(div().flex_none().size(px(8.0)).rounded_full().bg(dot))
            .child(div().id(("book-status", i)).test_support().role(Role::Status).aria_label(doc.status.label()).flex_1().min_w_0().truncate().text_sm().child(doc.status.label()))
            .child(
                Button::new(("book-actions", i))
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::EllipsisVertical))
                    .accessibility_label(format!("Thao tác với {}", doc.title))
                    .dropdown_menu(move |menu, _, _| Self::menu(menu, &menu_doc, &this)),
            );
        v_flex()
            .id(("book-slot", i))
            .test_support()
            .relative()
            .flex_none()
            .w(px(width))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                if *inside {
                    this.hovered = Some(pdf.clone());
                } else if this.hovered.as_ref() == Some(&pdf) {
                    this.hovered = None;
                }
                cx.notify();
            }))
            .child(face)
            .child(foot)
            .children(actions)
            .children(check)
            .into_any_element()
    }

    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.search.read(cx).value();
        let why = match query.trim() {
            "" => "Không có bài nào ở trạng thái này.".into(),
            query => format!("Không thấy bài nào có “{query}”."),
        };
        let all = Button::new("show-all").outline().label("Xem tất cả").on_click(cx.listener(|this, _, window, cx| {
            this.search.update(cx, |search, cx| search.set_value("", window, cx));
            this.show(Filter::All, cx);
        }));
        empty("library-no-match", "Không có bài nào khớp", why.into(), all, cx).py(px(64.0)).into_any_element()
    }

    fn list_row(&self, i: usize, shelves: Shelves, narrow: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let content = match self.row(i, shelves.columns) {
            Some(Row::Hero) => div().pt(px(shelves.margin.min(32.0))).children(self.hero.as_ref().map(|(hero, _)| hero.clone())).into_any_element(),
            Some(Row::Tools) => self.tools(narrow, cx),
            Some(Row::Shelf(shelf)) => {
                let (shown, first) = (self.shown.clone(), shelf * shelves.columns);
                let books = shown.iter().enumerate().skip(first).take(shelves.columns).map(|(i, doc)| self.book(i, doc, shelves, window, cx));
                let books: Vec<_> = books.collect();
                let quiet = cx.theme().muted_foreground;
                let plank = linear_gradient(180.0, linear_color_stop(quiet.opacity(0.15), 0.0), linear_color_stop(quiet.opacity(0.4), 1.0));
                let plank = div().absolute().left_0().right_0().top(px(OVER + shelves.book / BOOK)).h(px(PLANK)).rounded(px(1.0)).bg(plank);
                h_flex().relative().items_start().gap(px(shelves.gap)).pt(px(OVER)).pb(px(24.0)).child(plank).children(books).into_any_element()
            }
            Some(Row::Nothing) => self.nothing(cx),
            None => div().into_any_element(),
        };
        div().w_full().flex().justify_center().child(div().w_full().max_w(px(WIDEST)).px(px(shelves.margin)).child(content)).into_any_element()
    }
}

/// Says that there is nothing here, why, and what to do.
pub fn empty(id: &'static str, title: &'static str, why: SharedString, action: Button, cx: &App) -> impl IntoElement + Styled + use<> {
    v_flex()
        .id(id)
        .test_support()
        .flex_none()
        .items_center()
        .gap_2()
        .pt(px(64.0))
        .child(div().font_family(SERIF).font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().max_w(px(384.0)).pb_2().text_center().text_color(cx.theme().muted_foreground).child(why))
        .child(action)
}

impl Render for LibraryScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width.as_f32();
        let (shelves, narrow) = (Shelves::of(width), Room::of(width) == Room::Bar);
        let page = v_flex().id("library").size_full();
        let library = self.library.read(cx);
        if self.all.is_empty() {
            let page = page.child(page_header("Thư viện", window));
            if let Some(why) = library.failed().cloned() {
                let again = Button::new("read-again").outline().label("Đọc lại").on_click(cx.listener(|this, _, _, cx| this.library.update(cx, Library::read)));
                return page.child(empty("library-failed", "Không đọc được thư viện", why, again, cx));
            }
            if !library.is_read() {
                let place = || Skeleton::new().w(px(shelves.book)).h(px(shelves.book / BOOK));
                let places = h_flex().gap(px(shelves.gap)).px(px(shelves.margin)).children((0..shelves.columns).map(|_| place()));
                return page.child(places).child(div().px(px(shelves.margin)).pt_6().child(SlowRead::new("library-slow")));
            }
            let why = "Kéo thả PDF vào cửa sổ hoặc bấm Mở PDF. Thả nhiều file thì chúng được thêm vào Thư viện; mỗi bài được dịch qua hộp thoại Dịch.";
            let open = Button::new("library-open").primary().icon(Icon::new(IconName::Plus)).label("Mở PDF").on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::PickPdf)));
            return page.child(empty("library-empty", "Thư viện còn trống", why.into(), open, cx));
        }
        let rows = self.rows(shelves.columns);
        if self.list.item_count() != rows {
            let top = self.list.logical_scroll_top();
            self.list.splice(0..self.list.item_count(), rows);
            self.list.scroll_to(top);
        }
        let rows = self.list.clone();
        page.child(
            div()
                .id("shelves")
                .role(Role::List)
                .aria_label("Tài liệu")
                .relative()
                .flex_1()
                .min_h_0()
                .child(list(rows.clone(), cx.processor(move |this, i: usize, window, cx| this.list_row(i, shelves, narrow, window, cx))).size_full())
                .child(Scrollbar::vertical(&rows)),
        )
    }
}
