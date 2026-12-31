//! The panel with the highlights and notes of the document: filtered by colour, a click goes to one, and all of them can go into a PDF.

use std::path::{Path, PathBuf};

use desktop_core::export_notes::ExportReport;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, FontWeight, ListAlignment, ListState, Role, SharedString, Window, div, list, px};

use super::{Reader, Side};
use crate::notes::{COLORS, ColorLabel as _, Highlight, HighlightColor, Status, in_reading_order};
use crate::safe_markdown::safe_markdown;
use crate::state::AppState;
use crate::theme::{ReaderColors, SERIF};

/// Reasons for highlights left out of an exported file that are listed.
const MOST_REASONS: usize = 10;

enum Export {
    Choosing,
    Running,
    Done(ExportReport),
    Failed(SharedString),
}

pub(super) struct NotesTab {
    color: Option<HighlightColor>,
    only_with_note: bool,
    /// What the list shows, in its order.
    shown: Vec<Highlight>,
    list: ListState,
    export: Option<Export>,
    export_side: Side,
}

impl NotesTab {
    pub fn new() -> Self {
        Self {
            color: None,
            only_with_note: false,
            shown: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(400.0)),
            export: None,
            export_side: Side::Source,
        }
    }

    /// Keeps the place in the list when something in it changed.
    fn show(&mut self, highlights: Vec<Highlight>) {
        if self.shown != highlights {
            let top = self.list.logical_scroll_top();
            self.list.splice(0..self.shown.len(), highlights.len());
            self.list.scroll_to(top);
            self.shown = highlights;
        }
    }
}

/// The dot of a colour.
pub fn dot(color: HighlightColor, cx: &App) -> gpui_kit::Div {
    div().flex_none().size(px(8.0)).rounded_full().border_1().border_color(cx.theme().border).bg(ReaderColors::of(cx).highlight(color).opacity(1.0))
}

/// The first words of a highlight on its colour.
pub fn quoted(highlight: &Highlight, lines: usize, cx: &App) -> gpui_kit::Div {
    let text: SharedString = if highlight.text.is_empty() { "(không có chữ)".into() } else { highlight.text.clone().into() };
    let color = ReaderColors::of(cx).highlight(highlight.color);
    div().font_family(SERIF).px_1().rounded(px(2.0)).bg(color).line_clamp(lines).text_ellipsis().child(text)
}

