//! 3.2: the state comes back from a change only by saving it.

use super::State;
use std::fmt;

/// A changed state that is not saved yet, with what the change answered. Meanwhile nothing can
/// be sent.
#[must_use]
pub struct Unsaved<T> {
    pub(super) state: State,
    pub(super) value: T,
}

impl<T> fmt::Debug for Unsaved<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Unsaved")
    }
}

impl<T> Unsaved<T> {
    pub(super) fn new(state: State, value: T) -> Self {
        Self { state, value }
    }

    /// `put` gets the text, its number, and the number the stored one must have now (0 for no
    /// state yet). It must refuse when the stored number is another: something else wrote, and
    /// the app loads again and applies the event again. If it fails, this comes back to be saved
    /// again.
    // What could not go through is handed back whole, to be tried again.
    #[allow(clippy::result_large_err)]
    pub fn save<E>(
        mut self,
        put: impl FnOnce(&str, u64, u64) -> Result<(), E>,
    ) -> Result<(State, T), (Self, E)> {
        let stored = self.state.saves;
        if !super::off("saves_number") {
            self.state.saves = super::bump(stored);
        }
        let text =
            serde_json::to_string(&self.state).expect("strings, numbers and maps with string keys");
        match put(&text, self.state.saves, stored) {
            Ok(()) => Ok((self.state, self.value)),
            Err(error) => {
                self.state.saves = stored;
                Err((self, error))
            }
        }
    }
}
