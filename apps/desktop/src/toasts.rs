//! Short messages at the corner of the window.
//!
//! A toast can belong to a scope, the folder of a translation or a job: `close_scope` closes them together, because the Undo of a document that
//! is no longer open must not be pressed. Several deletions in a row share one toast, whose Undo brings all of them back, newest first. An error
//! stays until the user closes it.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::Sizable as _;
use gpui_kit::{App, Global, SharedString, Task, Window};
use crate::ui::Button;

const SHOWN_FOR: Duration = Duration::from_secs(5);

/// Brings something back. Gives false when it could not.
pub type Undo = Rc<dyn Fn(&mut Window, &mut App) -> Task<bool>>;
type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// Marks the notifications made here.
struct Toast;

struct Deletions {
    id: usize,
    noun: SharedString,
    scope: Option<SharedString>,
    undos: Vec<Undo>,
}

#[derive(Default)]
struct Toasts {
    next: usize,
    scopes: HashMap<usize, SharedString>,
    deletions: Option<Deletions>,
}

impl Global for Toasts {}

impl Toasts {
    fn new_id(&mut self) -> usize {
        self.next += 1;
        self.next
    }

    fn forget(&mut self, id: usize) {
        self.scopes.remove(&id);
        if self.deletions.as_ref().is_some_and(|d| d.id == id) {
            self.deletions = None;
        }
    }
}

#[derive(Default)]
pub struct Message {
    text: SharedString,
    title: Option<SharedString>,
    scope: Option<SharedString>,
    error: bool,
    stays: bool,
    /// Also in the notification centre of the system.
    system: bool,
    action: Option<(SharedString, Press)>,
}

impl Message {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn error(text: impl Into<SharedString>) -> Self {
        Self { error: true, ..Self::new(text) }
    }

    /// A line above the text.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn scope(mut self, scope: impl Into<SharedString>) -> Self {
        self.scope = Some(scope.into());
        self
    }

    /// Until the user closes it, as an error does.
    pub fn stays(mut self) -> Self {
        self.stays = true;
        self
    }

    pub fn also_in_system(mut self, system: bool) -> Self {
        self.system = system;
        self
    }

    pub fn action(mut self, label: impl Into<SharedString>, press: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.action = Some((label.into(), Rc::new(press)));
        self
    }

    pub fn undo(self, undo: Undo) -> Self {
        let (text, scope) = (self.text.clone(), self.scope.clone());
        self.action("Hoàn tác", move |window, cx| {
            let undone = undo(window, cx);
            let (text, scope) = (text.clone(), scope.clone());
            window
                .spawn(cx, async move |cx| {
                    if !undone.await {
                        let failed = Message { scope, ..Message::error(format!("Không hoàn tác được: {text}")) };
                        let _ = cx.update(|window, cx| failed.show(window, cx));
                    }
                })
                .detach();
        })
    }

    pub fn show(self, window: &mut Window, cx: &mut App) {
        let id = cx.default_global::<Toasts>().new_id();
        self.show_as(id, window, cx);
    }

    fn show_as(self, id: usize, window: &mut Window, cx: &mut App) {
        if let Some(scope) = self.scope {
            cx.default_global::<Toasts>().scopes.insert(id, scope);
        }
        let mut note = if self.error { Notification::error(self.text) } else { Notification::new().message(self.text) };
        if let Some(title) = self.title {
            note = note.title(title);
        }
        if let Some((label, press)) = self.action {
            note = note.action(move |_, _, cx| {
                let press = press.clone();
                let button = Button::new("toast-action").label(label.clone()).small().on_click(cx.listener(move |note, _, window, cx| {
                    note.dismiss(window, cx);
                    let press = press.clone();
                    window.defer(cx, move |window, cx| press(window, cx));
                }));
                button.into_kit(cx)
            });
        }
        if self.system {
            note = note.in_app_and_system();
        }
        let note = note.id1::<Toast>(id).timeout((!self.error && !self.stays).then_some(SHOWN_FOR)).on_close(move |_, cx| cx.default_global::<Toasts>().forget(id));
        window.push_notification(note, cx);
    }
}

/// "Đã xóa N `noun`" with Undo. Deleting more of the same in the same scope while it still shows counts up in the same toast.
pub fn deleted(noun: impl Into<SharedString>, scope: Option<SharedString>, undo: Undo, window: &mut Window, cx: &mut App) {
    let noun = noun.into();
    let toasts = cx.default_global::<Toasts>();
    let id = match &toasts.deletions {
        Some(d) if d.noun == noun && d.scope == scope => d.id,
        _ => {
            let id = toasts.new_id();
            toasts.deletions = Some(Deletions { id, noun: noun.clone(), scope: scope.clone(), undos: Vec::new() });
            id
        }
    };
    let Some(deletions) = &mut toasts.deletions else { return };
    deletions.undos.push(undo);
    let undos = deletions.undos.clone();
    let message = Message { scope, ..Message::new(format!("Đã xóa {} {noun}", undos.len())) }.undo(Rc::new(move |window, cx| {
        let undos = undos.clone();
        window.spawn(cx, async move |cx| {
            let mut all = true;
            for undo in undos.iter().rev() {
                let Ok(undone) = cx.update(|window, cx| undo(window, cx)) else { return false };
                all &= undone.await;
            }
            all
        })
    }));
    message.show_as(id, window, cx);
}

/// Closes every toast of `scope`.
pub fn close_scope(scope: &str, window: &mut Window, cx: &mut App) {
    let ids: Vec<usize> = cx.default_global::<Toasts>().scopes.iter().filter(|(_, s)| s.as_ref() == scope).map(|(id, _)| *id).collect();
    for id in ids {
        cx.default_global::<Toasts>().forget(id);
        window.remove_notification1::<Toast>(id, cx);
    }
}
