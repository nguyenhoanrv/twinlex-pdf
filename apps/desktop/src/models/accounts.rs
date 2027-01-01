//! The accounts models can be called with (Claude, ChatGPT…): which are signed in, signing in to one at a time, signing out. The app never
//! sees a token.

use desktop_core::accounts::{self, AccountState, FailureCode, SignInEvent, SignInFailure};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Global, SharedString, Task};

use super::Load;
use super::catalog::Catalog;
use crate::inbox::Inbox;
use crate::state::AppState;
use crate::translate::plans::PLANS;

/// A sign-in as its dialog shows it: whatever steps the gateway reports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignIn {
    pub id: String,
    pub label: SharedString,
    /// The page the browser was asked to open.
    pub url: Option<SharedString>,
    pub device: Option<DeviceCode>,
    /// The browser may be unable to come back by itself.
    pub paste_allowed: bool,
    pub progress: Option<SharedString>,
    /// It is over without success.
    pub failure: Option<SignInFailure>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceCode {
    pub code: SharedString,
    pub url: SharedString,
    pub minutes: Option<u32>,
}

/// What came of the last sign-out.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: SharedString,
    pub error: bool,
    /// The words of a link, and where it goes.
    pub link: Option<(&'static str, &'static str)>,
}

pub enum Word {
    Step(SignInEvent),
    End(Result<(), SignInFailure>),
}

pub struct Accounts {
    state: Entity<AppState>,
    list: Load<Vec<AccountState>>,
    signing_out: Option<String>,
    note: Option<Note>,
    sign_in: Option<SignIn>,
    /// The number of the sign-in shown now; words of an earlier one are ignored.
    run: usize,
    running: bool,
    /// The next sign-in waits for this, otherwise it could be the one that gets cancelled.
    cancelling: Task<()>,
    words: Inbox<(usize, Word)>,
    reading: Task<()>,
}

struct GlobalAccounts(Entity<Accounts>);

impl Global for GlobalAccounts {}

impl Accounts {
    pub(super) fn init(cx: &mut App) {
        let state = AppState::global(cx);
        let accounts = cx.new(|cx| {
            let mut words = Inbox::default();
            words.deliver(cx, Self::told);
            Self {
                state,
                list: Load::Idle,
                signing_out: None,
                note: None,
                sign_in: None,
                run: 0,
                running: false,
                cancelling: Task::ready(()),
                words,
                reading: Task::ready(()),
            }
        });
        cx.set_global(GlobalAccounts(accounts));
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalAccounts>().0.clone()
    }

    pub fn list(&self) -> &Load<Vec<AccountState>> {
        &self.list
    }

    pub fn get(&self, id: &str) -> Option<&AccountState> {
        self.list.ready()?.iter().find(|account| account.id == id)
    }

    pub fn signed_in(&self, id: &str) -> bool {
        self.get(id).is_some_and(|account| account.signed_in)
    }

    pub fn signing_out(&self) -> Option<&str> {
        self.signing_out.as_deref()
    }

    pub fn note(&self) -> Option<&Note> {
        self.note.as_ref()
    }

    pub fn sign_in(&self) -> Option<&SignIn> {
        self.sign_in.as_ref()
    }

