//! The floating call card: its geometry and words (pure), and what it draws, asks for and does
//! under the pointer and the keys; and the call surface beside it.

use super::super::{SurfaceTile, shows_surface_beside_card};
use super::*;
use crate::dms::rig::{Rig, rig};
use crate::voice::TileDemand;
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use std::cell::RefCell;
use std::rc::Rc;

const AREA: (f32, f32) = (1200., 800.);

// ---------------------------------------------------------------------------------------------
// Geometry and words

#[test]
fn the_card_sits_in_its_corner_clear_of_the_composer() {
    let width = 320.;
    let height = card_height(width);
    assert_eq!(height, (320. - 10.) * 9. / 16. + 28. + 10.);
    assert_eq!(
        card_origin(CardCorner::TopLeft, (width, height), AREA),
        (16., 16.),
        "the margin from the edges"
    );
    let (x, y) = card_origin(CardCorner::BottomRight, (width, height), AREA);
    assert_eq!(x, 1200. - 16. - 320.);
    assert!(
        y + height <= 800. - 64.,
        "the bottom corners clear the composer's row"
    );
}

#[test]
fn a_card_snaps_to_the_quarter_its_centre_is_in() {
    assert_eq!(nearest_corner((100., 100.), AREA), CardCorner::TopLeft);
    assert_eq!(nearest_corner((900., 100.), AREA), CardCorner::TopRight);
    assert_eq!(nearest_corner((100., 700.), AREA), CardCorner::BottomLeft);
    assert_eq!(nearest_corner((601., 401.), AREA), CardCorner::BottomRight);
}

#[test]
fn the_width_keeps_to_its_bounds_and_the_window() {
    assert_eq!(fit_width(100., AREA), Some(CARD_MIN_WIDTH));
    assert_eq!(fit_width(900., AREA), Some(CARD_MAX_WIDTH));
    assert_eq!(fit_width(400., AREA), Some(400.));
    // A short window: the card's height bounds its width.
    let short = max_width((1200., 380.)).expect("fits");
    assert!((CARD_MIN_WIDTH..CARD_MAX_WIDTH).contains(&short));
    let (_, y) = card_origin(CardCorner::TopLeft, card_size(short, false), (1200., 380.));
    assert!(y + card_height(short) <= 380.);
    assert_eq!(
        max_width((250., 800.)),
        None,
        "too narrow for the narrowest card"
    );
    assert_eq!(max_width((1200., 250.)), None, "too short");
}

#[test]
fn the_handle_grows_the_card_into_the_window() {
    assert_eq!(resized(320., CardCorner::BottomRight, -40.), 360.);
    assert_eq!(resized(320., CardCorner::TopLeft, 40.), 360.);
    assert_eq!(resized(320., CardCorner::TopRight, 40.), 280.);
}

#[test]
fn arrows_go_to_the_corner_that_way() {
    use CardCorner::*;
    assert_eq!(BottomRight.toward(Toward::Left), BottomLeft);
    assert_eq!(BottomRight.toward(Toward::Up), TopRight);
    assert_eq!(BottomRight.toward(Toward::Right), BottomRight);
    assert_eq!(TopLeft.toward(Toward::Down), BottomLeft);
    for corner in CardCorner::ALL {
        assert_eq!(CardCorner::from_key(corner.key()), Some(corner));
    }
    assert_eq!(CardCorner::from_key("middle"), None);
}

fn stream(kind: TileKind, audio_muted: Option<bool>) -> CardStream {
    CardStream {
        sid: "s1".into(),
        name: "dropbear".into(),
        kind,
        speaking: false,
        audio_muted,
    }
}

fn model(kind: TileKind, audio_muted: Option<bool>, always: bool) -> CallCardModel {
    CallCardModel {
        stream: stream(kind, audio_muted),
        room: "Squad Up".into(),
        count: 4,
        reconnecting: false,
        always_show_controls: always,
    }
}

