//! `role_colour` against the shared vectors, and its contrast promise.

use crate::derive::contrast_ratio;
use crate::role_colour_vectors::VECTORS;
use crate::{Mode, derive_palette, parse_base, role_colour};

#[test]
fn every_shared_vector_matches_and_reads_on_every_surface() {
    assert_eq!(VECTORS.len(), 36);
    for &(base, mode, intensity, colours) in VECTORS {
        let palette = derive_palette(parse_base(base).expect("#rrggbb"), mode, intensity);
        assert_eq!(colours.len(), 20);
        for &(stored, want) in colours {
            let got = role_colour(stored, &palette, mode).expect("#rrggbb");
            assert_eq!(got.0, want, "{stored} on {base} {mode:?} {intensity:?}");
            for under in [palette.ground, palette.surface, palette.fill] {
                assert!(
                    contrast_ratio(got, under) >= 4.5,
                    "{stored} on {base} {mode:?}"
                );
            }
        }
    }
}

#[test]
fn bad_input_gives_nothing() {
    let palette = derive_palette(
        parse_base("#8E75FF").expect("#rrggbb"),
        Mode::Dark,
        crate::Intensity::Minimal,
    );
    for bad in [
        "",
        "#fff",
        "red",
        "#12345g",
        "#8E75FF00",
        "8E75FF",
        " #8E75FF",
    ] {
        assert_eq!(role_colour(bad, &palette, Mode::Dark), None, "{bad:?}");
    }
}
