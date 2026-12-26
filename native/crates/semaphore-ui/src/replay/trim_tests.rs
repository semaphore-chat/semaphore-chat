//! The zoomable timeline's math ([`super::view`]): the buffer's ends, a new buffer, one shorter
//! than the closest zoom, 20 minutes, and the one-second clip.

use super::model::{Handle, TrimRange, ruler_marks};
use super::view::{MIN_SPAN, TrimView, set_here};
use core::prelude::v1::test;

fn range(max: u32, start: u32, end: u32) -> TrimRange {
    TrimRange { max, start, end }
}

#[test]
fn a_press_on_a_handle_takes_it_and_elsewhere_takes_none() {
    // 100 s over 1000 px: the start at 400 px, the end at 1000 px. A handle lies outside the
    // selection, 12 px wide, with a few px to spare.
    let view = TrimView::full(100);
    let range = range(100, 40, 100);
    let at = |x| view.handle_at(range, x, 1000.);
    assert_eq!(at(400.), Some(Handle::Start));
    assert_eq!(at(384.), Some(Handle::Start));
    assert_eq!(at(383.), None);
    assert_eq!(at(404.), Some(Handle::Start));
    assert_eq!(at(405.), None);
    assert_eq!(at(250.), None);
    assert_eq!(at(995.), None);
    assert_eq!(at(1016.), Some(Handle::End));
    assert_eq!(view.handle_at(range, 400., 0.), None);
}

#[test]
fn a_one_second_clip_has_two_separate_grab_areas_at_any_zoom() {
    let clip = range(1200, 600, 601);
    let mut view = TrimView::full(1200);
    for _ in 0..12 {
        for width in [300., 900.] {
            let start = view.x_of(clip, Handle::Start, width);
            let end = view.x_of(clip, Handle::End, width);
            // The middle of each handle's picture.
            assert_eq!(view.handle_at(clip, start - 6., width), Some(Handle::Start));
            assert_eq!(view.handle_at(clip, end + 6., width), Some(Handle::End));
        }
        view.zoom(0.5, 0.5);
    }
    assert_eq!(view.span(), MIN_SPAN);
}

fn view_of(max: u32, from: f64, span: f64) -> TrimView {
    let mut view = TrimView::full(max);
    view.zoom(span / f64::from(max), 0.);
    view.pan(from);
    view
}

#[test]
fn it_opens_on_the_whole_buffer() {
    let view = TrimView::full(1200);
    assert_eq!((view.from(), view.span()), (0., 1200.));
    assert!(!view.zoomed());
    assert!(view.can_zoom_in());
}

#[test]
fn zoom_keeps_the_second_under_the_pointer_and_stops_at_both_limits() {
    let mut view = TrimView::full(1200);
    view.zoom(0.5, 0.25);
    assert_eq!((view.from(), view.span()), (150., 600.));
    assert_eq!(view.time_at(0.25), 300.);
    view.zoom(0.0001, 1.);
    assert_eq!(view.span(), MIN_SPAN);
    assert_eq!(view.to(), 750., "the right edge held");
    view.zoom(1000., 0.3);
    assert_eq!(view, TrimView::full(1200));
    for bad in [0., -1., f64::NAN, f64::INFINITY] {
        view.zoom(bad, 0.5);
        assert_eq!(view, TrimView::full(1200), "{bad}");
    }
}

#[test]
fn zoom_and_pan_stay_inside_the_buffer() {
    let mut view = view_of(600, 0., 100.);
    view.zoom(2., 1.);
    assert_eq!((view.from(), view.span()), (0., 200.), "at the start");
    view.pan(-50.);
    assert_eq!(view.from(), 0.);
    view.pan(10_000.);
    assert_eq!(view.to(), 600.);
    view.zoom(2., 0.);
    assert_eq!((view.from(), view.to()), (200., 600.), "at the end");
    view.pan(f64::NAN);
    assert_eq!(view.from(), 200.);
}

#[test]
fn a_buffer_shorter_than_the_closest_zoom_cannot_be_zoomed() {
    let mut view = TrimView::full(6);
    assert!(!view.can_zoom_in() && !view.zoomed());
    view.zoom(0.5, 0.5);
    view.pan(3.);
    view.fit(range(6, 2, 3));
    assert_eq!((view.from(), view.span()), (0., 6.));
    let empty = TrimView::full(0);
    assert_eq!(empty.span(), 1., "never a division by nothing");
}

#[test]
fn fit_shows_the_clip_with_room_and_never_closer_than_the_limit() {
    let mut view = TrimView::full(1200);
    view.fit(range(1200, 500, 600));
    assert_eq!((view.from(), view.span()), (487.5, 125.));
    view.fit(range(1200, 500, 501));
    assert_eq!(view.span(), MIN_SPAN);
    view.fit(range(1200, 1199, 1200));
    assert_eq!(view.to(), 1200.);
    view.fit(range(1200, 0, 1200));
    assert!(!view.zoomed());
}