#[test]
fn the_card_names_the_stream_and_the_call() {
    assert_eq!(
        card_label(&stream(TileKind::Screen, None)),
        "dropbear \u{b7} Screen"
    );
    assert_eq!(
        card_label(&stream(TileKind::Camera, None)),
        "dropbear \u{b7} Camera"
    );
    let mut call = model(TileKind::Screen, None, false);
    assert_eq!(card_footer(&call), "Squad Up \u{b7} 4 in call");
    call.reconnecting = true;
    assert_eq!(card_footer(&call), "Reconnecting\u{2026}");
}

#[test]
fn the_surface_beside_the_card_keeps_only_what_is_left() {
    let tile = |id: &str, watched| SurfaceTile {
        id: id.into(),
        name: id.into(),
        kind: TileKind::Screen,
        watched,
        speaking: false,
    };
    assert!(!shows_surface_beside_card(&[tile("a", true)], false));
    assert!(shows_surface_beside_card(&[tile("a", true)], true));
    assert!(shows_surface_beside_card(
        &[tile("a", true), tile("b", false)],
        false
    ));
    assert!(shows_surface_beside_card(
        &[tile("a", true), tile("b", true)],
        false
    ));
}

// ---------------------------------------------------------------------------------------------
// The card in a window

type Log = Rc<RefCell<Vec<TileDemand>>>;

struct CardHost {
    card: Entity<CallCard>,
}

impl EventEmitter<CallCardEvent> for CardHost {}

impl Render for CardHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().child(self.card.clone())
    }
}

fn card_rig(
    cx: &mut TestAppContext,
    model: CallCardModel,
    place: CardPlace,
) -> (Rig<CardHost, CallCardEvent>, Log) {
    let log: Log = Rc::default();
    let shared = log.clone();
    let rig = rig(cx, AREA.0, move |_, cx| {
        let demands = Rc::new(move |list: Vec<TileDemand>| *shared.borrow_mut() = list);
        let card = cx.new(|cx| CallCard::new(model, place, None, demands, cx));
        cx.subscribe(&card, |_, _, event: &CallCardEvent, cx| {
            cx.emit(event.clone())
        })
        .detach();
        CardHost { card }
    });
    // The first frame measures the area; the second draws the card.
    rig.with(cx, |_, _, _| ());
    (rig, log)
}

fn bounds(rig: &Rig<CardHost, CallCardEvent>, cx: &mut TestAppContext, id: &str) -> Bounds<Pixels> {
    let id = id.to_owned();
    rig.with(cx, move |_, window, _| window.find(id).bounds())
}

#[gpui_kit::test]
fn the_card_asks_for_its_stream_at_its_size(cx: &mut TestAppContext) {
    let (rig, log) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    let card = bounds(&rig, cx, "call-card");
    assert_eq!(f32::from(card.size.width), CARD_DEFAULT_WIDTH);
    let (x, y) = card_origin(
        CardCorner::BottomRight,
        card_size(CARD_DEFAULT_WIDTH, false),
        AREA,
    );
    assert_eq!((f32::from(card.origin.x), f32::from(card.origin.y)), (x, y));
    let asked = log.borrow().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].track_sid, "s1");
    assert!(!asked[0].focused, "never the focused share's top layer");
    let tile = bounds(&rig, cx, "call-card-tile");
    let scale = rig.with(cx, |_, window, _| window.scale_factor());
    assert_eq!(
        asked[0].width_px,
        (f32::from(tile.size.width) * scale) as u32,
        "the card's picture, in physical pixels"
    );
    assert_eq!(
        f32::from(tile.size.width),
        CARD_DEFAULT_WIDTH - 2. * CARD_INSET
    );
    let card = bounds(&rig, cx, "call-card");
    assert!((f32::from(card.size.height) - card_height(CARD_DEFAULT_WIDTH)).abs() <= 0.5);
}

