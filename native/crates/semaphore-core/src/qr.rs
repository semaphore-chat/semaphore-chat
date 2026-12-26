//! A text as the modules of a QR code. What is encoded can be a secret (a sign-in link), so nothing
//! here logs it, and [`Pattern`]'s `Debug` shows only its size.

use qrcodegen::{QrCode, QrCodeEcc};

/// A code's modules, without the quiet zone the client draws round them.
#[derive(Clone, PartialEq, Eq)]
pub struct Pattern {
    side: usize,
    dark: Vec<bool>,
}

impl Pattern {
    /// Modules along one side: 21 to 177.
    pub fn side(&self) -> usize {
        self.side
    }

    /// Whether the module in column `x`, row `y` is dark. Outside the code it is light.
    pub fn dark(&self, x: usize, y: usize) -> bool {
        x < self.side && y < self.side && self.dark[y * self.side + x]
    }
}

impl std::fmt::Debug for Pattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pattern")
            .field("side", &self.side)
            .finish_non_exhaustive()
    }
}

/// `text` at error correction M (or higher where it costs no size). `None` for an empty text and for
/// one too long for any code.
pub fn encode(text: &str) -> Option<Pattern> {
    if text.is_empty() {
        return None;
    }
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let side = usize::try_from(code.size()).ok()?;
    let dark = (0..code.size())
        .flat_map(|y| (0..code.size()).map(move |x| (x, y)))
        .map(|(x, y)| code.get_module(x, y))
        .collect();
    Some(Pattern { side, dark })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str =
        "https://chat.example.com/#/link?v=1&s=Zk3qP9sVbN1xT7mR4cW8yH2jL6dF0aGeUiOoKtBnQwE";

    #[test]
    fn a_link_gives_the_librarys_modules() {
        let pattern = encode(LINK).expect("a code");
        let code = QrCode::encode_text(LINK, QrCodeEcc::Medium).expect("a code");
        assert_eq!(pattern.side(), code.size() as usize);
        for y in 0..pattern.side() {
            for x in 0..pattern.side() {
                assert_eq!(pattern.dark(x, y), code.get_module(x as i32, y as i32));
            }
        }
        // A finder pattern's corner, and nothing outside the code.
        assert!(pattern.dark(0, 0));
        assert!(!pattern.dark(pattern.side(), 0));
        assert!(!pattern.dark(0, pattern.side()));
    }

    #[test]
    fn an_empty_or_too_long_text_has_no_code() {
        assert_eq!(encode(""), None);
        assert_eq!(encode(&"a".repeat(3000)), None);
        assert!(encode(&"a".repeat(2048)).is_some());
    }

    #[test]
    fn debug_shows_no_modules() {
        let pattern = encode(LINK).expect("a code");
        assert_eq!(
            format!("{pattern:?}"),
            format!("Pattern {{ side: {}, .. }}", pattern.side())
        );
    }
}
