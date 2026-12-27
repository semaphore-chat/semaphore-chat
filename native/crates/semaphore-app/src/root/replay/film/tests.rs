use super::*;
use core::prelude::v1::test;
use std::sync::Arc;

fn still(at_ms: u64) -> FilmStill {
    FilmStill {
        at_ms,
        width: 1,
        height: 1,
        bgra: Arc::from([0u8; 4]),
    }
}

fn arrive(strip: &mut Strip, at_ms: u64) {
    strip.take(ReplayOverviewUpdate::Still {
        index: 0,
        still: still(at_ms),
    });
}

fn times(strip: &Strip) -> Vec<u64> {
    strip.stills.iter().map(|(_, still)| still.at_ms).collect()
}

/// 24 s of replay with a still each second or so (1 s apart for 24 of them).
fn full(start_us: u64) -> Strip {
    let mut strip = Strip::after(None, start_us, 23_000);
    for index in (0..24).step_by(4).chain((0..24).filter(|i| i % 4 != 0)) {
        arrive(&mut strip, index * 1_000);
    }
    strip.take(ReplayOverviewUpdate::Loudness(
        (0..LOUDNESS_SLICES).map(|i| i as f32 / 400.).collect(),
    ));
    strip
}

#[test]
fn updates_in_any_order_end_in_the_order_of_time() {
    let mut strip = Strip::after(None, 0, 23_000);
    strip.take(ReplayOverviewUpdate::Loudness(vec![1.0; 4]));
    for at in [9_000, 0, 23_000, 4_000, 5_000] {
        arrive(&mut strip, at);
    }
    assert_eq!(times(&strip), [0, 4_000, 5_000, 9_000, 23_000]);
    assert_eq!(strip.overview().loudness, vec![1.0; 4]);
}

#[test]
fn a_newer_snapshot_keeps_what_it_still_holds_at_the_same_moments() {
    let old = full(10_000_000);
    // 5.5 s later, the same length.
    let strip = Strip::after(Some(&old), 15_500_000, 23_000);
    let kept = times(&strip);
    assert_eq!(kept.first(), Some(&500), "6 s of the old one, 5.5 s later");
    assert_eq!(kept.last(), Some(&17_500));
    assert_eq!(kept.len(), 18);
    // The loudness moved with them, and what is new is silent.
    let was = &old.loudness;
    assert_eq!(strip.loudness.len(), LOUDNESS_SLICES);
    assert!((strip.loudness[0] - was[96]).abs() < 0.01);
    assert_eq!(strip.loudness[399], 0.);
}

#[test]
fn an_earlier_start_shifts_the_other_way() {
    let old = full(10_000_000);
    let strip = Strip::after(Some(&old), 8_000_000, 23_000);
    assert_eq!(times(&strip).first(), Some(&2_000));
    assert_eq!(times(&strip).last(), Some(&23_000));
    assert_eq!(strip.loudness[0], 0.);
}

#[test]
fn new_stills_take_the_old_ones_places_one_by_one() {
    let old = full(10_000_000);
    let mut strip = Strip::after(Some(&old), 10_400_000, 23_000);
    let before = strip.stills.len();
    arrive(&mut strip, 1_000);
    // The old one at 0.6 s made way; the rest stay.
    assert_eq!(strip.stills.len(), before);
    assert_eq!(times(&strip)[..2], [1_000, 1_600]);
    for index in 0..24 {
        if index != 1 {
            arrive(&mut strip, index * 1_000);
        }
    }
    assert_eq!(
        times(&strip),
        (0..24).map(|i| i * 1_000).collect::<Vec<_>>()
    );
}

#[test]
fn a_snapshot_of_other_moments_keeps_nothing() {
    let old = full(10_000_000);
    let strip = Strip::after(Some(&old), 100_000_000, 23_000);
    assert!(strip.stills.is_empty());
    assert!(strip.loudness.iter().all(|level| *level == 0.));
}

#[test]
fn a_very_short_replay_keeps_all_its_stills() {
    let mut strip = Strip::after(None, 0, 1_000);
    // Pictures a second apart give a span under the length.
    for index in 0..24u64 {
        arrive(&mut strip, index * 700 / 23);
    }
    assert_eq!(strip.stills.len(), 24);
}
