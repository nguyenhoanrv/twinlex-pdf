//! The picture operations against what OpenCV 5.1 returned for the same input (fixtures/opencv.npz).

use std::sync::LazyLock;

use super::npz::Arrays;
use crate::picture::{Picture, Plane, Raster, draw, filter, inpaint, median, percentile, resize, shape, warp};

static OPENCV: LazyLock<Arrays> = LazyLock::new(|| Arrays::read(include_bytes!("fixtures/opencv.npz")));

fn raster<T: Copy + Default>(name: &str, change: impl Fn(f64) -> T) -> Raster<T> {
    let shape = OPENCV.shape(name);
    Raster::from_data(shape[1], shape[0], shape.get(2).copied().unwrap_or(1), OPENCV.values(name).iter().map(|v| change(*v)).collect())
}

fn bytes(name: &str) -> Raster<u8> {
    raster(name, |v| v as u8)
}

fn marks(name: &str) -> Plane<bool> {
    raster(name, |v| v != 0.0)
}

/// Every value differs by at most `most`, and at most the share `many` of them differs at all.
fn same<T: Copy + Into<f64>>(got: &Raster<T>, name: &str, most: f64, many: f64) {
    let shape = OPENCV.shape(name);
    assert_eq!([got.height, got.width], shape[..2], "{name}");
    let gaps: Vec<f64> = got.data.iter().zip(OPENCV.values(name)).map(|(a, b)| ((*a).into() - b).abs()).collect();
    let worst = gaps.iter().copied().fold(0.0, f64::max);
    let share = gaps.iter().filter(|g| **g > 1e-4).count() as f64 / gaps.len() as f64;
    assert!(worst <= most && share <= many, "{name}: differs by up to {worst}, in {:.2}% of the values", share * 100.0);
}

fn picture() -> Picture {
    bytes("picture")
}

fn light() -> Plane<f32> {
    bytes("gray").map(|v| f32::from(v) / 255.0)
}

#[test]
fn blurs_are_those_of_opencv() {
    same(&picture().gray(), "gray", 1.0, 0.01);
    same(&filter::median3(&bytes("gray")), "median", 0.0, 0.0);
    same(&filter::blur(&picture(), 1.2), "blur_1_2", 1.0, 0.05);
    same(&filter::blur(&picture(), 12.0), "blur_12", 1.0, 0.05);
    same(&filter::blur_plane(&light(), 0.8), "blur_plane", 1e-4, 0.0);
}

#[test]
fn resized_pictures_are_those_of_opencv() {
    same(&resize::linear(&picture(), 50, 57), "linear", 1.0, 0.25);
    same(&resize::cubic(&picture(), 96, 66), "cubic", 1.0, 0.05);
    for (name, width, height) in [("area_down", 23, 17), ("area_mixed", 80, 30), ("area_up", 81, 53)] {
        same(&resize::area(&light(), width, height), name, 1e-4, 0.0);
    }
}

#[test]
fn areas_and_strokes_are_those_of_opencv() {
    let area = shape::flood(&picture(), (9, 7), 8);
    same(&area.mask.map(u8::from), "flood", 0.0, 0.0);
    assert_eq!(area.pixels, area.mask.data.iter().filter(|m| **m).count());
    assert_eq!(Some(area.bounds), shape::bounds(&area.mask.map(u8::from)));
    same(&shape::distance(&marks("marks")), "distance", 1e-4, 0.0);
    same(&filter::dilate(&marks("marks").map(|m| if m { 255u8 } else { 0 }), 5), "dilate5", 0.0, 0.0);
    same(&filter::dilate(&bytes("marks"), 2), "dilate2", 0.0, 0.0);
    same(&filter::long_lines(&marks("marks"), 12).map(|m| if m { 255u8 } else { 0 }), "open", 0.0, 0.0);
}

