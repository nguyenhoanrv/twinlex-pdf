//! Markdown that may come from a model, and so may hold text the author of a PDF planted there. Links are plain text, HTML is shown as it is
//! written, and pictures are not loaded. Only the numbers an answer cites can be clicked, and only where this module puts them.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, LazyLock};

use gpui_kit::component::text::{MarkdownExtensions, TextView, TextViewStyle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{App, ElementId, ImageSource, SharedString, Window, px};
use markdown::ParseOptions;
use markdown::mdast::Node;
use moka::sync::Cache;

use crate::assistant::chat::{MARKER, numbers};

/// Made once: a new one makes every text be read again.
static NO_HTML: LazyLock<MarkdownExtensions> = LazyLock::new(|| MarkdownExtensions::default().raw_html(false));

/// Text made ready is kept while this much of it is in use: it is asked for in every frame.
const KEPT_BYTES: u64 = 8 * 1024 * 1024;

/// A number an answer may cite.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Cite {
    pub n: u32,
    /// Takes the place of the number.
    pub label: SharedString,
    pub tooltip: SharedString,
}

/// What an answer cites. `answer` names it: text that was not made here cannot know it, and so cannot pretend to be a citation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cites {
    pub answer: SharedString,
    pub cites: Vec<Cite>,
}

impl Cites {
    fn address(&self, n: u32) -> String {
        format!("cite-{}:{n}", self.answer)
    }

    fn at(&self, address: &str) -> Option<&Cite> {
        self.cites.iter().find(|cite| self.address(cite.n) == address)
    }
}

/// Every piece of text outside code and links: where it starts and ends in `source`.
fn texts(source: &str) -> Vec<(usize, usize)> {
    // The same as `TextView` reads.
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    options.constructs.html_flow = false;
    options.constructs.html_text = false;
    // The parser panics on some texts. `TextView` then shows them as they are.
    let Ok(Ok(root)) = catch_unwind(AssertUnwindSafe(|| markdown::to_mdast(source, &options))) else { return Vec::new() };
    let mut found = Vec::new();
    // Text can be nested thousands of levels deep: nothing here goes down by calling itself, also not to free the tree.
    let mut left = vec![(root, false)];
    while let Some((mut node, in_link)) = left.pop() {
        if let (Node::Text(text), false) = (&node, in_link) {
            found.extend(text.position.as_ref().map(|p| (p.start.offset, p.end.offset)));
        }
        let in_link = in_link || matches!(node, Node::Link(_) | Node::LinkReference(_));
        if let Some(children) = node.children_mut() {
            left.extend(std::mem::take(children).into_iter().map(|child| (child, in_link)));
        }
    }
    found.sort_unstable();
    found
}

/// The text with a line break where the model wrote one, which Markdown would join, and with links in place of the numbers of `cites`.
pub fn prepare(source: &str, cites: &Cites) -> String {
    let mut ready = String::with_capacity(source.len() + 64);
    let mut done = 0;
    for (start, end) in texts(source) {
        let Some(text) = source.get(start..end).filter(|_| start >= done) else { continue };
        ready.push_str(&source[done..start]);
        let text = MARKER.replace_all(text, |marker: &regex::Captures| {
            let links: Option<Vec<String>> = numbers(&marker[1])
                .map(|n| {
                    let cite = cites.cites.iter().find(|cite| cite.n == n)?;
                    Some(format!("[{}]({})", cite.label.replace('[', "\\[").replace(']', "\\]"), cites.address(n)))
                })
                .collect();
            links.map_or_else(|| marker[0].to_owned(), |links| links.join(" "))
        });
        ready.push_str(&text.replace("\r\n", "\n").replace('\n', "\\\n"));
        done = end;
    }
    ready.push_str(&source[done..]);
    ready
}

fn prepared(text: SharedString, cites: &Cites) -> SharedString {
    static READY: LazyLock<Cache<(SharedString, Cites), SharedString>> = LazyLock::new(|| {
        let weight = |(text, _): &(SharedString, Cites), ready: &SharedString| u32::try_from(text.len() + ready.len()).unwrap_or(u32::MAX);
        Cache::builder().max_capacity(KEPT_BYTES).weigher(weight).build()
    });
    READY.get_with((text.clone(), cites.clone()), || prepare(&text, cites).into())
}

pub fn safe_markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    cited_markdown(id, text, Cites::default(), |_, _, _| {})
}

/// `go` is called with a number of `cites` that was clicked.
pub fn cited_markdown(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cites: Cites,
    go: impl Fn(u32, &mut Window, &mut App) + Send + Sync + 'static,
) -> TextView {
    let text = prepared(text.into(), &cites);
    let cites = Arc::new(cites);
    let (known, clicked) = (cites.clone(), cites.clone());
    TextView::markdown(id, text)
        .selectable(true)
        .markdown_extensions(NO_HTML.clone())
        .link(move |link, _| known.at(&link.url).map(|_| link.clone()))
        .on_link_click(move |address, _, window, cx| {
            if let Some(cite) = clicked.at(address) {
                go(cite.n, window, cx);
            }
        })
        .link_tooltip(move |address, window, cx| {
            Tooltip::new(cites.at(address).map(|cite| cite.tooltip.clone()).unwrap_or_default()).build(window, cx)
        })
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None)))
        // A heading as large as the ones of the app could pass for a message of it.
        .style(TextViewStyle::default().heading_font_size(|_, _| px(14.0)))
}
