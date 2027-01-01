//! The controls of the app. Their behaviour is GPUI Kit's; how they look is decided here only, so that every screen looks the same.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{self, spring};
use gpui_kit::component::button::{self, ButtonCustomVariant, ButtonVariants as _, Toggle, ToggleGroup};
use gpui_kit::component::dialog::{Dialog, DialogFooter};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::select::{Select, SelectDelegate, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable, Icon, Selectable, Sizable, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, BoxShadow, ClickEvent, ElementId, Entity, FontWeight, Hsla, Interactivity, Pixels, Role, SharedString, StyleRefinement, Window, div, px, rgba,
};

use crate::theme::{MONO, SERIF};

/// The logo: a page and its translation over it.
pub fn logo(cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let line = |y: f32, width: f32| div().absolute().left(px(13.0)).top(px(y)).w(px(width)).h(px(1.75)).rounded_full().bg(theme.primary_foreground);
    let page = || div().absolute().rounded(px(2.5)).h(px(19.0));
    div()
        .relative()
        .flex_none()
        .size(px(28.0))
        .child(page().left(px(2.0)).top(px(2.0)).w(px(16.0)).border_2().border_color(theme.foreground))
        .child(page().left(px(10.0)).top(px(7.0)).w(px(15.0)).bg(theme.primary))
        .child(line(12.0, 9.0))
        .child(line(16.0, 9.0))
        .child(line(20.0, 6.0))
}

fn color(hex: u32) -> Hsla {
    rgba(hex).into()
}

/// Under a control that lies on the page: the chosen part of a switcher, the current screen.
pub fn raised(cx: &App) -> Vec<BoxShadow> {
    let shade = if cx.theme().is_dark() { 0x00000066 } else { 0x131a2a24 };
    vec![BoxShadow::new(px(0.0), px(1.0), color(shade)).blur_radius(px(2.0))]
}

/// Around a sheet that lies on the window.
pub fn sheet(cx: &App) -> Vec<BoxShadow> {
    let edge = |shade| BoxShadow::new(px(0.0), px(0.0), color(shade)).spread_radius(px(1.0));
    if cx.theme().is_dark() {
        vec![edge(0xdce6ff17), BoxShadow::new(px(0.0), px(12.0), color(0x000000cc)).blur_radius(px(32.0)).spread_radius(px(-12.0))]
    } else {
        vec![
            edge(0x131a2a12),
            BoxShadow::new(px(0.0), px(1.0), color(0x131a2a1f)).blur_radius(px(2.0)),
            BoxShadow::new(px(0.0), px(10.0), color(0x131a2a4d)).blur_radius(px(30.0)).spread_radius(px(-12.0)),
        ]
    }
}

/// Under what floats over the window: cards, dialogs.
pub fn floating(cx: &App) -> Vec<BoxShadow> {
    let (edge, shade, y, blur) = if cx.theme().is_dark() { (0xdce6ff24, 0x000000cc, 20.0, 56.0) } else { (0x131a2a1a, 0x131a2a5c, 18.0, 48.0) };
    vec![
        BoxShadow::new(px(0.0), px(0.0), color(edge)).spread_radius(px(1.0)),
        BoxShadow::new(px(0.0), px(y), color(shade)).blur_radius(px(blur)).spread_radius(px(-8.0)),
    ]
}

fn hairline(cx: &App) -> BoxShadow {
    BoxShadow::new(px(0.0), px(0.0), cx.theme().border).spread_radius(px(1.0)).inset()
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// What a screen is for; one on a screen.
    Primary,
    Outline,
    /// Shows a choice and opens a list to change it, like the fields beside it.
    Field,
    Secondary,
    Ghost,
    /// An item of the navigation column.
    Nav,
    Danger,
    /// Inside a sentence.
    Link,
    /// On a dark picture.
    Hero,
    Branded { ground: Hsla, text: Hsla, hover: Hsla },
}

struct Colors {
    ground: Hsla,
    text: Hsla,
    hover: Hsla,
    hover_text: Hsla,
    shadow: Vec<BoxShadow>,
}