#[gpui_kit::test]
fn the_buttons_show_on_hover_and_do_what_they_say(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, Some(false), false),
        CardPlace::default(),
    );
    assert!(!rig.has(cx, "call-card-open"), "hidden until hovered");
    rig.with(cx, |_, window, cx| window.hover("call-card", cx));
    assert!(rig.has(cx, "call-card-open"));
    rig.click(cx, "call-card-mute");
    rig.click(cx, "call-card-open");
    rig.click(cx, "call-card-stop");
    assert_eq!(
        rig.events(),
        [
            CallCardEvent::ToggleMute,
            CallCardEvent::Open,
            CallCardEvent::StopWatching
        ]
    );
}

#[gpui_kit::test]
fn only_a_share_with_audio_can_be_muted(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, None, true),
        CardPlace::default(),
    );
    assert!(rig.has(cx, "call-card-stop"));
    assert!(!rig.has(cx, "call-card-mute"));
}

#[gpui_kit::test]
fn a_double_click_opens_the_call_view(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    rig.with(cx, |_, window, cx| {
        window.double_click("call-card-tile", cx)
    });
    assert_eq!(rig.events(), [CallCardEvent::Open]);
}

#[gpui_kit::test]
fn a_drag_snaps_to_the_nearest_corner(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    let card = bounds(&rig, cx, "call-card");
    let from = card.center();
    let to = point(px(300.), px(200.));
    rig.with(cx, move |_, window, cx| window.drag(from, to, cx));
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::TopLeft,
            width: CARD_DEFAULT_WIDTH,
            ..CardPlace::default()
        })]
    );
    let card = bounds(&rig, cx, "call-card");
    assert_eq!(
        (f32::from(card.origin.x), f32::from(card.origin.y)),
        (CARD_MARGIN, CARD_MARGIN)
    );
    // A short move is no drag: it stays.
    rig.clear();
    let from = card.center();
    rig.with(cx, move |_, window, cx| {
        window.drag(from, point(from.x + px(2.), from.y), cx)
    });
    assert_eq!(rig.events(), []);
}

#[gpui_kit::test]
fn the_handle_resizes_within_bounds(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    let handle = bounds(&rig, cx, "call-card-resize").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(handle, point(handle.x - px(80.), handle.y - px(45.)), cx)
    });
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::BottomRight,
            width: CARD_DEFAULT_WIDTH + 80.,
            ..CardPlace::default()
        })]
    );
    rig.clear();
    let handle = bounds(&rig, cx, "call-card-resize").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(handle, point(handle.x - px(900.), handle.y), cx)
    });
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::BottomRight,
            width: CARD_MAX_WIDTH,
            ..CardPlace::default()
        })]
    );
}

