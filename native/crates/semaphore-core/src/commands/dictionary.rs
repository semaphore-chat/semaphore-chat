//! This user's own spelling dictionary: the words their spellchecker accepts.
//!
//! The server keeps it per user (`/api/dictionary`, never shared with anyone), so it reaches the
//! user's other devices when they next read it. Adding and removing show at once as overlays
//! numbered by the change, as the appearance settings do; a failure takes back only its own.
//!
//! A server older than the dictionary answers 404 to its `GET`, and only that answer decides it:
//! the words then stay on this device. Core keeps them for the session, the host stores
//! [`DictionaryView::words`] whenever the view changes while `synced` is false, and hands them back
//! with [`Core::set_device_dictionary`] after a sign-in. A 404 to a change is read as "maybe an
//! older server": core asks the `GET` again and goes by its answer.
//!
//! Once the server answers the `GET` (it was upgraded), the words kept on the device are sent to
//! it once, each with an idempotent `PUT`, as many as fit under its limit, and then dropped from the
//! device. [`DictionaryView::device_words_left`] says when the host may forget its copy.

use std::collections::BTreeSet;

use crate::cache::{CacheValue, keys};
use crate::client::{Core, State};
use crate::model::{DictionaryView, LoadState, ViewKey};
use crate::platform::CoreError;

/// The most words a dictionary holds: the server's limit, and the device's when the server has
/// no dictionary.
pub const DICTIONARY_LIMIT: usize = 5000;
/// The longest word the server takes, in characters.
pub const MAX_WORD_CHARS: usize = 64;

/// The dictionary's state for one session.
#[derive(Debug, Default)]
pub struct DictionaryState {
    /// Changes on their way: the change number, the word, and whether it is added.
    pub(crate) overlays: Vec<(u64, String, bool)>,
    /// The newest change whose answer is in the cache.
    pub(crate) applied: u64,
    pub(crate) saving: u32,
    pub(crate) failed: bool,
    /// The words kept on this device, for a server without the dictionary, or waiting to be sent to
    /// one that has gained it.
    pub(crate) device_words: BTreeSet<String>,
    /// The device words are being sent to the server.
    pub(crate) uploading: bool,
}

/// The word as the dictionary stores it, or `None` when the server would refuse it: empty, longer
/// than [`MAX_WORD_CHARS`], with whitespace or control characters inside, or only dots (`.` and
/// `..` can't travel in a path: URL parsing resolves them away, onto another route). A typographic
/// apostrophe (U+2019) is stored as a plain one, as spellcheckers read it.
pub fn dictionary_word(word: &str) -> Option<String> {
    let word = word.trim().replace('\u{2019}', "'");
    let word = word.as_str();
    let ok = !word.is_empty()
        && word.chars().count() <= MAX_WORD_CHARS
        && !word.chars().any(|c| c.is_whitespace() || c.is_control())
        && !word.chars().all(|c| c == '.');
    ok.then(|| word.to_owned())
}

fn key() -> crate::cache::QueryKey {
    keys::op(keys::DICTIONARY)
}

impl State {
    /// Whether the server answered that it has no dictionary.
    fn dictionary_on_device(&self) -> bool {
        matches!(self.cache.dictionary(&key()), Some(None))
    }

    /// The server has the dictionary and words wait on the device: send them, once at a time.
    pub(crate) fn upload_device_words(&mut self) {
        let answered = matches!(self.cache.dictionary(&key()), Some(Some(_)));
        if answered && !self.dictionary.uploading && !self.dictionary.device_words.is_empty() {
            self.dictionary.uploading = true;
            self.push_effect(crate::client::Effect::UploadDeviceDictionary(
                self.session_epoch,
            ));
        }
    }

    /// Adds or removes a word on the device. A full dictionary refuses a new word.
    fn change_device_word(&mut self, word: &str, add: bool) -> Result<(), CoreError> {
        let words = &mut self.dictionary.device_words;
        if add && !words.contains(word) && words.len() >= DICTIONARY_LIMIT {
            return Err(full());
        }
        let changed = if add {
            words.insert(word.to_owned())
        } else {
            words.remove(word)
        };
        if changed {
            self.view_changed(ViewKey::Dictionary);
        }
        Ok(())
    }
}

fn full() -> CoreError {
    CoreError::Failed {
        message: format!("Your dictionary is full ({DICTIONARY_LIMIT} words)"),
    }
}

