//! Pictures of pages, or of parts of them, outside the reader: covers, pages of a job, highlights. Drawn one after another as they are asked
//! for, and only while they are asked for: a list that scrolls by does not leave work behind.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{App, FutureExt as _, Context, Entity, RenderImage, Task, Window};

use crate::reader::document::Document;
use crate::reader::geometry::PageBox;

const WHOLE: PageBox = [0.0, 0.0, 1.0, 1.0];

#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    file: String,
    /// From 0.
    page: usize,
    area: PageBox,
    /// On screen, in px.
    width: f32,
}

impl Shot {
    pub fn page(file: impl Into<String>, page: usize, width: f32) -> Self {
        Self { file: file.into(), page, area: WHOLE, width }
    }

    pub fn part(file: impl Into<String>, page: usize, area: PageBox, width: f32) -> Self {
        Self { file: file.into(), page, area, width }
    }
}

#[derive(Clone)]
pub struct PagePicture {
    pub image: Arc<RenderImage>,
    /// Width to height.
    pub ratio: f32,
}

/// Files that take longer to draw than this are given up: the pictures after them wait.
const MOST_TIME: Duration = Duration::from_secs(10);

/// How long a file stays open after a picture of it. Windows lets nobody move or delete a file that is open.
const KEPT_OPEN: Duration = Duration::from_millis(500);

pub struct PagePictures {
    /// The oldest first. `None` when there is nothing to show.
    drawn: VecDeque<(Shot, Option<PagePicture>)>,
    /// Most pictures kept, a few screens of them.
    most: usize,
    dropped: Vec<PagePicture>,
    drawing: Option<Task<()>>,
    /// The file last drawn from: the next picture is most likely of it too.
    open: Option<(String, Document)>,
    closing: Option<Task<()>>,
    /// Files that could not be opened.
    broken: HashSet<String>,
    authors: HashMap<String, String>,
}

impl PagePictures {
    pub fn new(most: usize) -> Self {
        Self { drawn: VecDeque::new(), most, dropped: Vec::new(), drawing: None, open: None, closing: None, broken: HashSet::new(), authors: HashMap::new() }
    }

    /// Who wrote the document, known once a page of it was drawn.
    pub fn author(&self, file: &str) -> Option<&str> {
        self.authors.get(file).map(String::as_str)
    }

    /// There will be no picture.
    pub fn failed(&self, shot: &Shot) -> bool {
        self.broken.contains(&shot.file) || self.drawn.iter().any(|(drawn, picture)| drawn == shot && picture.is_none())
    }

    /// The picture, once it is drawn: whoever shows it observes this entity.
    pub fn get(&mut self, shot: Shot, window: &mut Window, cx: &mut Context<Self>) -> Option<PagePicture> {
        self.drop_old(window, cx);
        if let Some((_, picture)) = self.drawn.iter().find(|(drawn, _)| *drawn == shot) {
            return picture.clone();
        }
        if self.drawing.is_some() || self.broken.contains(&shot.file) {
            return None;
        }
        let scale = window.scale_factor();
        self.closing = None;
        let (open, wanted) = (self.open.take(), shot.clone());
        let drawing = cx.background_spawn(async move {
            let document = match open {
                Some((path, document)) if path == wanted.file => document,
                _ => Document::open(Path::new(&wanted.file)).map_err(|error| (true, error))?,
            };
            let picture = document.part(wanted.page, wanted.area, wanted.width * scale).map_err(|error| (false, error))?;
            let author = document.author();
            Ok(((wanted.file, document), picture, author))
        });
        let drawing = drawing.with_timeout(MOST_TIME, cx.background_executor());
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let drawn: Result<_, (bool, anyhow::Error)> = drawing.await.unwrap_or_else(|_| Err((true, anyhow::anyhow!("took too long"))));
            let _ = this.update(cx, |this, cx| {
                this.drawing = None;
                let picture = match drawn {
                    Ok((open, (image, ratio), author)) => {
                        if let Some(author) = author {
                            this.authors.insert(open.0.clone(), author);
                        }
                        this.open = Some(open);
                        this.closing = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(KEPT_OPEN).await;
                            let _ = this.update(cx, |this, _| this.open = None);
                        }));
                        Some(PagePicture { image, ratio })
                    }
                    // What it is a picture of is said in words as well.
                    Err((broken, error)) => {
                        eprintln!("cannot draw page {} of {}: {error:#}", shot.page + 1, shot.file);
                        if broken {
                            this.broken.insert(shot.file.clone());
                        }
                        None
                    }
                };
                this.drawn.push_back((shot, picture));
                if this.drawn.len() > this.most {
                    this.dropped.extend(this.drawn.pop_front().and_then(|(_, picture)| picture));
                }
                cx.notify();
            });
        }));
        None
    }

    /// The file was written again.
    pub fn forget(&mut self, file: &str, cx: &mut Context<Self>) {
        let (old, kept) = self.drawn.drain(..).partition(|(shot, _)| shot.file == file);
        self.drawn = kept;
        let old: VecDeque<(Shot, Option<PagePicture>)> = old;
        self.dropped.extend(old.into_iter().filter_map(|(_, picture)| picture));
        self.open = None;
        self.broken.remove(file);
        cx.notify();
    }

    /// Gives pictures back to the graphics card.
    fn drop_old(&mut self, window: &mut Window, cx: &mut App) {
        for picture in self.dropped.drain(..) {
            cx.drop_image(picture.image, Some(window));
        }
    }

    /// Before the screen that shows them goes away.
    pub fn clear(&mut self, window: &mut Window, cx: &mut App) {
        self.dropped.extend(self.drawn.drain(..).filter_map(|(_, picture)| picture));
        (self.drawing, self.open) = (None, None);
        self.drop_old(window, cx);
    }
}

/// The picture of a page in a frame of the shape of a page, empty until it is drawn.
pub fn page_frame(pictures: &Entity<PagePictures>, shot: Shot, window: &mut Window, cx: &mut App) -> gpui_kit::Div {
    use crate::theme::ReaderColors;
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::{ObjectFit, div, img, px};
    let width = shot.width;
    let picture = pictures.update(cx, |pictures, cx| pictures.get(shot, window, cx));
    let colors = ReaderColors::of(cx);
    let height = width / picture.as_ref().map_or(0.707, |picture| picture.ratio.clamp(0.4, 2.0));
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .overflow_hidden()
        .rounded(px(2.0))
        .border_1()
        .border_color(cx.theme().border)
        .bg(colors.paper)
        .children(picture.map(|picture| img(picture.image).size_full().object_fit(ObjectFit::Contain)))
        .child(div().absolute().inset_0().bg(colors.page_dim))
}