#[gpui_kit::test]
fn keys_move_resize_and_open_it(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    rig.with(cx, |host, window, cx| {
        let focus = host.read(cx).card.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    for key in ["left", "up", "=", "-", "-", "enter"] {
        rig.with(cx, move |_, window, cx| window.press(key, cx));
    }
    let placed = |corner, width| {
        CallCardEvent::Placed(CardPlace {
            corner,
            width,
            ..CardPlace::default()
        })
    };
    assert_eq!(
        rig.events(),
        [
            placed(CardCorner::BottomLeft, CARD_DEFAULT_WIDTH),
            placed(CardCorner::TopLeft, CARD_DEFAULT_WIDTH),
            placed(CardCorner::TopLeft, CARD_DEFAULT_WIDTH + CARD_STEP),
            placed(CardCorner::TopLeft, CARD_DEFAULT_WIDTH),
            placed(CardCorner::TopLeft, CARD_DEFAULT_WIDTH - CARD_STEP),
            CallCardEvent::Open,
        ]
    );
}

#[gpui_kit::test]
fn a_saved_place_is_where_it_draws(cx: &mut TestAppContext) {
    let place = CardPlace {
        corner: CardCorner::TopRight,
        width: 1000.,
        ..CardPlace::default()
    };
    let (rig, _) = card_rig(cx, model(TileKind::Camera, None, false), place);
    let card = bounds(&rig, cx, "call-card");
    assert_eq!(f32::from(card.size.width), CARD_MAX_WIDTH, "bounded");
    assert_eq!(
        f32::from(card.origin.x),
        AREA.0 - CARD_MARGIN - CARD_MAX_WIDTH
    );
}

/// A button's press is no drag, and a drag that a button's click ends still ends: after Open, the
/// next press on Stop watching works (it didn't once: the click stopped the drag's release).
#[gpui_kit::test]
fn the_buttons_keep_working_after_a_move(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, None, false),
        CardPlace::default(),
    );
    let from = bounds(&rig, cx, "call-card").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(from, point(px(300.), px(200.)), cx)
    });
    rig.with(cx, |_, window, cx| window.hover("call-card", cx));
    rig.click(cx, "call-card-open");
    rig.with(cx, |_, window, cx| window.hover("call-card", cx));
    rig.click(cx, "call-card-stop");
    assert_eq!(
        rig.events(),
        [
            CallCardEvent::Placed(CardPlace {
                corner: CardCorner::TopLeft,
                width: CARD_DEFAULT_WIDTH,
                ..CardPlace::default()
            }),
            CallCardEvent::Open,
            CallCardEvent::StopWatching,
        ]
    );
}

#[test]
fn the_bottom_left_corner_stays_above_the_call_slot() {
    let width = CARD_DEFAULT_WIDTH;
    // The slot's top 300 px above the foot (a two-row bar and surface rows).
    let clear = BottomClear::over_call_slot(300.);
    let (_, y) = card_origin_clear(CardCorner::BottomLeft, card_size(width, false), AREA, clear);
    assert!(y + card_height(width) <= AREA.1 - 300.);
    let (_, right) = card_origin_clear(
        CardCorner::BottomRight,
        card_size(width, false),
        AREA,
        clear,
    );
    assert_eq!(
        right,
        card_origin(CardCorner::BottomRight, card_size(width, false), AREA).1,
        "the right keeps the composer's clearance"
    );
    // A slot taller than the room left: the card stops at the top margin.
    let (_, y) = card_origin_clear(
        CardCorner::BottomLeft,
        card_size(width, false),
        AREA,
        BottomClear::over_call_slot(790.),
    );
    assert_eq!(y, CARD_MARGIN);
    // A short slot never goes under the composer's clearance.
    assert_eq!(BottomClear::over_call_slot(10.).left, CARD_BOTTOM_CLEAR);
}

/// The positions a drag began at are another zoom's: it ends, and the card stays put.
#[gpui_kit::test]
fn a_zoom_ends_the_drag(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    let dragging = |rig: &Rig<CardHost, CallCardEvent>, cx: &mut TestAppContext| {
        rig.with(cx, |host, _, cx| host.read(cx).card.read(cx).drag.is_some())
    };
    rig.with(cx, |host, _, cx| {
        host.read(cx).card.clone().update(cx, |card, cx| {
            card.start_drag(DragKind::Move, point(px(900.), px(600.)), cx);
            card.drag_to(point(px(500.), px(300.)), cx);
        })
    });
    assert!(dragging(&rig, cx));
    rig.with(cx, |_, window, cx| window.set_ui_zoom(1.5, cx));
    assert!(!dragging(&rig, cx));
    assert_eq!(rig.events(), []);
}