impl Core {
    /// This user's dictionary, read from the server the first time. `ViewKey::Dictionary` says
    /// when to read again.
    pub fn dictionary(&self) -> DictionaryView {
        self.write(|state, _| {
            let key = key();
            state.ensure_query(key.clone());
            let saving = state.dictionary.saving > 0;
            let save_failed = state.dictionary.failed;
            match state.cache.dictionary(&key) {
                Some(None) => DictionaryView {
                    state: LoadState::Ready,
                    words: state.dictionary.device_words.iter().cloned().collect(),
                    limit: DICTIONARY_LIMIT,
                    synced: false,
                    saving,
                    save_failed,
                    device_words_left: false,
                },
                cached => {
                    let mut words: BTreeSet<String> = cached
                        .and_then(Option::as_ref)
                        .map(|dto| dto.words.iter().cloned().collect())
                        .unwrap_or_default();
                    let limit = cached
                        .and_then(Option::as_ref)
                        .and_then(|dto| usize::try_from(dto.limit).ok())
                        .unwrap_or(DICTIONARY_LIMIT);
                    for (_, word, add) in &state.dictionary.overlays {
                        if *add {
                            words.insert(word.clone());
                        } else {
                            words.remove(word);
                        }
                    }
                    DictionaryView {
                        state: state.query_load_state(&key),
                        words: words.into_iter().collect(),
                        limit,
                        synced: true,
                        saving,
                        save_failed,
                        device_words_left: !state.dictionary.device_words.is_empty(),
                    }
                }
            }
        })
    }

    /// The words the host stored on this device for this user, handed back after a sign-in. Used
    /// only while the server has no dictionary.
    pub fn set_device_dictionary(&self, words: Vec<String>) {
        self.write(|state, _| {
            let words: BTreeSet<String> = words
                .iter()
                .filter_map(|word| dictionary_word(word))
                .take(DICTIONARY_LIMIT)
                .collect();
            if state.dictionary.device_words != words {
                state.dictionary.device_words = words;
                state.view_changed(ViewKey::Dictionary);
            }
            state.upload_device_words();
        });
    }

    /// Adds a word to this user's dictionary. Shown at once; taken back if the server refuses.
    pub async fn add_dictionary_word(&self, word: &str) -> Result<(), CoreError> {
        self.change_dictionary(word, true).await
    }

    /// Removes a word from this user's dictionary. Shown at once; put back if the server refuses.
    pub async fn remove_dictionary_word(&self, word: &str) -> Result<(), CoreError> {
        self.change_dictionary(word, false).await
    }

    async fn change_dictionary(&self, word: &str, add: bool) -> Result<(), CoreError> {
        let word = dictionary_word(word).ok_or_else(|| CoreError::Failed {
            message: "That word can't go in the dictionary".into(),
        })?;
        let on_device = self.write(|state, _| {
            state
                .dictionary_on_device()
                .then(|| state.change_device_word(&word, add))
        });
        if let Some(result) = on_device {
            return result;
        }
        let (services, epoch) = self.begin("the dictionary")?;
        let change = self.write(|state, _| {
            let change = state.next_change();
            state.dictionary.overlays.push((change, word.clone(), add));
            state.dictionary.saving += 1;
            state.dictionary.failed = false;
            state.view_changed(ViewKey::Dictionary);
            change
        });
        let result = if add {
            services
                .backend
                .dictionary_controller_add_word(word.clone())
                .await
        } else {
            services
                .backend
                .dictionary_controller_remove_word(word.clone())
                .await
        };
        self.write(|state, now| {
            if state.session_epoch != epoch {
                return;
            }
            let dictionary = &mut state.dictionary;
            dictionary
                .overlays
                .retain(|(overlay, _, _)| *overlay != change);
            dictionary.saving = dictionary.saving.saturating_sub(1);
            let key = key();
            match &result {
                Ok(dto) => {
                    if change > dictionary.applied {
                        dictionary.applied = change;
                        state.note_direct_update(&key);
                        state
                            .cache
                            .set(key, CacheValue::Dictionary(Some(dto.clone())), now);
                    }
                }
                // A 404 is settled below, by the `GET`.
                Err(error) => dictionary.failed = error.status != 404,
            }
            state.view_changed(ViewKey::Dictionary);
        });
        self.same_session(epoch)?;
        let error = match result {
            Ok(_) => return Ok(()),
            Err(error) => error,
        };
        if error.status != 404 {
            return Err(self.backend_failed(error));
        }
        // A 404 to a change: maybe a server older than the dictionary, maybe a route that didn't
        // match. Only the `GET` says which, so ask it again and go by its answer.
        let read = services.backend.dictionary_controller_get_words().await;
        self.write(|state, now| {
            if state.session_epoch != epoch {
                return Err(signed_out());
            }
            let key = key();
            match read {
                Err(read) if read.status == 404 => {
                    state.note_direct_update(&key);
                    state.cache.set(key, CacheValue::Dictionary(None), now);
                    state.dictionary.failed = false;
                    let result = state.change_device_word(&word, add);
                    state.view_changed(ViewKey::Dictionary);
                    result
                }
                read => {
                    if let Ok(dto) = read {
                        state.note_direct_update(&key);
                        state.cache.set(key, CacheValue::Dictionary(Some(dto)), now);
                        state.upload_device_words();
                    }
                    state.dictionary.failed = true;
                    state.view_changed(ViewKey::Dictionary);
                    Err(CoreError::Failed {
                        message: "Couldn't save the change to your dictionary".into(),
                    })
                }
            }
        })
    }

