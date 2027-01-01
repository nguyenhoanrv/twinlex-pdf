//! Boxes on a page and the thread between a paragraph and its translation.

/// x0, y0, x1, y1 as fractions of the page, origin top left.
pub type PageBox = [f32; 4];

/// Clockwise rotation of a displayed page (`/Rotate`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    None,
    Quarter,
    Half,
    ThreeQuarters,
}

impl Rotation {
    /// Any number of degrees, negative or past a full turn, to the nearest quarter turn.
    pub fn from_degrees(degrees: i32) -> Self {
        match ((degrees as f32 / 90.0).round() as i32).rem_euclid(4) {
            1 => Self::Quarter,
            2 => Self::Half,
            3 => Self::ThreeQuarters,
            _ => Self::None,
        }
    }

    fn inverse(self) -> Self {
        match self {
            Self::Quarter => Self::ThreeQuarters,
            Self::ThreeQuarters => Self::Quarter,
            other => other,
        }
    }

    fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        match self {
            Self::None => [x, y],
            Self::Quarter => [1.0 - y, x],
            Self::Half => [1.0 - x, 1.0 - y],
            Self::ThreeQuarters => [y, 1.0 - x],
        }
    }

    /// Box of the unrotated page to the displayed page.
    pub fn show(self, b: PageBox) -> PageBox {
        let ([ax, ay], [bx, by]) = (self.point([b[0], b[1]]), self.point([b[2], b[3]]));
        [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
    }

    /// Box of the displayed page back to the unrotated page.
    pub fn unshow(self, b: PageBox) -> PageBox {
        self.inverse().show(b)
    }
}

pub fn area(b: PageBox) -> f32 {
    (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0)
}

pub fn overlap(a: PageBox, b: PageBox) -> f32 {
    area([a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])])
}

pub fn contains(b: PageBox, x: f32, y: f32, pad: f32) -> bool {
    x >= b[0] - pad && x <= b[2] + pad && y >= b[1] - pad && y <= b[3] + pad
}

/// Smallest box around all of `boxes`.
pub fn union(boxes: &[PageBox]) -> Option<PageBox> {
    boxes.iter().copied().reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// A rectangle on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Less of a paragraph than this in view (px) counts as out of view.
const MIN_VISIBLE_PX: f32 = 4.0;

fn thread_end(b: ScreenRect, view: ScreenRect, x: f32) -> Option<[f32; 2]> {
    let (top, bottom) = (b.top.max(view.top), b.bottom.min(view.bottom));
    (bottom - top >= MIN_VISIBLE_PX).then(|| [x.clamp(view.left, view.right), (top + bottom) / 2.0])
}

/// Ends of the thread: the facing edges of the paragraph and its translation, at the middle of the part of each in view. `boxes` and
/// `views` hold the original first.
pub fn pair_thread(boxes: [Option<ScreenRect>; 2], views: [ScreenRect; 2]) -> Option<[[f32; 2]; 2]> {
    let (src, dst) = (boxes[0]?, boxes[1]?);
    Some([thread_end(src, views[0], src.right)?, thread_end(dst, views[1], dst.left)?])
}
