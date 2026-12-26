//! W29's conditions: a community's custom emoji loaded for resolving `:name:`, and what the fake
//! server received when a message carrying it was sent.
//!
//! ```text
//! wait core w29 emoji $ID(c-couch) party $ID(emoji-party)
//!   # core has the community's custom emoji list, naming that emoji
//! wait core w29 sent-emoji $ID(cc-general) party $ID(emoji-party)
//!   # the newest sendMessage on that channel carried an EMOJI span with that id and `:name:`,
//!   # and no PLAINTEXT span carrying `:name:`
//! ```

use anyhow::{Result, bail};
use serde_json::Value;

/// W29's conditions.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum W29 {
    /// `emoji COMMUNITY_ID NAME EMOJI_ID`: the community's custom emoji list is loaded and holds
    /// this emoji.
    Emoji {
        community_id: String,
        name: String,
        emoji_id: String,
    },
    /// `sent-emoji CHANNEL_ID NAME EMOJI_ID`: the fake server's newest recorded `sendMessage` for
    /// that channel carried the custom emoji's EMOJI span, not its `:name:` as plain text.
    SentEmoji {
        channel_id: String,
        name: String,
        emoji_id: String,
    },
}

/// The words after `w29`.
pub(crate) fn parse(words: &[&str]) -> Result<W29> {
    Ok(match words {
        ["emoji", community_id, name, emoji_id] => W29::Emoji {
            community_id: (*community_id).into(),
            name: (*name).into(),
            emoji_id: (*emoji_id).into(),
        },
        ["sent-emoji", channel_id, name, emoji_id] => W29::SentEmoji {
            channel_id: (*channel_id).into(),
            name: (*name).into(),
            emoji_id: (*emoji_id).into(),
        },
        _ => bail!("unknown w29 condition: {}", words.join(" ")),
    })
}

impl super::Rig {
    pub(crate) fn w29_holds(&mut self, condition: &W29) -> Result<bool> {
        match condition {
            W29::Emoji {
                community_id,
                name,
                emoji_id,
            } => {
                let app = self.app()?.clone();
                let (community_id, name, emoji_id) =
                    (community_id.clone(), name.clone(), emoji_id.clone());
                Ok(self.driver.cx.update(|cx| {
                    let root = app.read(cx);
                    let Some(core) = root.core(cx) else {
                        return false;
                    };
                    core.custom_emojis(community_id)
                        .iter()
                        .any(|emoji| emoji.name == name && emoji.id == emoji_id)
                }))
            }
            W29::SentEmoji {
                channel_id,
                name,
                emoji_id,
            } => {
                let answer = super::http(&self.server, "POST", "/__control/requests", "")?;
                let Some(payload) = answer["requests"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .rev()
                    .find(|record| {
                        record["kind"].as_str() == Some("socket")
                            && record["event"].as_str() == Some("sendMessage")
                            && record["payload"]["channelId"].as_str() == Some(channel_id.as_str())
                    })
                    .and_then(|record| record.get("payload"))
                else {
                    return Ok(false);
                };
                let Some(spans) = payload.get("spans").and_then(Value::as_array) else {
                    return Ok(false);
                };
                let colon = format!(":{name}:");
                let emoji = spans.iter().any(|span| {
                    span["type"].as_str() == Some("EMOJI")
                        && span["text"].as_str() == Some(colon.as_str())
                        && span["emojiId"].as_str() == Some(emoji_id.as_str())
                });
                let plain_text = spans.iter().any(|span| {
                    span["type"].as_str() == Some("PLAINTEXT")
                        && span["text"]
                            .as_str()
                            .is_some_and(|text| text.contains(&colon))
                });
                Ok(emoji && !plain_text)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_form_parses_and_nothing_else_does() {
        assert_eq!(
            parse(&["emoji", "c-couch", "party", "emoji-party"]).unwrap(),
            W29::Emoji {
                community_id: "c-couch".into(),
                name: "party".into(),
                emoji_id: "emoji-party".into(),
            }
        );
        assert_eq!(
            parse(&["sent-emoji", "cc-general", "party", "emoji-party"]).unwrap(),
            W29::SentEmoji {
                channel_id: "cc-general".into(),
                name: "party".into(),
                emoji_id: "emoji-party".into(),
            }
        );
        let bad: [&[&str]; 5] = [
            &[],
            &["emoji"],
            &["emoji", "c-couch", "party"],
            &["sent-emoji", "cc-general", "party"],
            &["sent-emoji", "cc-general", "party", "emoji-party", "extra"],
        ];
        for words in bad {
            assert!(parse(words).is_err(), "{words:?}");
        }
    }
}