#[test]
fn turned_pictures_are_those_of_opencv() {
    let mut matrix = warp::rotation((30.0, 20.0), 17.5);
    matrix[2] += 3.25;
    matrix.iter().zip(OPENCV.values("affine_matrix")).for_each(|(a, b)| assert!((a - b).abs() < 1e-9));
    same(&warp::affine(&picture(), &matrix, 70, 40), "affine", 1.0, 0.1);
    same(&warp::affine_mask(&marks("marks").map(|m| if m { 255u8 } else { 0 }), &matrix, 70, 40), "affine_mask", 255.0, 0.01);
    let (from, to) = ([(6.0, 5.0), (52.0, 9.0), (50.0, 31.0), (4.0, 28.0)], [(0.0, 0.0), (46.0, 0.0), (46.0, 23.0), (0.0, 23.0)]);
    let there = warp::perspective_between(&from, &to).expect("four corners");
    there.iter().zip(OPENCV.values("perspective_matrix")).for_each(|(a, b)| assert!((a - b).abs() < 1e-6));
    let back = warp::perspective_between(&to, &from).expect("four corners");
    same(&warp::perspective(&picture(), &back, 46, 23), "perspective", 1.0, 0.1);
    assert!(warp::perspective_between(&[(1.0, 1.0); 4], &to).is_none());
}

#[test]
fn a_hole_is_filled_as_opencv_fills_it() {
    let mut image = picture();
    inpaint::inpaint(&mut image, &bytes("hole"));
    same(&image, "inpaint", 3.0, 0.05);
}

#[test]
fn shapes_and_lines_are_those_of_opencv() {
    let mut mask: Plane<u8> = Raster::new(64, 44, 1);
    draw::fill_convex(&mut mask, &[(5, 8), (48, 3), (55, 30), (12, 38)], 255);
    same(&mask, "convex", 255.0, 0.01);
    let mut mask: Plane<u8> = Raster::new(64, 44, 1);
    draw::thick_line(&mut mask, (6, 20), (50, 24), 5, 255);
    same(&mask, "thick", 255.0, 0.02);
    let strokes = draw::long_strokes(&marks("strokes_from"), 360, 90, 100, 3);
    let wanted: Vec<_> = OPENCV.values("strokes").chunks(4).map(|v| ((v[0] as i64, v[1] as i64), (v[2] as i64, v[3] as i64))).collect();
    assert_eq!(strokes, wanted);
}

#[test]
fn the_smallest_box_is_that_of_opencv() {
    let points: Vec<_> = OPENCV.values("box_points").chunks(2).map(|p| (p[0] as i64, p[1] as i64)).collect();
    let (corners, _) = shape::smallest_box(&points).expect("an area");
    for corner in OPENCV.values("box").chunks(2) {
        let near = corners.iter().map(|c| (f64::from(c.0) - corner[0]).hypot(f64::from(c.1) - corner[1])).fold(f64::MAX, f64::min);
        assert!(near < 1e-3, "{corner:?} is not in {corners:?}");
    }
    assert!(shape::smallest_box(&[(0, 0), (4, 4), (9, 9)]).is_none());
}

#[test]
fn outlines_are_of_groups_and_of_their_holes() {
    let ring = ["........", ".#####..", ".#...#..", ".#####..", "......#.", "........"];
    let data = ring.iter().flat_map(|row| row.bytes().map(|c| c == b'#')).collect();
    let found = shape::outlines(&Raster::from_data(8, 6, 1, data), 1000);
    assert_eq!(found.len(), 2, "the ring, which the lower mark touches at a corner, and its hole");
    assert!(found[1].contains(&(6, 4)) && !found[0].contains(&(6, 4)));
}

#[test]
fn medians_and_percentiles_are_those_of_numpy() {
    assert_eq!(median(&mut [3.0, 1.0, 2.0]), 2.0);
    assert_eq!(median(&mut [4.0, 1.0, 2.0, 3.0]), 2.5);
    assert_eq!(percentile(&mut [1.0, 2.0, 3.0, 4.0, 5.0], 99.5), 4.98);
}
