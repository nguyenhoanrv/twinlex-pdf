//! The AI that translates: which providers and models there are, their keys and accounts, and the form that chooses one.

pub mod accounts;
pub mod catalog;
pub mod form;
pub mod sign_in;

use gpui_kit::{App, SharedString};

/// Something that has to be fetched.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Load<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(SharedString),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(value) => Some(value),
            _ => None,
        }
    }
}

/// Makes what every screen that chooses a model shares, after the state of the app.
pub fn init(cx: &mut App) {
    catalog::Catalog::init(cx);
    accounts::Accounts::init(cx);
}