impl Look {
    fn colors(self, selected: bool, open: bool, cx: &App) -> Colors {
        let theme = cx.theme();
        let dark = theme.is_dark();
        let clear = theme.transparent;
        let plain = |ground, text, hover| Colors { ground, text, hover, hover_text: text, shadow: vec![] };
        match self {
            Look::Primary => {
                let (light, shade) = if dark { (0xffffff4d, 0x00000080) } else { (0xffffff3d, 0x131a2a42) };
                let shadow = vec![BoxShadow::new(px(0.0), px(1.0), color(light)).inset(), BoxShadow::new(px(0.0), px(1.0), color(shade)).blur_radius(px(2.0))];
                Colors { shadow, ..plain(theme.primary, theme.primary_foreground, theme.primary_hover) }
            }
            Look::Outline => {
                let ground = if selected || open { theme.muted } else { theme.popover };
                let mut shadow = raised(cx);
                shadow.insert(0, hairline(cx));
                Colors { shadow, ..plain(ground, theme.foreground, theme.muted) }
            }
            Look::Field => plain(theme.popover, theme.foreground, theme.popover),
            Look::Secondary => plain(theme.muted, theme.foreground, theme.muted.blend(theme.foreground.opacity(0.06))),
            Look::Ghost if selected => plain(theme.accent, theme.primary, theme.accent),
            Look::Ghost if open => plain(theme.accent, theme.foreground, theme.accent),
            Look::Ghost => Colors { hover_text: theme.foreground, ..plain(clear, theme.muted_foreground, theme.accent) },
            Look::Nav if selected => Colors { shadow: raised(cx), ..plain(theme.popover, theme.foreground, theme.popover) },
            Look::Nav => plain(clear, theme.foreground, theme.sidebar_accent),
            Look::Danger => plain(theme.danger.opacity(0.1), theme.danger, theme.danger.opacity(0.2)),
            Look::Link => plain(clear, theme.primary, clear),
            Look::Hero => plain(color(0xffffffff), color(0x14203dff), color(0xdce5ffff)),
            Look::Branded { ground, text, hover } => plain(ground, text, hover),
        }
    }
}

/// The measures of a button, in px.
struct Measures {
    height: f32,
    padding: f32,
    gap: f32,
    text: f32,
    icon: f32,
    radius: f32,
}

