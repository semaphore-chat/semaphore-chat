use super::view::{self, EDGE, GUTTER, Side, Window};
use super::{Clip, End, MIN_CLIP, Moved, map, words};

const PX: f64 = 600.;

fn clip(max: f64, start: f64, end: f64, head: f64) -> Clip {
    Clip {
        max,
        start,
        end,
        head,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn a_fresh_trimmer_takes_the_last_thirty_seconds() {
    assert_eq!(Clip::last(600., 30.), clip(600., 570., 600., 570.));
    assert_eq!(Clip::last(12., 30.), clip(12., 0., 12., 0.));
    assert!(Clip::last(600., 30.).is_last(30.));
    assert!(!Clip::last(600., 30.).is_last(60.));
}

#[test]
fn start_here_and_end_here_move_only_their_end() {
    let mut at = clip(600., 570., 600., 240.);
    assert_eq!(at.here(End::Start), Moved::One);
    assert_eq!((at.start, at.end), (240., 600.));
    at.head = 250.;
    assert_eq!(at.here(End::End), Moved::One);
    assert_eq!((at.start, at.end), (240., 250.));
}

#[test]
fn an_end_on_the_wrong_side_opens_the_other() {
    let mut at = clip(600., 100., 200., 300.);
    assert_eq!(at.here(End::Start), Moved::RanToEnd);
    assert_eq!((at.start, at.end), (300., 600.));
    at.head = 50.;
    assert_eq!(at.here(End::End), Moved::FromStart);
    assert_eq!((at.start, at.end), (0., 50.));
}

#[test]
fn a_clip_is_at_least_a_second() {
    let mut at = clip(600., 100., 200., 100.);
    assert_eq!(at.here(End::End), Moved::One);
    assert_eq!((at.start, at.end), (100., 101.));
    at.head = 600.;
    at.here(End::Start);
    assert_eq!((at.start, at.end), (599., 600.));
    at.set_end(End::Start, 700.);
    assert_eq!(at.length(), MIN_CLIP);
    at.set_end(End::End, -5.);
    assert_eq!(at.length(), MIN_CLIP);
    assert_eq!(at.head, at.end);
}

#[test]
fn ends_move_in_tenths_and_go_out_in_milliseconds() {
    let mut at = clip(600., 0., 600., 0.);
    at.set_end(End::Start, 4.3012);
    at.set_end(End::End, 14.749);
    assert_eq!(at.millis(), (4_300, 14_700));
}

#[test]
fn zoomed_out_leaves_a_gutter_at_each_side() {
    let whole = Window::whole(600., PX);
    assert!(close(whole.x_of(0., PX), GUTTER));
    assert!(close(whole.x_of(600., PX), PX - GUTTER));
    assert!(close(whole.time_at(GUTTER, PX), 0.));
}

#[test]
fn a_short_clip_is_fitted_and_a_long_one_gets_a_tenth() {
    let short = clip(600., 100., 120., 100.);
    assert_eq!(Window::zoom_in(&short, PX).width, 44.);
    let tiny = clip(600., 100., 101., 100.);
    assert_eq!(Window::zoom_in(&tiny, PX).width, 15.);
    let long = clip(600., 100., 400., 250.);
    let window = Window::zoom_in(&long, PX);
    assert_eq!(window.width, 60.);
    assert!(close(window.from + 30., 250.));
}

#[test]
fn zoom_around_an_end_keeps_it_where_it_was_unless_the_other_needs_room() {
    let whole = Window::whole(600., PX);
    let long = clip(600., 100., 400., 100.);
    let zoomed = whole.around(100., &long, PX);
    assert!(close(zoomed.x_of(100., PX), whole.x_of(100., PX)));
    let short = clip(600., 570., 600., 570.);
    let zoomed = whole.around(600., &short, PX);
    assert!(zoomed.x_of(570., PX) >= EDGE - 1e-6);
    assert!(zoomed.x_of(600., PX) <= PX - EDGE + 1e-6);
}

#[test]
fn a_drag_reframes_only_a_clip_too_small_or_near_a_side() {
    let fitted = Window::fit(&clip(600., 100., 140., 100.));
    let same = clip(600., 100., 138., 100.);
    assert_eq!(fitted.reframe(End::End, &same, PX), None);
    let smaller = clip(600., 100., 105., 100.);
    assert!(fitted.reframe(End::End, &smaller, PX).is_some());
    let outside = clip(600., 100., 180., 100.);
    assert!(fitted.reframe(End::End, &outside, PX).is_some());
    let long = clip(600., 100., 500., 100.);
    assert_eq!(fitted.reframe(End::End, &long, PX), None);
}

#[test]
fn the_glide_holds_a_moment_that_does_not_move() {
    let from = Window {
        from: 0.,
        width: 600.,
    };
    // 100 s is at the same x in both.
    let to = Window {
        from: 90.,
        width: 60.,
    };
    for k in [0., 0.1, 0.5, 0.9, 1.] {
        assert!(close(from.glide(&to, k).x_of(100., PX), 100.), "{k}");
    }
    assert_eq!(from.glide(&to, 0.), from);
    assert!(close(from.glide(&to, 1.).width, 60.));
}

#[test]
fn a_held_end_scrolls_on_faster_the_longer_and_stops_at_the_edge() {
    let window = Window {
        from: 300.,
        width: 60.,
    };
    let slow = window.scrolled(Side::Left, 0., 0., 0.016, 600., PX);
    let fast = window.scrolled(Side::Left, -40., 2., 0.016, 600., PX);
    assert!(fast.from < slow.from && slow.from < 300.);
    assert_eq!(slow.width, 60.);
    let mut at = window;
    for _ in 0..1000 {
        at = at.scrolled(Side::Left, -40., 3., 0.016, 600., PX);
    }
    assert!(close(at.from, -GUTTER / PX * 60.));
    for _ in 0..1000 {
        at = at.scrolled(Side::Right, PX + 40., 3., 0.016, 600., PX);
    }
    assert!(close(at.to(), 600. + GUTTER / PX * 60.));
}

#[test]
fn scrolling_needs_the_pointer_to_have_gone_that_way() {
    let at = clip(600., 100., 200., 100.);
    let side = |x, pressed| view::scroll_side(End::Start, x, pressed, &at, PX);
    assert_eq!(side(5., 100.), Some(Side::Left));
    assert_eq!(side(5., 2.), None);
    assert_eq!(side(100., 200.), None);
    let edge = clip(600., 0., 200., 0.);
    assert_eq!(view::scroll_side(End::Start, 5., 100., &edge, PX), None);
}

#[test]
fn the_bar_slides_the_window_and_taps_go_somewhere() {
    let max = 600.;
    let window = Window {
        from: 300.,
        width: 60.,
    };
    let (left, width) = map::view_box(&window, max, PX);
    assert!(close(left, 300.) && close(width, 60.));
    let grab = map::grab(&window, 340., max, PX);
    let slid = map::slid(&window, 140., grab, max, PX, PX);
    assert!(close(slid.from, 100.) && slid.width == 60.);
    let end = map::slid(&window, 5_000., 0., max, PX, PX);
    assert!(close(end.to(), 600. + GUTTER / PX * 60.));

    let short = clip(max, 100., 110., 100.);
    assert_eq!(map::tap(&window, &short, 105., PX), map::Tap::FitClip);
    assert_eq!(map::tap(&window, &short, 330., PX), map::Tap::Nothing);
    assert_eq!(map::tap(&window, &short, 500., PX), map::Tap::LookAt(500.));
    let long = clip(max, 100., 400., 100.);
    assert_eq!(map::tap(&window, &long, 200., PX), map::Tap::LookAt(200.));
}

#[test]
fn a_tiny_window_is_drawn_twenty_px_wide() {
    let window = Window {
        from: 1_195.,
        width: 5.,
    };
    let (left, width) = map::view_box(&window, 1_200., PX);
    assert_eq!((left, width), (580., 20.));
}

#[test]
fn the_words() {
    assert_eq!(words::time(246.), "4:06.0");
    assert_eq!(words::time(9.96), "0:10.0");
    assert_eq!(words::whole_time(600.), "10:00");
    assert_eq!(words::span(20.), "20 s");
    assert_eq!(words::span(10.4), "10.4 s");
    assert_eq!(words::span(60.), "1 min");
    assert_eq!(words::span(354.), "5 min 54 s");
    assert_eq!(words::ago(600., 600.), "the newest moment");
    assert_eq!(words::ago(246., 600.), "5 min 54 s ago");
    let at = clip(600., 240., 260., 240.);
    assert_eq!(words::head_value(&at), "4:00.0, 6 min ago, in your clip");
    assert_eq!(words::end_value(at.end, &at), "4:20.0, clip is 20 s");
    assert_eq!(words::shows(230., 252.), "The timeline shows 3:50 to 4:12");
}

#[test]
fn a_fresh_copy_keeps_the_moments_of_a_clip() {
    let clip = Clip {
        max: 600.,
        start: 240.,
        end: 250.,
        head: 245.,
    };
    // Twenty seconds more, the oldest twenty gone: the moments stand 20 s earlier.
    let moved = clip.moved(-20., 600.);
    assert_eq!((moved.start, moved.end, moved.head), (220., 230., 225.));
    // A longer copy with the same beginning: nothing moves.
    let moved = clip.moved(0., 640.);
    assert_eq!((moved.max, moved.start, moved.end), (640., 240., 250.));
    // What has gone is cut off, down to the shortest clip.
    let moved = clip.moved(-245., 600.);
    assert_eq!((moved.start, moved.end, moved.head), (0., 5., 0.));
    let moved = clip.moved(-400., 600.);
    assert_eq!((moved.start, moved.end), (0., 1.));
}
