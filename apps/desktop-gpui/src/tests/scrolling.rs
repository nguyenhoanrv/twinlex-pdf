//! Where pages are, and how one pane follows the other.

use crate::reader::Side;
use crate::reader::layout::{GAP, PageLayout, PageSize, ReadingPosition, Zoom};
use crate::reader::sync::SyncScroll;

const VIEW: (f32, f32) = (500.0, 600.0);

fn layout(pages: usize, height: f32, zoom: f32) -> PageLayout {
    PageLayout::new(&vec![PageSize { width: 600.0, height }; pages], Zoom::Factor(zoom), VIEW, 2.0)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0
}

#[test]
fn the_widest_page_fills_the_pane() {
    let sizes = [PageSize { width: 300.0, height: 400.0 }, PageSize { width: 600.0, height: 800.0 }];
    let layout = PageLayout::new(&sizes, Zoom::FitWidth, VIEW, 2.0);
    let [left, _, width, _] = layout.page_rect(1);
    assert!(close(left, GAP) && close(width, VIEW.0 - 2.0 * GAP));
    // The narrower page is centred, not stretched.
    let [left, _, width, _] = layout.page_rect(0);
    assert!(close(width, (VIEW.0 - 2.0 * GAP) / 2.0) && close(left, (VIEW.0 - width) / 2.0));
}

#[test]
fn a_position_survives_another_zoom_and_page_height() {
    let (a, b) = (layout(10, 800.0, 0.5), layout(10, 500.0, 1.3));
    for page in 0..9 {
        let position = ReadingPosition { page, fraction: 0.4 };
        let back = b.position(b.scroll_to(a.position(a.scroll_to(position))));
        assert_eq!(back.page, page);
        assert!((back.fraction - 0.4).abs() < 0.01);
    }
}

#[test]
fn pages_the_document_does_not_have_count_as_its_last() {
    let short = layout(3, 800.0, 1.0);
    let scroll = short.scroll_to(ReadingPosition { page: 8, fraction: 0.0 });
    assert_eq!(short.position(scroll).page, 2);
    let empty = layout(0, 800.0, 1.0);
    assert_eq!(empty.scroll_to(ReadingPosition { page: 3, fraction: 0.5 }), 0.0);
    assert_eq!(empty.visible(0.0), 0..0);
}

#[test]
fn zoom_keeps_the_point_under_the_pointer() {
    let old = layout(10, 800.0, 1.0);
    let anchor = (120.0, 410.0);
    let scroll = (80.0, 3000.0);
    let before = old.locate(scroll.0 + anchor.0, scroll.1 + anchor.1);
    for zoom in [0.9, 1.1, 2.0, 5.0] {
        let new = layout(10, 800.0, zoom);
        let (x, y) = new.keep_point(&old, scroll, anchor);
        let after = new.locate(x + anchor.0, y + anchor.1);
        assert_eq!(after.page, before.page);
        assert!((after.y - before.y).abs() < 1.0, "{zoom}: {before:?} {after:?}");
        // At 90% the page is narrower than the pane or nearly so: there is no room to scroll sideways.
        assert!(zoom < 1.0 || (after.x - before.x).abs() < 1.0, "{zoom}: {before:?} {after:?}");
    }
}

/// Frames as the reader runs them: the pane that has to follow is moved, and the next frame sees both positions.
struct Panes {
    sync: SyncScroll,
    layouts: [PageLayout; 2],
    scroll: [f32; 2],
}

impl Panes {
    fn new() -> Self {
        Self { sync: SyncScroll::default(), layouts: [layout(10, 800.0, 1.0), layout(10, 700.0, 1.0)], scroll: [0.0; 2] }
    }

    fn frame(&mut self) -> Option<Side> {
        let (side, top) = self.sync.follow(self.scroll, self.layouts.each_ref())?;
        self.scroll[side.index()] = top;
        Some(side)
    }

    fn aligned(&self) -> bool {
        let [a, b] = [0, 1].map(|i| self.layouts[i].position(self.scroll[i]));
        a.page == b.page && (a.fraction - b.fraction).abs() < 0.01
    }
}

#[test]
fn the_other_pane_follows_in_the_same_frame_and_never_answers() {
    let mut panes = Panes::new();
    for leader in Side::BOTH {
        for step in 1..20 {
            panes.scroll[leader.index()] = step as f32 * 137.0;
            assert_eq!(panes.frame(), Some(leader.other()));
            assert!(panes.aligned());
            let rested = panes.scroll;
            for _ in 0..5 {
                assert_eq!(panes.frame(), None);
            }
            assert_eq!(panes.scroll, rested);
        }
    }
}

#[test]
fn a_follower_stopped_at_its_end_does_not_pull_the_leader_back() {
    let mut panes = Panes::new();
    panes.layouts[1] = layout(3, 700.0, 1.0);
    let end = panes.layouts[0].max_scroll();
    panes.scroll[0] = end;
    panes.frame();
    assert_eq!(panes.frame(), None);
    assert_eq!(panes.scroll[0], end);
    assert_eq!(panes.scroll[1], panes.layouts[1].max_scroll());
}

#[test]
fn without_sync_each_pane_scrolls_alone_until_it_is_on_again() {
    let mut panes = Panes::new();
    panes.sync.set_enabled(false);
    panes.scroll[1] = 2000.0;
    assert_eq!(panes.frame(), None);
    assert_eq!(panes.scroll[0], 0.0);
    panes.sync.set_enabled(true);
    // The translation comes back to the original.
    assert_eq!(panes.frame(), Some(Side::Translation));
    assert_eq!(panes.scroll, [0.0; 2]);
}

#[test]
fn a_pane_placed_on_purpose_leaves_the_other_where_it_is() {
    let mut panes = Panes::new();
    panes.scroll[1] = 1500.0;
    panes.sync.placed(Side::Translation, 1500.0);
    assert_eq!(panes.frame(), None);
    assert_eq!(panes.scroll, [0.0, 1500.0]);
    panes.scroll[0] = 100.0;
    assert_eq!(panes.frame(), Some(Side::Translation));
    assert!(panes.aligned());
}
