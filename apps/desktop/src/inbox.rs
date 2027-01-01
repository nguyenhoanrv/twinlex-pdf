//! What the backend's threads send to one entity while they work.

use gpui_kit::Context;
use tokio::sync::mpsc;

pub struct Inbox<T> {
    sender: mpsc::UnboundedSender<T>,
    /// Gone to the task that delivers, except in tests.
    receiver: Option<mpsc::UnboundedReceiver<T>>,
}

impl<T> Default for Inbox<T> {
    fn default() -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        Self { sender, receiver: Some(receiver) }
    }
}

impl<T: 'static> Inbox<T> {
    pub fn sender(&self) -> mpsc::UnboundedSender<T> {
        self.sender.clone()
    }

    /// Gives everything that comes to `take`, for as long as the entity lives. What came together is taken together.
    ///
    /// Tests ask for it with `hear`: their scheduler does not accept being woken by another thread.
    pub fn deliver<E: 'static>(&mut self, cx: &mut Context<E>, take: fn(&mut E, T, &mut Context<E>)) {
        if cfg!(test) {
            return;
        }
        let Some(mut receiver) = self.receiver.take() else { return };
        cx.spawn(async move |this, cx| {
            while let Some(first) = receiver.recv().await {
                let mut all = vec![first];
                while let Ok(next) = receiver.try_recv() {
                    all.push(next);
                }
                if this.update(cx, |this, cx| all.into_iter().for_each(|one| take(this, one, cx))).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    #[cfg(test)]
    pub fn hear(&mut self) -> Vec<T> {
        let mut all = Vec::new();
        while let Some(one) = self.receiver.as_mut().and_then(|receiver| receiver.try_recv().ok()) {
            all.push(one);
        }
        all
    }
}