/// A button. It looks quiet, with a thin line around it, unless told otherwise.
#[derive(IntoElement)]
pub struct Button {
    /// Keeps the style given by the caller until it is drawn.
    base: button::Button,
    look: Look,
    size: Size,
    icon: Option<Icon>,
    label: Option<SharedString>,
    name: Option<SharedString>,
    children: Vec<AnyElement>,
    disabled: bool,
    loading: bool,
    caret: bool,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            base: button::Button::new(id),
            look: Look::Outline,
            size: Size::Medium,
            icon: None,
            label: None,
            name: None,
            children: Vec::new(),
            disabled: false,
            loading: false,
            caret: false,
        }
    }

    fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    pub fn primary(self) -> Self {
        self.look(Look::Primary)
    }

    pub fn outline(self) -> Self {
        self.look(Look::Outline)
    }

    pub fn field(self) -> Self {
        self.look(Look::Field)
    }

    pub fn secondary(self) -> Self {
        self.look(Look::Secondary)
    }

    pub fn ghost(self) -> Self {
        self.look(Look::Ghost)
    }

    pub fn nav(self) -> Self {
        self.look(Look::Nav)
    }

    pub fn danger(self) -> Self {
        self.look(Look::Danger)
    }

    pub fn link(self) -> Self {
        self.look(Look::Link)
    }

    pub fn hero(self) -> Self {
        self.look(Look::Hero)
    }

    /// In the colours of somebody else's brand.
    pub fn branded(self, ground: Hsla, text: Hsla) -> Self {
        self.look(Look::Branded { ground, text, hover: ground.opacity(0.85) })
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// What a screen reader says, when it is not the label.
    pub fn accessibility_label(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.base = self.base.tooltip(tooltip);
        self
    }

    /// Says to a screen reader that it is on or off.
    pub fn toggled(mut self, on: bool) -> Self {
        self.base = self.base.toggled(on).selected(on);
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn dropdown_caret(mut self, caret: bool) -> Self {
        self.caret = caret;
        self
    }

    pub fn on_click(mut self, run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.base = self.base.on_click(run);
        self
    }

    fn measures(&self) -> Measures {
        let alone = self.label.is_none() && self.children.is_empty() && !self.caret;
        let measures = |height, padding, gap, text, icon, radius| Measures { height, padding, gap, text, icon, radius };
        match (self.size, alone) {
            (Size::XSmall, true) => measures(24.0, 0.0, 0.0, 12.0, 12.0, 5.0),
            (Size::XSmall, false) => measures(24.0, 8.0, 4.0, 12.0, 12.0, 5.0),
            (Size::Small, true) => measures(28.0, 0.0, 0.0, 13.0, 16.0, 8.0),
            (Size::Small, false) => measures(32.0, 12.0, 6.0, 13.0, 14.0, 8.0),
            (Size::Large, true) => measures(44.0, 0.0, 0.0, 16.0, 20.0, 8.0),
            (Size::Large, false) => measures(44.0, 24.0, 8.0, 16.0, 17.0, 8.0),
            (_, true) => measures(32.0, 0.0, 0.0, 14.0, 18.0, 8.0),
            (_, false) => measures(36.0, 16.0, 8.0, 14.0, 17.0, 8.0),
        }
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl Disableable for Button {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Sizable for Button {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Selectable for Button {
    fn selected(mut self, selected: bool) -> Self {
        self.base = self.base.selected(selected);
        self
    }

    fn is_selected(&self) -> bool {
        self.base.is_selected()
    }

    fn open(mut self, open: bool) -> Self {
        self.base = self.base.open(open);
        self
    }

    fn is_open(&self) -> bool {
        self.base.is_open()
    }
}

impl DropdownMenu for Button {}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.into_kit(cx)
    }
}

impl Button {
    /// The same button, where the kit takes only its own.
    pub fn into_kit(mut self, cx: &App) -> button::Button {
        let (selected, open) = (self.base.is_selected(), self.base.is_open());
        let measures = self.measures();
        let alone = measures.padding == 0.0;
        let link = self.look == Look::Link;
        let colors = self.look.colors(selected, open, cx);
        let given = std::mem::take(self.base.style());
        let hover_text = given.text.color.unwrap_or(colors.hover_text);
        let pinned = given.position.is_some();
        let variant = ButtonCustomVariant::new(cx).foreground(colors.text).hover(colors.hover).hover_foreground(hover_text).active(colors.hover);
        let height = px(measures.height);
        let mut style = StyleRefinement::default()
            .rounded(px(measures.radius))
            .bg(colors.ground)
            .text_color(colors.text)
            .shadow(colors.shadow)
            .font_weight(FontWeight::MEDIUM);
        style = match (link, alone) {
            (true, _) => style.h_auto().min_h(px(24.0)).px(px(2.0)),
            (false, true) => style.size(height).px_0(),
            (false, false) => style.h(height).px(px(measures.padding)),
        };
        if self.look == Look::Field {
            style = style.px_3().border_1().border_color(cx.theme().input);
        }
        if self.disabled {
            style = style.opacity(0.5);
        }
        *self.base.style() = style.refine_style(&given);
        let accent = (self.look == Look::Nav && selected).then(|| cx.theme().primary);
        let icon = match (self.loading, self.icon) {
            (true, _) => Some(Spinner::new().with_size(px(measures.icon)).into_any_element()),
            (false, icon) => icon.map(|icon| icon.with_size(px(measures.icon)).when_some(accent, |icon, color| icon.text_color(color)).into_any_element()),
        };
        let content = h_flex()
            .size_full()
            .min_w_0()
            .justify_center()
            .gap(px(measures.gap))
            .text_size(px(measures.text))
            .children(icon)
            .children(self.label.clone().map(|label| div().min_w_0().text_ellipsis().child(label)))
            .children(self.children)
            .when(self.caret, |row| {
                row.justify_between().child(Icon::new(IconName::ChevronDown).with_size(px(14.0)).flex_none().text_color(cx.theme().muted_foreground))
            });
        self.base
            .custom(variant)
            .when(link, |button| button.role(Role::Link))
            .when_some(self.name.or(self.label), |button, name| button.accessibility_label(name))
            .disabled(self.disabled)
            .loading(self.loading)
            .when(!(selected || open || link || pinned), |button| button.active(|style| style.top(px(1.0))))
            .child(content)
    }
}

/// One of several, side by side: fill it with [`segment`]s.
pub fn segmented(id: impl Into<ElementId>, cx: &App) -> ToggleGroup {
    let theme = cx.theme();
    ToggleGroup::new(id).single().flex_none().p(px(2.0)).gap(px(2.0)).rounded(px(8.0)).bg(theme.muted).shadow(vec![hairline(cx)])
}

/// A part of [`segmented`], with a small number after its label.
pub fn segment(label: impl Into<SharedString>, count: Option<usize>, chosen: bool, cx: &App) -> Toggle {
    let theme = cx.theme();
    let number = count.map(|count| div().ml_1p5().font_family(MONO).text_size(px(12.0)).text_color(theme.muted_foreground).child(count.to_string()));
    let label = label.into();
    Toggle::new(label.clone())
        .label(label)
        .children(number)
        .checked(chosen)
        .h(px(28.0))
        .px_3()
        .rounded(px(6.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .map(|part| if chosen { part.bg(theme.popover).text_color(theme.foreground).shadow(raised(cx)) } else { part.text_color(theme.muted_foreground) })
}

/// Height of the controls one types or picks in.
pub const FIELD: Pixels = px(36.0);

pub fn input(state: &Entity<InputState>, cx: &App) -> Input {
    Input::new(state).h(FIELD).bg(cx.theme().popover).text_size(px(14.0))
}

pub fn textarea(state: &Entity<TextareaState>, cx: &App) -> Textarea {
    Textarea::new(state).bg(cx.theme().popover).text_size(px(14.0))
}

pub fn select<D: SelectDelegate + 'static>(state: &Entity<SelectState<D>>, cx: &App) -> Select<D> {
    Select::new(state).h(FIELD).bg(cx.theme().popover).text_size(px(14.0)).font_weight(FontWeight::MEDIUM)
}

/// An on/off switch. GPUI Kit paints the knob in one colour; on a dark ground an off switch needs a light knob and an on switch a dark one.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    base: base::Switch,
    checked: bool,
}

pub fn switch(id: impl Into<ElementId>) -> Switch {
    let id = id.into();
    Switch { base: base::Switch::new(id.clone()), id, checked: false }
}

impl Switch {
    pub fn checked(mut self, checked: bool) -> Self {
        (self.base, self.checked) = (self.base.checked(checked), checked);
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.base = self.base.accessibility_label(label);
        self
    }

    pub fn on_change(mut self, change: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.base = self.base.on_change(move |on, _, window, cx| change(&on, window, cx));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let by_keyboard = focus.is_focused(window) && window.last_input_was_keyboard();
        let motion = cx.theme().motion_tokens().spring_move;
        let left = spring((self.id.clone(), "knob"), px(if self.checked { 18.0 } else { 2.0 }), motion, window, cx);
        let theme = cx.theme();
        let knob = match (theme.is_dark(), self.checked) {
            (true, true) => theme.primary_foreground,
            (true, false) => theme.foreground,
            (false, _) => theme.background,
        };
        let ring = BoxShadow::new(px(0.0), px(0.0), theme.ring.opacity(0.5)).spread_radius(px(3.0));
        let track = div()
            .relative()
            .flex_none()
            .w(px(40.0))
            .h(px(24.0))
            .rounded_full()
            .border_1()
            .border_color(if by_keyboard { theme.ring } else { theme.transparent })
            .bg(if self.checked { theme.primary } else { theme.switch })
            .when(by_keyboard, |track| track.shadow(vec![ring]))
            .child(div().absolute().top(px(2.0)).left(left).size(px(18.0)).rounded_full().bg(knob));
        self.base.track_focus(&focus).flex_none().cursor_pointer().child(track)
    }
}

/// How long files may take to be read before the app says what it may be waiting for.
pub const SLOW_READ: Duration = Duration::from_secs(3);

/// Stands where files are being read. Shows nothing at first; when they take long it says why that may be: until macOS is told whether the app
/// may read a folder, opening a file there does not return.
#[derive(IntoElement)]
pub struct SlowRead {
    id: ElementId,
}

impl SlowRead {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into() }
    }
}

impl RenderOnce for SlowRead {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let slow = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            cx.spawn(async move |slow, cx| {
                cx.background_executor().timer(SLOW_READ).await;
                let _ = slow.update(cx, |slow, cx| {
                    *slow = true;
                    cx.notify();
                });
            })
            .detach();
            false
        });
        let why = if cfg!(target_os = "macos") {
            "Đọc file lâu hơn bình thường. Nếu macOS đang hỏi quyền đọc thư mục, hãy bấm Cho phép (Allow)."
        } else {
            "Đọc file lâu hơn bình thường. Có thể ổ đĩa hoặc thư mục mạng đang trả lời chậm."
        };
        let shown = *slow.read(cx);
        div().when(shown, |place| place.child(div().id(self.id).test_support().text_sm().text_color(cx.theme().muted_foreground).child(why)))
    }
}

