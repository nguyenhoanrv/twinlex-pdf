//! Pictures of the part of a page a highlight is on, drawn one after another as they come into view.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

use desktop_core::contracts::notes::Highlight;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, RenderImage, Task, Window};

use super::Notebook;
use crate::notes::{boxes_of, page_of};
use crate::reader::document::Document;
use crate::reader::geometry::{PageBox, union};

/// On screen, in px.
pub const CLIP_WIDTH: f32 = 340.0;

/// Shown around the highlight, in shares of the page.
const AROUND: f32 = 0.012;

/// Most pictures kept, a few screens of them.
const MOST: usize = 60;

#[derive(Clone)]
pub struct Clip {
    pub image: Arc<RenderImage>,
    /// Width to height.
    pub ratio: f32,
}

#[derive(Default)]
pub struct Clips {
    /// By highlight, the oldest first. `None` when there is nothing to show.
    drawn: VecDeque<(String, Option<Clip>)>,
    dropped: Vec<Clip>,
    drawing: Option<Task<()>>,
    /// The file last drawn from: the next highlight is most likely in it too.
    open: Option<(String, Document)>,
}

/// The part of the page around the boxes of a highlight.
pub fn around(boxes: &[PageBox]) -> Option<PageBox> {
    let [x0, y0, x1, y1] = union(boxes)?;
    let area = [x0 - AROUND, y0 - AROUND, x1 + AROUND, y1 + AROUND].map(|v| v.clamp(0.0, 1.0));
    (area[2] > area[0] && area[3] > area[1]).then_some(area)
}

impl Clips {
    fn add(&mut self, id: String, clip: Option<Clip>) {
        self.drawn.push_back((id, clip));
        if self.drawn.len() > MOST {
            self.dropped.extend(self.drawn.pop_front().and_then(|(_, clip)| clip));
        }
    }

    pub fn drop_old(&mut self, window: &mut Window, cx: &mut App) {
        for clip in self.dropped.drain(..) {
            cx.drop_image(clip.image, Some(window));
        }
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut App) {
        self.dropped.extend(self.drawn.drain(..).filter_map(|(_, clip)| clip));
        self.drawing = None;
        self.drop_old(window, cx);
    }
}

impl Notebook {
    /// The picture of a highlight in `file`, once it is drawn.
    pub(super) fn clip(&mut self, file: String, h: &Highlight, window: &Window, cx: &mut Context<Self>) -> Option<Clip> {
        if let Some((_, clip)) = self.clips.drawn.iter().find(|(id, _)| *id == h.id) {
            return clip.clone();
        }
        if self.clips.drawing.is_some() {
            return None;
        }
        let (id, page, area) = (h.id.clone(), page_of(h), around(&boxes_of(h)));
        let width = CLIP_WIDTH * window.scale_factor();
        let open = self.clips.open.take();
        let drawing = cx.background_spawn(async move {
            let document = match open {
                Some((path, document)) if path == file => document,
                _ => Document::open(Path::new(&file))?,
            };
            let clip = area.map(|area| document.part(page, area, width)).transpose()?;
            anyhow::Ok(((file, document), clip))
        });
        self.clips.drawing = Some(cx.spawn(async move |this, cx| {
            let drawn = drawing.await;
            let _ = this.update(cx, |this, cx| {
                this.clips.drawing = None;
                let clip = match drawn {
                    Ok((open, clip)) => {
                        this.clips.open = Some(open);
                        clip
                    }
                    // The words of the highlight are there without the picture.
                    Err(error) => {
                        eprintln!("cannot draw a highlight: {error:#}");
                        None
                    }
                };
                this.clips.add(id, clip.map(|(image, ratio)| Clip { image, ratio }));
                // Rows measured without the picture may be too low for it.
                this.list.remeasure();
                cx.notify();
            });
        }));
        None
    }
}