/// A card that stops being drawn mid-drag (or whose stream changes) comes back still: no drag
/// following the pointer, no buttons forced up.
#[gpui_kit::test]
fn a_hidden_card_or_a_new_stream_ends_the_drag(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    let press = |rig: &Rig<CardHost, CallCardEvent>, cx: &mut TestAppContext| {
        rig.with(cx, |host, _, cx| {
            host.read(cx).card.clone().update(cx, |card, cx| {
                card.hovered = true;
                card.start_drag(DragKind::Move, point(px(900.), px(600.)), cx);
                card.drag_to(point(px(500.), px(300.)), cx);
            })
        });
    };
    let still = |rig: &Rig<CardHost, CallCardEvent>, cx: &mut TestAppContext| {
        rig.with(cx, |host, _, cx| {
            let card = host.read(cx).card.read(cx);
            card.drag.is_none() && !card.hovered
        })
    };
    press(&rig, cx);
    assert!(!still(&rig, cx));
    rig.with(cx, |host, _, cx| {
        host.read(cx)
            .card
            .clone()
            .update(cx, |card, cx| card.reset_transient(cx))
    });
    assert!(still(&rig, cx), "reset when it stops being drawn");
    press(&rig, cx);
    rig.with(cx, |host, _, cx| {
        host.read(cx).card.clone().update(cx, |card, cx| {
            let mut next = model(TileKind::Camera, None, false);
            next.stream.sid = "s2".into();
            card.set_model(next, cx);
        })
    });
    assert!(still(&rig, cx), "a new stream");
    assert_eq!(rig.events(), [], "nothing placed");
}

#[gpui_kit::test]
fn modified_keys_are_not_the_cards(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    rig.with(cx, |host, window, cx| {
        let focus = host.read(cx).card.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    for key in ["ctrl-left", "alt-up", "shift-left", "ctrl-=", "ctrl-enter"] {
        rig.with(cx, move |_, window, cx| window.press(key, cx));
    }
    assert_eq!(rig.events(), []);
}

/// Bottom left, the resize handle takes the top right corner: the buttons keep clear of it.
#[gpui_kit::test]
fn the_handle_never_covers_a_button(cx: &mut TestAppContext) {
    for corner in CardCorner::ALL {
        let (rig, _) = card_rig(
            cx,
            model(TileKind::Screen, Some(false), true),
            CardPlace {
                corner,
                width: CARD_MIN_WIDTH,
                ..CardPlace::default()
            },
        );
        let handle = bounds(&rig, cx, "call-card-resize");
        for button in [
            "call-card-mute",
            "call-card-minimise",
            "call-card-open",
            "call-card-stop",
        ] {
            let button_bounds = bounds(&rig, cx, button);
            assert!(
                !handle.intersects(&button_bounds),
                "{corner:?}: the handle covers {button}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Minimised: the pill

fn pill_place(corner: CardCorner) -> CardPlace {
    CardPlace {
        corner,
        minimised: true,
        ..CardPlace::default()
    }
}

/// Geometry takes the size of what it places: a pill sits in its corner at its own size.
#[test]
fn a_pill_sits_in_its_corner_at_its_own_size() {
    let pill = card_size(CARD_DEFAULT_WIDTH, true);
    assert_eq!(pill, (PILL_WIDTH, PILL_HEIGHT));
    assert_eq!(
        card_size(CARD_DEFAULT_WIDTH, false),
        (CARD_DEFAULT_WIDTH, card_height(CARD_DEFAULT_WIDTH))
    );
    assert_eq!(
        card_origin(CardCorner::TopRight, pill, AREA),
        (AREA.0 - CARD_MARGIN - PILL_WIDTH, CARD_MARGIN)
    );
    let (x, y) = card_origin(CardCorner::BottomLeft, pill, AREA);
    assert_eq!(x, CARD_MARGIN);
    assert_eq!(
        y,
        (AREA.1 - CARD_BOTTOM_CLEAR - PILL_HEIGHT).round(),
        "the pill's foot clears the composer like the card's"
    );
}

#[gpui_kit::test]
fn minimise_makes_a_pill_that_asks_for_no_picture(cx: &mut TestAppContext) {
    let (rig, log) = card_rig(
        cx,
        model(TileKind::Screen, Some(false), true),
        CardPlace::default(),
    );
    assert_eq!(log.borrow().len(), 1, "the card asks for its picture");
    rig.click(cx, "call-card-minimise");
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(pill_place(CardCorner::BottomRight))]
    );
    assert!(!rig.has(cx, "call-card"), "the card is gone");
    assert!(rig.has(cx, "call-card-pill"));
    let pill = bounds(&rig, cx, "call-card-pill");
    assert_eq!(
        (f32::from(pill.size.width), f32::from(pill.size.height)),
        (PILL_WIDTH, PILL_HEIGHT)
    );
    let (x, y) = card_origin(CardCorner::BottomRight, (PILL_WIDTH, PILL_HEIGHT), AREA);
    assert_eq!((f32::from(pill.origin.x), f32::from(pill.origin.y)), (x, y));
    assert!(
        log.borrow().is_empty(),
        "the stream's picture is given back: an empty list, and nothing else said (no stop)"
    );
    rig.clear();
    rig.click(cx, "call-card-expand");
    assert_eq!(rig.events(), [CallCardEvent::Placed(CardPlace::default())]);
    assert!(rig.has(cx, "call-card") && !rig.has(cx, "call-card-pill"));
    assert_eq!(log.borrow().len(), 1, "expanded: it asks again");
}

#[gpui_kit::test]
fn a_saved_minimised_card_starts_as_a_pill(cx: &mut TestAppContext) {
    let (rig, log) = card_rig(
        cx,
        model(TileKind::Camera, Some(true), false),
        pill_place(CardCorner::TopLeft),
    );
    assert!(rig.has(cx, "call-card-pill") && !rig.has(cx, "call-card"));
    assert!(log.borrow().is_empty());
    assert!(rig.has(cx, "call-card-pill-muted"), "its sound is off");
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, Some(false), false),
        pill_place(CardCorner::TopLeft),
    );
    assert!(!rig.has(cx, "call-card-pill-muted"), "its sound is on");
}

#[gpui_kit::test]
fn a_click_or_enter_expands_the_pill(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        pill_place(CardCorner::BottomRight),
    );
    rig.click(cx, "call-card-pill");
    assert_eq!(rig.events(), [CallCardEvent::Placed(CardPlace::default())]);
    // The pill again, then its key.
    rig.clear();
    rig.click(cx, "call-card-minimise");
    rig.with(cx, |host, window, cx| {
        let focus = host.read(cx).card.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    rig.clear();
    rig.with(cx, |_, window, cx| window.press("enter", cx));
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace::default())],
        "Enter expands it, and opens nothing"
    );
}