    /// Reads the accounts when a screen that shows them opens.
    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.note = None;
        self.read(false, cx);
    }

    /// Only the newest reading counts: an older one may still show the account as it was.
    fn read(&mut self, changed: bool, cx: &mut Context<Self>) {
        if self.list.ready().is_none() {
            self.list = Load::Loading;
        }
        let reading = self.state.read(cx).run(accounts::list_accounts());
        self.reading = cx.spawn(async move |this, cx| {
            let list = reading.await;
            let _ = this.update(cx, |this, cx| {
                this.list = match list {
                    Ok(list) => Load::Ready(list),
                    Err(why) => Load::Failed(why.into()),
                };
                if changed {
                    Catalog::global(cx).update(cx, |catalog, cx| catalog.forget_accounts(cx));
                    this.state.update(cx, |state, cx| state.check_model(cx));
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    pub fn start_sign_in(&mut self, id: &str, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.stop(cx);
        self.note = None;
        self.sign_in = Some(SignIn { id: id.into(), label: label.into(), ..Default::default() });
        let (run, id, sender) = (self.run, id.to_owned(), self.words.sender());
        let cancelled = std::mem::replace(&mut self.cancelling, Task::ready(()));
        cx.spawn(async move |this, cx| {
            cancelled.await;
            let _ = this.update(cx, |this, cx| {
                if this.run != run {
                    return;
                }
                this.running = true;
                let state = this.state.read(cx);
                let backend = state.backend().clone();
                state.start(async move {
                    let steps = sender.clone();
                    let end = backend.account_sign_in(id, move |step| drop(steps.send((run, Word::Step(step))))).await;
                    let _ = sender.send((run, Word::End(end)));
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn told(&mut self, (run, word): (usize, Word), cx: &mut Context<Self>) {
        let Some(shown) = self.sign_in.as_mut().filter(|_| run == self.run) else { return };
        match word {
            Word::Step(SignInEvent::AuthUrl { url }) => {
                cx.open_url(&url);
                shown.url = Some(url.into());
            }
            Word::Step(SignInEvent::DeviceCode { user_code, url, expires_in }) => {
                let minutes = expires_in.map(|seconds| (seconds / 60.0).floor().max(1.0) as u32);
                shown.device = Some(DeviceCode { code: user_code.into(), url: url.into(), minutes });
            }
            Word::Step(SignInEvent::PasteAllowed) => shown.paste_allowed = true,
            Word::Step(SignInEvent::Progress { message }) => shown.progress = Some(message.into()),
            Word::End(Err(failure)) if failure.code != FailureCode::Cancelled => {
                self.running = false;
                shown.failure = Some(failure);
            }
            Word::End(end) => {
                self.running = false;
                self.sign_in = None;
                if end.is_ok() {
                    self.read(true, cx);
                }
            }
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn hear(&mut self, cx: &mut Context<Self>) {
        self.words.hear().into_iter().for_each(|word| self.told(word, cx));
    }

    /// Ends the sign-in that is shown.
    pub fn close_sign_in(&mut self, cx: &mut Context<Self>) {
        self.stop(cx);
        self.sign_in = None;
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.run += 1;
        if !std::mem::take(&mut self.running) {
            return;
        }
        let state = self.state.read(cx);
        let backend = state.backend().clone();
        let cancelling = state.run(async move {
            backend.account_cancel_sign_in().await;
            Ok(())
        });
        self.cancelling = cx.spawn(async move |this, cx| {
            let _ = cancelling.await;
            // It may have succeeded just before.
            let _ = this.update(cx, |this, cx| this.read(true, cx));
        });
    }

    /// Passes on the address of the browser's last page.
    pub fn paste(&self, address: &str, cx: &App) -> Result<(), String> {
        self.state.read(cx).backend().account_paste_address(address)
    }

    pub fn sign_out(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(account) = self.get(id).cloned() else { return };
        (self.signing_out, self.note) = (Some(account.id.clone()), None);
        let state = self.state.read(cx);
        let backend = state.backend().clone();
        let signing_out = state.run({
            let id = account.id.clone();
            async move { backend.account_sign_out(id).await }
        });
        cx.spawn(async move |this, cx| {
            let done = signing_out.await;
            let _ = this.update(cx, |this, cx| {
                this.signing_out = None;
                this.note = Some(match done {
                    Ok(()) => {
                        let link = PLANS.iter().find(|(id, _)| *id == "chatgpt" && account.id == *id).and_then(|(_, plan)| plan.usage_url);
                        let whose = if link.is_some() { "ChatGPT" } else { "nhà cung cấp" };
                        let text = format!("Đã đăng xuất {} trên máy này. Muốn gỡ hẳn quyền truy cập, hãy gỡ Twinlex trong phần cài đặt tài khoản của {whose}.", account.label);
                        Note { text: text.into(), error: false, link: link.map(|url| ("Mở cài đặt ChatGPT", url)) }
                    }
                    Err(why) => Note { text: format!("Không đăng xuất được {}: {why}", account.label).into(), error: true, link: None },
                });
                this.read(true, cx);
            });
        })
        .detach();
        cx.notify();
    }
}