impl Reader {
    pub(super) fn notes_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let say = |text: SharedString| div().px_3().text_sm().text_color(muted).child(text).into_any_element();
        let Some(notes) = self.notes().cloned() else { return say("Dịch tài liệu để đánh dấu và ghi chú.".into()) };
        match notes.read(cx).status() {
            Status::Loading => return say("Đang đọc…".into()),
            Status::Broken(why) => return div().id("notes-broken").test_support().px_3().child(Alert::error("why", why.clone())).into_any_element(),
            Status::Ready => {}
        }
        let all = notes.read(cx).items();
        if all.is_empty() {
            return say("Chưa có đoạn đánh dấu nào. Chọn chữ trên trang rồi chọn một màu.".into());
        }
        let count = |color: HighlightColor| all.iter().filter(|h| h.color == color).count();
        let filters: Vec<(Option<HighlightColor>, String)> = std::iter::once((None, format!("Tất cả · {}", all.len())))
            .chain(COLORS.map(|color| (Some(color), format!("{} · {}", color.meaning(), count(color)))))
            .collect();
        let tab = &self.notes_tab;
        let wanted = |h: &&&Highlight| tab.color.is_none_or(|color| h.color == color) && (!tab.only_with_note || h.note.is_some());
        let shown: Vec<Highlight> = in_reading_order(all).iter().filter(wanted).map(|h| (*h).clone()).collect();
        self.notes_tab.show(shown);
        let (chosen, only_with_note, nothing) = (self.notes_tab.color, self.notes_tab.only_with_note, self.notes_tab.shown.is_empty());
        let filters = filters.into_iter().enumerate().map(|(i, (color, label))| {
            Button::new(("notes-of", i))
                .ghost()
                .xsmall()
                .rounded(px(99.0))
                .selected(chosen == color)
                .accessibility_label(label.clone())
                .child(h_flex().gap_1().children(color.map(|color| dot(color, cx))).child(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.notes_tab.color = color;
                    cx.notify();
                }))
        });
        let filters: Vec<_> = filters.collect();
        let list_state = self.notes_tab.list.clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(self.export_form(cx))
            .child(h_flex().px_3().gap_1().flex_wrap().children(filters))
            .child(
                h_flex().px_3().child(
                    Switch::new("notes-with-note").small().label("Chỉ hiện mục có ghi chú").checked(only_with_note).on_click(cx.listener(|this, on, _, cx| {
                        this.notes_tab.only_with_note = *on;
                        cx.notify();
                    })),
                ),
            )
            .when(nothing, |tab| tab.child(say("Không có mục nào khớp bộ lọc.".into())))
            .child(
                div()
                    .id("notes")
                    .role(Role::List)
                    .aria_label("Đoạn đánh dấu và ghi chú")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list(list_state.clone(), cx.processor(|this, i: usize, _, cx| this.note_row(i, cx))).size_full())
                    .child(Scrollbar::vertical(&list_state)),
            )
            .into_any_element()
    }

    fn note_row(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(h) = self.notes_tab.shown.get(i) else { return div().into_any_element() };
        let theme = cx.theme();
        let (page, id) = (h.page, SharedString::from(h.id.clone()));
        let side = Side::from(h.side).label().to_lowercase();
        let button = |name: &'static str, icon: IconName, label: String, tip: &'static str| {
            Button::new((name, i)).ghost().xsmall().icon(Icon::new(icon)).accessibility_label(label).tooltip(tip)
        };
        let (go, edit, delete) = (id.clone(), id.clone(), id);
        let row = v_flex()
            .id(("note", i))
            .test_support()
            .role(Role::ListItem)
            .gap_2()
            .p_3()
            .rounded(theme.radius)
            .bg(theme.popover)
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child(dot(h.color, cx))
                    .child(h.color.meaning())
                    .when(h.needs_review == Some(true), |line| line.child(Tag::warning().small().child("Đã mở rộng thành cả đoạn"))),
            )
            .child(quoted(h, 3, cx).id(("note-text", i)).test_support().cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                this.go_to_highlight(&go, cx);
                this.panel.went(cx);
            })))
            .children(h.note.clone().map(|note| div().text_sm().child(safe_markdown(("note-body", i), note))))
            .child(
                h_flex()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(div().flex_1().child(format!("Trang {page} · {side}")))
                    .child(
                        button("note-edit", IconName::Pencil, format!("Sửa ghi chú trang {page}"), if h.note.is_some() { "Sửa ghi chú" } else { "Thêm ghi chú" })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.panel.went(cx);
                                this.edit_note_of(&edit, window, cx);
                            })),
                    )
                    .child(
                        button("note-delete", IconName::Trash, format!("Xóa đoạn đánh dấu trang {page}"), "Xóa")
                            .on_click(cx.listener(move |this, _, window, cx| this.unmark(&delete, window, cx))),
                    ),
            );
        div().px_3().pb_2().child(row).into_any_element()
    }

    fn export_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(export) = &self.notes_tab.export else {
            let open = Button::new("export-notes").outline().xsmall().icon(Icon::new(IconName::Download)).label("Xuất PDF");
            let open = open.tooltip("Ghi các đoạn đánh dấu thành chú thích trong một file PDF mới").on_click(cx.listener(|this, _, _, cx| {
                this.notes_tab.export = Some(Export::Choosing);
                cx.notify();
            }));
            return h_flex().px_3().child(open).into_any_element();
        };
        let running = matches!(export, Export::Running);
        let result = match export {
            Export::Failed(why) => Some(Alert::error("export-failed", why.clone()).into_any_element()),
            Export::Done(report) => {
                let skipped = if report.skipped.is_empty() { String::new() } else { format!(", bỏ qua {}", report.skipped.len()) };
                let path = report.out_path.clone();
                Some(
                    v_flex()
                        .id("export-done")
                        .test_support()
                        .role(Role::Status)
                        .items_start()
                        .gap_1()
                        .text_sm()
                        .child(format!("Đã xuất {} chú thích{skipped}.", report.annotations))
                        .children(report.skipped.iter().take(MOST_REASONS).map(|s| div().text_xs().child(format!("• {}", s.reason))))
                        .child(
                            Button::new("open-exported")
                                .outline()
                                .xsmall()
                                .icon(Icon::new(IconName::ExternalLink))
                                .label("Mở file")
                                .on_click(cx.listener(move |this, _, _, cx| this.open_exported(&path, cx))),
                        )
                        .into_any_element(),
                )
            }
            _ => None,
        };
        let theme = cx.theme();
        v_flex()
            .mx_3()
            .p_3()
            .gap_2()
            .rounded(theme.radius)
            .bg(theme.popover)
            .child(
                RadioGroup::horizontal("export-side")
                    .selected_index(Some(self.notes_tab.export_side.index()))
                    .children(Side::BOTH.map(|side| Radio::new(side.label()).label(side.label())))
                    .on_click(cx.listener(|this, side: &usize, _, cx| {
                        this.notes_tab.export_side = Side::BOTH[*side];
                        cx.notify();
                    })),
            )
            .child(div().text_xs().text_color(theme.muted_foreground).child("Đoạn đánh dấu ở bên kia thành chú thích của cả đoạn tương ứng."))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("export-start")
                            .primary()
                            .small()
                            .label(if running { "Đang xuất…" } else { "Chọn nơi lưu…" })
                            .disabled(running)
                            .on_click(cx.listener(|this, _, window, cx| this.pick_export(window, cx))),
                    )
                    .child(Button::new("export-close").outline().small().label("Đóng").on_click(cx.listener(|this, _, _, cx| {
                        this.notes_tab.export = None;
                        cx.notify();
                    }))),
            )
            .children(result)
            .into_any_element()
    }

    fn pick_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = Path::new(&self.document.pdf);
        let side = match self.notes_tab.export_side {
            Side::Source => "ban-goc",
            Side::Translation => "ban-dich",
        };
        let name = format!("{}-ghi-chu-{side}.pdf", path.file_stem().unwrap_or_default().to_string_lossy());
        let picked = cx.prompt_for_new_path(path.parent().unwrap_or(Path::new("")), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Ok(Some(path))) => this.export_to(path, cx),
                Ok(Err(error)) => {
                    this.notes_tab.export = Some(Export::Failed(format!("Không mở được hộp thoại lưu: {error:#}").into()));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    /// Writes a copy of one side with the highlights as annotations.
    fn export_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(translation) = &self.document.translation else { return };
        let side = self.notes_tab.export_side;
        let pdf = match side {
            Side::Source => self.document.pdf.clone(),
            Side::Translation => translation.pdf.to_string_lossy().into_owned(),
        };
        let out_dir = translation.out_dir.clone();
        let state = AppState::global(cx);
        let (backend, core) = (state.read(cx).backend().clone(), state.read(cx).settings().core_path.clone());
        // The core reads `notes.json`, so what was just marked has to be in it.
        let exporting = state.read(cx).run_after_saves(async move {
            backend.export_notes(pdf, out_dir, side.into(), path.to_string_lossy().into_owned(), core).await
        });
        self.notes_tab.export = Some(Export::Running);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let exported = exporting.await;
            let _ = this.update(cx, |this, cx| {
                this.notes_tab.export = Some(match exported {
                    Ok(report) => Export::Done(report),
                    Err(why) => Export::Failed(why.into()),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn open_exported(&mut self, path: &str, cx: &mut Context<Self>) {
        match AppState::global(cx).read(cx).backend().exported_file(path) {
            Ok(path) => cx.open_with_system(&path),
            Err(why) => {
                self.notes_tab.export = Some(Export::Failed(why.into()));
                cx.notify();
            }
        }
    }
}