#[gpui_kit::test]
fn the_pill_takes_the_arrow_keys_but_not_plus_and_minus(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        pill_place(CardCorner::BottomRight),
    );
    rig.with(cx, |host, window, cx| {
        let focus = host.read(cx).card.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    for key in ["=", "-", "+", "left", "up"] {
        rig.with(cx, move |_, window, cx| window.press(key, cx));
    }
    assert_eq!(
        rig.events(),
        [
            CallCardEvent::Placed(pill_place(CardCorner::BottomLeft)),
            CallCardEvent::Placed(pill_place(CardCorner::TopLeft)),
        ],
        "+ and - do nothing; the arrows move it and it stays a pill"
    );
    let pill = bounds(&rig, cx, "call-card-pill");
    assert_eq!(
        (f32::from(pill.origin.x), f32::from(pill.origin.y)),
        (CARD_MARGIN, CARD_MARGIN)
    );
}

#[gpui_kit::test]
fn the_pill_drags_to_a_corner_and_a_drag_is_no_click(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        pill_place(CardCorner::BottomRight),
    );
    let from = bounds(&rig, cx, "call-card-pill").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(from, point(px(300.), px(200.)), cx)
    });
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(pill_place(CardCorner::TopLeft))],
        "moved, still a pill, not expanded by the release"
    );
    let pill = bounds(&rig, cx, "call-card-pill");
    assert_eq!(
        (f32::from(pill.origin.x), f32::from(pill.origin.y)),
        (CARD_MARGIN, CARD_MARGIN)
    );
    // A press that never moved is a click: it expands.
    rig.clear();
    rig.click(cx, "call-card-pill");
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::TopLeft,
            ..CardPlace::default()
        })]
    );
}

