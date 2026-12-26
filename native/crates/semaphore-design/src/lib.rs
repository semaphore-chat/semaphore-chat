//! The design system's tokens, palette derivation and icons, for the native UI.
//!
//! `type_scale` comes from the web client at the commit in `native/contract/PIN`, through
//! `tools/web-export/theme.test.ts` and `tools/gen-design`. Regenerate it with
//! `native/scripts/gen-design.sh`; never edit `src/type_scale.rs` by hand.
//!
//! `lounge` is generated from `design/tokens.json`, not from the web client at the pin.
//! `colour_params`, `themes` and the test-only `colour_vectors`, `custom_colour_vectors` and
//! `role_colour_vectors` are generated from `design/` by `design/gen/gen_tokens.py` too. `derive` is the hand-written palette derivation, a port of
//! `design/gen/colour_ref.py`.
//!
//! The test-only `behaviour_vectors` holds the shared behaviour vectors from `design/behaviour/`,
//! as canonical JSON strings, for the behaviour reducers' ports to be tested against.
//!
//! `people` is a person's avatar colour from their id and the readable-ink search for a data
//! colour (ports of `frontend/src/kit/theme/{personColour,readable}.ts`).
//!
//! `role_colour` is a community role's name colour, made readable on the viewer's palette.
//!
//! `lounge_icons` is the shared Lucide set from `design/icons/icons.json`, with one SVG asset per
//! icon below `assets/lucide/`. It is the only icon set the desktop draws.
//!
//! `chat` holds the chat pieces' pure rules (ports of `frontend/src/kit/chat/*.ts`).
//!
//! No dependencies, and no GPUI: this is the data, not the mapping onto a renderer (see unit U8).

pub mod behaviour;
#[cfg(test)]
mod behaviour_vectors;
pub mod chat;
#[cfg(test)]
mod chat_tests;
pub mod colour_params;
#[cfg(test)]
mod colour_vectors;
#[cfg(test)]
mod custom_colour_vectors;
pub mod derive;
#[cfg(test)]
mod derive_tests;
pub mod lounge;
pub mod lounge_icons;
#[cfg(test)]
mod lounge_icons_tests;
#[cfg(test)]
mod lounge_tests;
pub mod people;
#[cfg(test)]
mod people_tests;
pub mod role_colour;
#[cfg(test)]
mod role_colour_tests;
#[cfg(test)]
mod role_colour_vectors;
pub mod themes;
pub mod type_scale;

pub use derive::{
    CustomPalette, Intensity, Mode, Moved, Palette, Shade, derive_custom, derive_palette,
    parse_base,
};
pub use lounge_icons::LoungeIcon;
pub use people::{Readable, person_colour, readable_background};
pub use role_colour::role_colour;
pub use themes::{NamedTheme, THEMES};

/// A colour as the web resolves it, packed `0xRRGGBBAA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba(pub u32);