#[test]
fn reveal_and_follow_move_only_when_the_second_is_off_the_view() {
    let mut view = view_of(600, 100., 50.);
    view.reveal(120.);
    view.follow(150.);
    assert_eq!(view.from(), 100.);
    view.reveal(90.);
    assert_eq!(view.from(), 85.);
    view.reveal(200.);
    assert_eq!(view.to(), 205.);
    view.follow(300.);
    assert_eq!(view.from(), 295.);
    view.follow(0.);
    assert_eq!(view.from(), 0.);
    view.follow(600.);
    assert_eq!(view.to(), 600.);
}

#[test]
fn a_new_buffer_keeps_the_zoom_on_the_same_moment() {
    // The buffer grew: whole stays whole.
    let mut whole = TrimView::full(300);
    whole.follow_buffer(1200, 100.);
    assert_eq!(whole, TrimView::full(1200));
    // Zoomed, the view moves with the selection: the buffer's start moved on by 60 s.
    let mut view = view_of(600, 400., 40.);
    view.follow_buffer(600, -60.);
    assert_eq!((view.from(), view.span()), (340., 40.));
    view.follow_buffer(600, -1000.);
    assert_eq!(view.from(), 0.);
    view.follow_buffer(30, 0.);
    assert_eq!((view.from(), view.span()), (0., 30.), "a shorter buffer");
}

#[test]
fn a_zoomed_handle_maps_to_whole_seconds_inside_the_view() {
    let view = view_of(600, 100., 20.);
    assert_eq!(view.second_at(0.), 100);
    assert_eq!(view.second_at(0.52), 110);
    assert_eq!(view.second_at(-3.), 100);
    assert_eq!(view.second_at(3.), 120);
    assert_eq!(view.second_at(f32::NAN), 100);
    assert_eq!(view.fraction_of(90.), -0.5);
    assert_eq!(view.fraction_of(130.), 1.5);
    // A handle off the view is not on the track.
    assert_eq!(view.handle_at(range(600, 80, 110), -100., 200.), None);
}

#[test]
fn the_ruler_counts_as_finely_as_the_labels_have_room_for() {
    let wide = 900.;
    assert_eq!(
        TrimView::full(600).marks(wide, false),
        ruler_marks(600, 13),
        "the whole buffer as before"
    );
    assert_eq!(view_of(600, 100., 10.).marks(wide, false).len(), 11, "1 s");
    assert_eq!(
        view_of(600, 101., 60.).marks(wide, false)[..3],
        [105, 110, 115]
    );
    assert_eq!(
        view_of(1200, 0., 600.).marks(wide, false)[..3],
        [0, 60, 120]
    );
    for width in [200., 320., 900.] {
        for span in [10., 37., 100., 500., 1100.] {
            let marks = view_of(1200, 33., span).marks(width, false);
            assert!(marks.len() as f32 <= width / 52. + 1., "{width} {span}");
            assert!(marks.iter().all(|mark| *mark <= 1200));
        }
    }
}

#[test]
fn set_here_takes_the_other_handle_along_rather_than_refusing() {
    let mut clip = range(600, 100, 110);
    clip = set_here(clip, Handle::End, 120);
    assert_eq!(clip, range(600, 100, 120));
    clip = set_here(clip, Handle::Start, 300);
    assert_eq!(clip, range(600, 300, 320), "the length kept");
    clip = set_here(clip, Handle::End, 50);
    assert_eq!(clip, range(600, 30, 50));
    clip = set_here(clip, Handle::Start, 600);
    assert_eq!(clip, range(600, 599, 600), "a second at least");
    clip = set_here(clip, Handle::End, 0);
    assert_eq!(clip, range(600, 0, 1));
}

#[test]
fn a_handle_held_past_an_end_scrolls_faster_the_further_it_is() {
    let view = view_of(600, 100., 100.);
    for on_track in [0., 0.5, 1., f32::NAN] {
        assert_eq!(view.edge_pan(on_track), 0., "{on_track}");
    }
    let near = view.edge_pan(1.001);
    let far = view.edge_pan(1.05);
    assert!(near > 0. && far > near, "{near} {far}");
    assert!((near - 1.5).abs() < 1e-4, "{near}");
    assert!((view.edge_pan(9.) - 8.).abs() < 1e-4, "no faster than this");
    assert!(
        (view.edge_pan(-0.05) + 5.).abs() < 1e-4,
        "towards the start"
    );
}
