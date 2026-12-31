//! Keeps two separately scrolled panes on the same reading position.
//!
//! The reader asks once per frame, before it draws, so both panes move in the same frame. Whatever scrolled a pane (wheel, trackpad,
//! scrollbar, keyboard) only shows up as a changed position, and the position given to the other pane is remembered as its own: a pane that
//! only followed is never taken for one the user moved, so the two cannot drive each other.

use crate::Side;
use crate::layout::PageLayout;

/// A pane counts as moved past this difference (px): less can come from rounding to device pixels.
const MOVED: f32 = 0.25;

#[derive(Clone, Copy, Debug)]
pub struct SyncScroll {
    enabled: bool,
    seen: [f32; 2],
    leader: Side,
}

impl Default for SyncScroll {
    fn default() -> Self {
        Self { enabled: true, seen: [0.0; 2], leader: Side::Source }
    }
}

impl SyncScroll {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Turning it on lines the translation up with the original on the next frame.
    pub fn set_enabled(&mut self, on: bool) {
        if on && !self.enabled {
            self.lead(Side::Source);
        }
        self.enabled = on;
    }

    /// The next frame lines the other pane up with `side`, as after a zoom.
    pub fn lead(&mut self, side: Side) {
        self.leader = side;
        self.seen[side.index()] = f32::NEG_INFINITY;
    }

    /// `side` was put at `scroll` on purpose: the other pane stays where it is.
    pub fn placed(&mut self, side: Side, scroll: f32) {
        self.seen[side.index()] = scroll;
    }

    /// The pane to move this frame and its new scroll. When both moved, the one that led before leads again.
    pub fn follow(&mut self, scroll: [f32; 2], layouts: [&PageLayout; 2]) -> Option<(Side, f32)> {
        let moved = |side: Side| (scroll[side.index()] - self.seen[side.index()]).abs() > MOVED;
        let leader = [self.leader, self.leader.other()].into_iter().find(|side| moved(*side));
        let Some(leader) = leader.filter(|_| self.enabled) else {
            if !self.enabled {
                self.seen = scroll;
            }
            return None;
        };
        let follower = leader.other();
        self.leader = leader;
        self.seen = scroll;
        if layouts.iter().any(|l| l.page_count() == 0) {
            return None;
        }
        let target = layouts[follower.index()].scroll_to(layouts[leader.index()].position(scroll[leader.index()]));
        self.seen[follower.index()] = target;
        ((target - scroll[follower.index()]).abs() > f32::EPSILON).then_some((follower, target))
    }
}