    /// Sends the words kept on the device to a server that has the dictionary now, then forgets
    /// them. Each `PUT` is idempotent; words the server already has aren't sent, nor more than fit
    /// under its limit (the rest are dropped, with a log line). A word the server refuses is
    /// dropped; any other failure keeps the rest for the next time the `GET` answers.
    pub(crate) async fn upload_device_dictionary(&self, epoch: u64) {
        let Some(services) = self.services().cloned() else {
            return;
        };
        let plan = self.write(|state, _| {
            if state.session_epoch != epoch {
                return None;
            }
            let Some(Some(dto)) = state.cache.dictionary(&key()) else {
                state.dictionary.uploading = false;
                return None;
            };
            let on_server: BTreeSet<&String> = dto.words.iter().collect();
            let limit = usize::try_from(dto.limit).unwrap_or(DICTIONARY_LIMIT);
            let room = limit.saturating_sub(dto.words.len());
            let missing: Vec<String> = state
                .dictionary
                .device_words
                .iter()
                .filter(|word| !on_server.contains(word))
                .cloned()
                .collect();
            Some((missing, room))
        });
        let Some((missing, room)) = plan else {
            return;
        };
        if missing.len() > room {
            log::warn!(
                "the dictionary on the server has room for {room} of the {} words kept on this device; the rest are dropped",
                missing.len()
            );
        }
        let mut last = None;
        let mut done: Vec<String> = Vec::new();
        let mut stopped = false;
        for word in missing.iter().take(room) {
            match services
                .backend
                .dictionary_controller_add_word(word.clone())
                .await
            {
                Ok(dto) => {
                    last = Some(dto);
                    done.push(word.clone());
                }
                // Refused (a word it won't take, or full): it never will be, so it goes.
                Err(error) if error.status == 400 => done.push(word.clone()),
                Err(error) => {
                    log::warn!("sending the device's dictionary words failed: {error}");
                    stopped = true;
                    break;
                }
            }
        }
        self.write(|state, now| {
            if state.session_epoch != epoch {
                return;
            }
            let dictionary = &mut state.dictionary;
            dictionary.uploading = false;
            if stopped {
                for word in &done {
                    dictionary.device_words.remove(word);
                }
            } else {
                // Sent, already there, refused, or past the limit: nothing is left to send.
                dictionary.device_words.clear();
            }
            if let Some(dto) = last {
                let key = key();
                state.note_direct_update(&key);
                state.cache.set(key, CacheValue::Dictionary(Some(dto)), now);
            }
            state.view_changed(ViewKey::Dictionary);
        });
    }
}

fn signed_out() -> CoreError {
    CoreError::Failed {
        message: "signed out".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_the_server_takes() {
        assert_eq!(dictionary_word("  dropbear "), Some("dropbear".into()));
        assert_eq!(dictionary_word("aiko's"), Some("aiko's".into()));
        assert_eq!(dictionary_word("y\u{2019}allz"), Some("y'allz".into()));
        assert_eq!(dictionary_word(".."), None);
        assert_eq!(dictionary_word("café"), Some("café".into()));
        assert_eq!(dictionary_word(""), None);
        assert_eq!(dictionary_word("two words"), None);
        assert_eq!(dictionary_word("bell\u{7}"), None);
        assert_eq!(dictionary_word(&"é".repeat(64)), Some("é".repeat(64)));
        assert_eq!(dictionary_word(&"é".repeat(65)), None);
    }
}