/// A drag of the pill shows pill-sized dashed outlines: it is still a pill while it moves.
#[gpui_kit::test]
fn the_dashed_outlines_are_pill_sized_while_it_drags(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        pill_place(CardCorner::BottomRight),
    );
    rig.with(cx, |host, _, cx| {
        host.read(cx)
            .card
            .clone()
            .update(cx, |card, cx| card.preview_move((-300., -200.), cx))
    });
    let outline = bounds(&rig, cx, "call-card-corner-top-left");
    assert_eq!(
        (
            f32::from(outline.size.width),
            f32::from(outline.size.height)
        ),
        (PILL_WIDTH, PILL_HEIGHT)
    );
}

#[gpui_kit::test]
fn a_double_click_on_the_pill_does_not_reach_the_card_beneath(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        pill_place(CardCorner::BottomRight),
    );
    rig.with(cx, |_, window, cx| {
        window.double_click("call-card-pill", cx)
    });
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace::default())],
        "the second click must not open the call view"
    );
    assert!(rig.has(cx, "call-card") && !rig.has(cx, "call-card-pill"));
}

#[gpui_kit::test]
fn a_double_click_on_expand_does_not_stop_watching(cx: &mut TestAppContext) {
    let (rig, log) = card_rig(
        cx,
        model(TileKind::Screen, None, true),
        pill_place(CardCorner::TopRight),
    );
    rig.with(cx, |_, window, cx| {
        window.double_click("call-card-expand", cx)
    });
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::TopRight,
            ..CardPlace::default()
        })],
        "the second click must not press Stop watching"
    );
    assert_eq!(log.borrow().len(), 1, "the stream is still watched");
    rig.clear();
    rig.click(cx, "call-card-stop");
    assert_eq!(rig.events(), [CallCardEvent::StopWatching]);
    rig.clear();
    rig.with(cx, |_, window, cx| {
        window.double_click("call-card-tile", cx)
    });
    assert_eq!(rig.events(), [CallCardEvent::Open]);
}

#[gpui_kit::test]
fn minimise_and_expand_keep_the_keyboard_focus(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, None, true),
        CardPlace::default(),
    );
    rig.with(cx, |host, window, cx| {
        let focus = host.read(cx).card.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    rig.with(cx, |_, window, cx| {
        let mut tabs = 0;
        while window.find("call-card-minimise").focused() != Some(true) {
            window.press("tab", cx);
            tabs += 1;
            assert!(tabs < 5, "Tab reaches Minimise");
        }
        window.press("enter", cx);
    });
    assert!(rig.has(cx, "call-card-pill"));
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(pill_place(CardCorner::BottomRight))]
    );
    assert!(
        rig.with(cx, |host, window, cx| {
            host.read(cx).card.read(cx).focus.is_focused(window)
        }),
        "the pill keeps the focus"
    );
    rig.with(cx, |_, window, cx| window.press("enter", cx));
    assert_eq!(
        rig.events(),
        [
            CallCardEvent::Placed(pill_place(CardCorner::BottomRight)),
            CallCardEvent::Placed(CardPlace::default()),
        ]
    );
    assert!(rig.has(cx, "call-card"));
}

