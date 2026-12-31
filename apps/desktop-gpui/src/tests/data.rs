//! Boxes, the paragraph map, highlights and the page cache.

use std::sync::Arc;

use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};

use crate::reader::Side;
use crate::reader::geometry::{PageBox, Rotation, ScreenRect, pair_thread, union};
use crate::reader::highlights::{Highlight, HighlightColor, Highlights};
use crate::reader::page_cache::{PageCache, Picture, Spot};
use crate::reader::paragraph_map::ParagraphMap;

pub fn record(id: &str, page: usize, source: PageBox, translation: &[PageBox]) -> String {
    format!(
        r#"{{"id":"{id}","page":{page},"kind":"body","source_key":"k","src_box":{source:?},"dst_boxes":{translation:?},
        "src_text":"source of {id}","dst_text":"bản dịch của {id}","src_raw":"","dst_raw":""}}"#
    )
}

pub fn map_json(records: &[String]) -> String {
    format!(r#"{{"version":1,"generator":"test","source_pdf":"a.pdf","run_started_at":"","paragraphs":[{}]}}"#, records.join(","))
}

fn parse(json: &str) -> anyhow::Result<ParagraphMap> {
    ParagraphMap::parse(&serde_json::from_str(json)?)
}

fn map(records: &[String]) -> ParagraphMap {
    parse(&map_json(records)).unwrap()
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> ScreenRect {
    ScreenRect { left, top, right, bottom }
}

fn near(a: PageBox, b: PageBox) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

fn views() -> [ScreenRect; 2] {
    [rect(0.0, 100.0, 500.0, 700.0), rect(510.0, 100.0, 1000.0, 700.0)]
}

#[test]
fn thread_joins_the_facing_edges_at_the_middle_of_what_is_in_view() {
    let ends = pair_thread([Some(rect(40.0, 200.0, 460.0, 300.0)), Some(rect(550.0, 220.0, 960.0, 340.0))], views());
    assert_eq!(ends, Some([[460.0, 250.0], [550.0, 280.0]]));
}

#[test]
fn thread_stays_inside_the_panes() {
    let ends = pair_thread([Some(rect(40.0, 40.0, 640.0, 140.0)), Some(rect(480.0, 660.0, 900.0, 760.0))], views());
    assert_eq!(ends, Some([[500.0, 120.0], [510.0, 680.0]]));
}

#[test]
fn no_thread_to_a_paragraph_out_of_view() {
    let seen = rect(40.0, 200.0, 460.0, 300.0);
    assert_eq!(pair_thread([Some(seen), Some(rect(550.0, 800.0, 960.0, 900.0))], views()), None);
    assert_eq!(pair_thread([Some(seen), None], views()), None);
    assert_eq!(pair_thread([Some(rect(40.0, 20.0, 460.0, 102.0)), Some(seen)], views()), None);
}

#[test]
fn boxes_turn_with_the_page_and_back() {
    let b = [0.1, 0.2, 0.3, 0.6];
    assert!(near(Rotation::Quarter.show(b), [0.4, 0.1, 0.8, 0.3]));
    assert!(near(Rotation::Half.show(b), [0.7, 0.4, 0.9, 0.8]));
    assert!(near(Rotation::ThreeQuarters.show(b), [0.2, 0.7, 0.6, 0.9]));
    for degrees in [0, 90, 180, 270, -90, 450] {
        let rotation = Rotation::from_degrees(degrees);
        assert!(near(rotation.unshow(rotation.show(b)), b), "{degrees}");
    }
}

#[test]
fn map_leaves_out_records_that_break_the_contract() {
    let good = record("p1", 1, [0.1, 0.1, 0.5, 0.2], &[[0.1, 0.1, 0.5, 0.3]]);
    let map = map(&[
        good.clone(),
        good,
        r#"{"id":"half"}"#.into(),
        record("inverted", 1, [0.5, 0.1, 0.1, 0.2], &[]),
        record("no-target", 2, [0.1, 0.1, 0.5, 0.2], &[]),
    ]);
    assert_eq!(map.len(), 2);
    assert_eq!(map.get("p1").unwrap().page, 0);
    // Text left where it was is shown in the same place on both sides.
    assert_eq!(map.get("no-target").unwrap().boxes(Side::Translation), [[0.1, 0.1, 0.5, 0.2]]);
}

#[test]
fn map_of_another_version_or_shape_is_an_error() {
    assert!(parse(r#"{"version":2,"paragraphs":[]}"#).is_err());
    assert!(parse(r#"{"version":1}"#).is_err());
    assert!(parse("not json").is_err());
}

#[test]
fn hit_takes_the_smallest_of_overlapping_paragraphs() {
    let map = map(&[record("big", 1, [0.0, 0.0, 1.0, 1.0], &[]), record("small", 1, [0.4, 0.4, 0.6, 0.6], &[])]);
    let id = |x, y| map.hit(Side::Source, 0, x, y, Rotation::None).map(|p| p.id.as_str());
    assert_eq!(id(0.5, 0.5), Some("small"));
    assert_eq!(id(0.1, 0.1), Some("big"));
    assert!(map.hit(Side::Source, 1, 0.5, 0.5, Rotation::None).is_none());
}

#[test]
fn hit_on_a_turned_page() {
    let map = map(&[record("p", 1, [0.1, 0.2, 0.3, 0.6], &[])]);
    assert!(map.hit(Side::Source, 0, 0.6, 0.2, Rotation::Quarter).is_some());
    assert!(map.hit(Side::Source, 0, 0.2, 0.4, Rotation::Quarter).is_none());
}

#[test]
fn a_selection_belongs_to_the_paragraph_that_holds_most_of_it() {
    let map = map(&[record("a", 1, [0.1, 0.1, 0.9, 0.2], &[]), record("b", 1, [0.1, 0.2, 0.9, 0.5], &[])]);
    let held = |b: PageBox| map.holding(Side::Source, &[(0, Rotation::None, vec![b])]).map(|p| p.id.as_str());
    assert_eq!(held([0.1, 0.18, 0.9, 0.3]), Some("b"));
    assert_eq!(held([0.1, 0.1, 0.9, 0.22]), Some("a"));
    assert_eq!(held([0.1, 0.8, 0.9, 0.9]), None);
}

#[test]
fn union_of_boxes() {
    assert_eq!(union(&[]), None);
    assert_eq!(union(&[[0.1, 0.5, 0.2, 0.6], [0.3, 0.1, 0.4, 0.2]]), Some([0.1, 0.1, 0.4, 0.6]));
}

#[test]
fn the_newest_highlight_is_on_top() {
    let mut highlights = Highlights::default();
    let mut add = |side, page, b: PageBox| {
        highlights.add(Highlight {
            id: 0,
            side,
            parts: vec![(page, vec![b])],
            color: HighlightColor::Yellow,
            text: String::new(),
            paragraph: None,
            note: String::new(),
        })
    };
    let old = add(Side::Source, 0, [0.0, 0.0, 0.5, 0.5]);
    let new = add(Side::Source, 0, [0.2, 0.2, 0.7, 0.7]);
    add(Side::Translation, 0, [0.0, 0.0, 1.0, 1.0]);
    add(Side::Source, 1, [0.0, 0.0, 1.0, 1.0]);
    let id = |h: &Highlights, x| h.hit(Side::Source, 0, x, x).map(|h| h.id);
    assert_eq!(id(&highlights, 0.3), Some(new));
    assert_eq!(id(&highlights, 0.1), Some(old));
    assert_eq!(id(&highlights, 0.9), None);
    highlights.remove(new);
    assert_eq!(id(&highlights, 0.3), Some(old));
}

fn picture() -> Picture {
    Picture { image: Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::new(50, 50))])), scale: 1.0, version: 0 }
}

fn spot(side: Side, page: usize) -> Spot {
    Spot { side, page, tile: None }
}

const PICTURE_BYTES: u64 = 50 * 50 * 4;

#[test]
fn cache_never_exceeds_its_limit_and_hands_back_what_it_drops() {
    let cache = PageCache::new(3 * PICTURE_BYTES);
    for page in 0..50 {
        cache.insert(spot(Side::Source, page), picture());
        assert!(cache.bytes() <= 3 * PICTURE_BYTES);
    }
    assert_eq!(cache.len(), 3);
    assert_eq!(cache.take_dropped().len(), 47);
    assert!(cache.take_dropped().is_empty());
}

#[test]
fn cache_keeps_the_pages_drawn_last() {
    let cache = PageCache::new(2 * PICTURE_BYTES);
    cache.insert(spot(Side::Source, 0), picture());
    cache.insert(spot(Side::Translation, 0), picture());
    assert!(cache.page(Side::Source, 0).is_some());
    cache.insert(spot(Side::Source, 1), picture());
    assert!(cache.page(Side::Source, 0).is_some());
    assert!(cache.page(Side::Translation, 0).is_none());
}

#[test]
fn a_new_picture_of_a_page_frees_the_old_one() {
    let cache = PageCache::new(10 * PICTURE_BYTES);
    let old = picture();
    cache.insert(spot(Side::Source, 0), old.clone());
    cache.insert(spot(Side::Source, 0), picture());
    let dropped = cache.take_dropped();
    assert_eq!(dropped.len(), 1);
    assert!(Arc::ptr_eq(&dropped[0], &old.image));
}