/// A word or a number on a coloured ground.
pub fn badge(tag: Tag) -> Tag {
    tag.h(px(20.0)).px_2().py_0().flex_none().rounded_full().text_size(px(12.0)).font_weight(FontWeight::MEDIUM).whitespace_nowrap()
}

/// The frame every dialog has, with what it holds. The buttons go in [`footer`].
pub fn dialog(dialog: Dialog, title: impl Into<SharedString>, content: impl IntoElement, cx: &App) -> Dialog {
    let title = title.into();
    titled_dialog(dialog, title.clone(), title, content, cx)
}

/// A dialog whose title is more than words. A screen reader says `name` when the focus gets inside.
pub fn titled_dialog(dialog: Dialog, name: impl Into<SharedString>, title: impl IntoElement + 'static, content: impl IntoElement, cx: &App) -> Dialog {
    let title = div().pr_6().pb_1().font_family(SERIF).text_size(px(20.0)).line_height(px(26.0)).child(title);
    let body = v_flex().id("dialog-body").role(Role::Group).aria_label(name.into()).w_full().pt_1().text_size(px(14.0)).child(content);
    dialog.centered().p_6().bg(cx.theme().popover).border_0().shadow(floating(cx)).title(title).child(body)
}

/// The buttons under a dialog, below a line from side to side.
pub fn footer(cx: &App) -> DialogFooter {
    DialogFooter::new().mx(px(-24.0)).mb(px(-8.0)).px_6().pt_4().gap_2().border_t_1().border_color(cx.theme().border)
}