#[gpui_kit::test]
fn expanding_from_the_keyboard_leaves_the_card_focused(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, None, false),
        pill_place(CardCorner::BottomRight),
    );
    rig.with(cx, |host, window, cx| {
        let focus = host.read(cx).card.read(cx).focus.clone();
        window.focus(&focus, cx);
        let mut tabs = 0;
        while window.find("call-card-expand").focused() != Some(true) {
            window.press("tab", cx);
            tabs += 1;
            assert!(tabs < 5, "Tab reaches Expand");
        }
        window.press("enter", cx);
    });
    assert_eq!(rig.events(), [CallCardEvent::Placed(CardPlace::default())]);
    assert!(
        rig.with(cx, |host, window, cx| {
            host.read(cx).card.read(cx).focus.is_focused(window)
        }),
        "the expanded card has focus"
    );
}

#[gpui_kit::test]
fn a_minimised_card_never_takes_focus_by_itself(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        pill_place(CardCorner::TopLeft),
    );
    let elsewhere = cx.update(|cx| cx.focus_handle());
    rig.with(cx, |host, window, cx| {
        assert!(!host.read(cx).card.read(cx).focus.is_focused(window));
        window.focus(&elsewhere, cx);
        host.read(cx).card.clone().update(cx, |card, cx| {
            let mut next = model(TileKind::Camera, None, false);
            next.stream.sid = "s2".into();
            card.set_model(next, cx);
            card.set_place(pill_place(CardCorner::BottomRight), cx);
        });
        assert!(elsewhere.is_focused(window), "the message box keeps focus");
        assert!(!host.read(cx).card.read(cx).focus.is_focused(window));
    });
}

#[gpui_kit::test]
fn a_pill_drag_keeps_the_cards_width_for_a_later_expand(cx: &mut TestAppContext) {
    let wide = CardPlace {
        width: CARD_MAX_WIDTH,
        ..CardPlace::default()
    };
    let (rig, _) = card_rig(cx, model(TileKind::Screen, None, true), wide);
    rig.click(cx, "call-card-minimise");
    rig.clear();
    cx.simulate_window_resize(rig.window, size(px(400.), px(800.)));
    rig.with(cx, |_, _, _| ());
    let from = bounds(&rig, cx, "call-card-pill").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(from, point(px(100.), px(100.)), cx)
    });
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::TopLeft,
            width: CARD_MAX_WIDTH,
            minimised: true,
        })],
        "the pill's drag keeps the width"
    );
    rig.clear();
    cx.simulate_window_resize(rig.window, size(px(AREA.0), px(AREA.1)));
    rig.with(cx, |_, _, _| ());
    rig.click(cx, "call-card-expand");
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::TopLeft,
            width: CARD_MAX_WIDTH,
            minimised: false,
        })]
    );
    let card = bounds(&rig, cx, "call-card");
    assert_eq!(f32::from(card.size.width), CARD_MAX_WIDTH);
}

#[gpui_kit::test]
fn a_drag_does_not_swallow_the_next_space_on_the_pill(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, None, true),
        CardPlace::default(),
    );
    let from = bounds(&rig, cx, "call-card").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(from, point(px(300.), px(200.)), cx)
    });
    rig.click(cx, "call-card-minimise");
    rig.clear();
    rig.with(cx, |_, window, cx| window.press("space", cx));
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::TopLeft,
            ..CardPlace::default()
        })],
        "Space expands the pill"
    );
}

#[gpui_kit::test]
fn expanding_by_keyboard_does_not_keep_the_controls_up(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, None, false),
        CardPlace::default(),
    );
    rig.with(cx, |_, window, cx| window.hover("call-card", cx));
    assert!(rig.has(cx, "call-card-open"), "hovered: the controls show");
    rig.click(cx, "call-card-minimise");
    rig.with(cx, |_, window, cx| window.press("enter", cx));
    let elsewhere = cx.update(|cx| cx.focus_handle());
    rig.with(cx, |_, window, cx| window.focus(&elsewhere, cx));
    assert!(rig.has(cx, "call-card"));
    assert!(!rig.has(cx, "call-card-open"), "the stale hover is gone");
}
