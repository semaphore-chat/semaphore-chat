// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import app.semaphorechat.android.kit.roleColour
import app.semaphorechat.android.kit.chat.RemotePictures
import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.kit.chat.LocalRemotePictures
import app.semaphorechat.android.kit.chat.LinkCard
import app.semaphorechat.android.kit.chat.GifEmbed
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.kit.chat.ComposerField
import app.semaphorechat.android.kit.chat.ComposerNotice
import app.semaphorechat.android.kit.chat.ComposerNoticeAction
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.kit.chat.SuggestionItem
import app.semaphorechat.android.kit.chat.SuggestionList
import app.semaphorechat.android.kit.chat.SuggestionLook
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.DayDivider
import app.semaphorechat.android.kit.chat.ListSeparator
import app.semaphorechat.android.kit.chat.ListSeparatorVariant
import app.semaphorechat.android.kit.chat.UnreadBar
import app.semaphorechat.android.kit.chat.SeenLine
import app.semaphorechat.android.kit.chat.JumpToLatest
import app.semaphorechat.android.kit.chat.MentionTarget
import app.semaphorechat.android.kit.chat.MessageQuote
import app.semaphorechat.android.kit.chat.MessageQuoteItem
import app.semaphorechat.android.kit.chat.MessageRow
import app.semaphorechat.android.kit.chat.MessageText
import app.semaphorechat.android.kit.chat.PieceKind
import app.semaphorechat.android.kit.chat.PieceStyle
import app.semaphorechat.android.kit.chat.ReactionChip
import app.semaphorechat.android.kit.chat.ReactionRow
import app.semaphorechat.android.kit.chat.RowState
import app.semaphorechat.android.kit.chat.TypingLine
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.chat.AttachmentImages
import app.semaphorechat.android.kit.chat.AudioPhase
import app.semaphorechat.android.kit.chat.AudioPlayback
import app.semaphorechat.android.kit.chat.AudioText
import app.semaphorechat.android.kit.chat.AudioTile
import app.semaphorechat.android.kit.chat.FileTile
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import app.semaphorechat.android.kit.chat.MediaTile
import app.semaphorechat.android.kit.chat.UploadTile
import kotlinx.coroutines.flow.MutableStateFlow

/** A chat surface: the list sits on an island with no padding of its own, as the chat screen's. */
@Composable
private fun ChatPage(content: @Composable ColumnScope.() -> Unit) {
    Island(modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md), padding = SurfacePadding.None) {
        Column(Modifier.padding(vertical = Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), content = content)
    }
}

private fun words(text: String) = listOf(ChatPiece(text))

/** Every kind of run: the cases `message_pieces` hands the kit. */
val RICH_PIECES = listOf(
    ChatPiece("Plain, "),
    ChatPiece("bold", style = PieceStyle(bold = true)),
    ChatPiece(", "),
    ChatPiece("italic", style = PieceStyle(italic = true)),
    ChatPiece(", "),
    ChatPiece("struck", style = PieceStyle(strikethrough = true)),
    ChatPiece(" and "),
    ChatPiece("inline code", style = PieceStyle(code = true)),
    ChatPiece(". Hey "),
    ChatPiece("@Priya", PieceKind.Mention(MentionTarget.User("u-priya"))),
    ChatPiece(" and "),
    ChatPiece("@me", PieceKind.Mention(MentionTarget.User("u-me"), mine = true)),
    ChatPiece(", see "),
    ChatPiece("#design", PieceKind.Mention(MentionTarget.Channel("ch-design", "c-1"))),
    ChatPiece(" and "),
    ChatPiece("https://lumen.studio/brief", PieceKind.Link("https://lumen.studio/brief")),
    ChatPiece(" "),
    ChatPiece("party", PieceKind.Emoji("party", "emoji-1")),
    ChatPiece("\n"),
    ChatPiece("fn main() {\n    println!(\"a long line that has to scroll sideways on a phone\");\n}", PieceKind.CodeBlock),
    ChatPiece("\nA lookalike host shows as punycode: "),
    ChatPiece("https://xn--pple-43d.com/login", PieceKind.Link("https://xn--pple-43d.com/login")),
    ChatPiece(". A refused one is plain text: javascript:alert(1)"),
)

/** Pictures from other sites for the stories: by address, "slow" ones stay loading and "broken" ones fail. */
@Composable
private fun WithRemote(content: @Composable () -> Unit) {
    val palette = Kit.palette
    val pictures = remember(palette) {
        val banner = storyImage(764, 400, palette.accent, palette.surface)
        val gif = storyImage(200, 150, palette.positive, palette.surface)
        RemotePictures { url, _ ->
            MutableStateFlow(
                when {
                    "slow" in url -> RemotePicture.Loading
                    "broken" in url -> RemotePicture.Failed
                    "gif" in url -> RemotePicture.Still(gif)
                    else -> RemotePicture.Still(banner)
                },
            )
        }
    }
    CompositionLocalProvider(LocalRemotePictures provides pictures) { content() }
}

@Composable
private fun LinkCards() {
    Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        LinkCard("Example", "An article with a picture", "The picture is on another site.", "https://img.example/a.png", onOpen = {})
        LinkCard(
            "a-very-long-site-name-that-keeps-going.example.com",
            "A title long enough to need a second line and then some more words that are cut off",
            "A summary that runs on well past two lines so it is cut off with an ellipsis at the end of the second line, as the web does.",
            "https://img.example/slow.png",
            onOpen = {},
        )
        LinkCard("example.com", null, null, "https://img.example/broken.png", onOpen = {})
        LinkCard("Words only", "No picture at all", "The preview had none.", null, onOpen = {})
    }
}

val CHAT_KIT_STORIES: List<Story> = listOf(
    Story("kit-link-cards") { ChatPage { WithRemote { LinkCards() } } },
    // Pictures from other sites off: the same cards keep their words and ask for nothing.
    Story("kit-link-cards-off") { ChatPage { LinkCards() } },
    Story("kit-gif-embed") {
        ChatPage {
            WithRemote {
                Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    GifEmbed("https://media.example/a.gif", onOpen = {}) { MessageText(words("https://media.example/a.gif")) }
                    GifEmbed("https://media.example/slow.gif", onOpen = {}) { MessageText(words("https://media.example/slow.gif")) }
                    GifEmbed("https://media.example/broken.gif", onOpen = {}) { MessageText(words("https://media.example/broken.gif")) }
                }
            }
        }
    },
    Story("kit-gif-embed-off") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md)) {
                GifEmbed("https://media.example/a.gif", onOpen = {}) { MessageText(words("https://media.example/a.gif")) }
            }
        }
    },
    Story("kit-attachments") {
        ChatPage {
            WithImages {
                Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    MediaTile("img-wide", "moodboard.png", "2.1 MB", 320.dp, 180.dp, video = false, thumbnail = true, onOpen = {})
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                        MediaTile("img-tall", "portrait.jpg", "800 KB", 135.dp, 240.dp, video = false, thumbnail = true, onOpen = {})
                        MediaTile("slow-1", "loading.png", "1 MB", 135.dp, 240.dp, video = false, thumbnail = true, onOpen = {})
                        MediaTile("img-strip", "strip.png", "10 KB", 48.dp, 240.dp, video = false, thumbnail = true, onOpen = {})
                    }
                    MediaTile("img-video", "launch.mp4", "8.4 MB", 320.dp, 180.dp, video = true, thumbnail = true, onOpen = {})
                }
            }
        }
    },
    Story("kit-attachments-files") {
        ChatPage {
            WithImages {
                Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    MediaTile("v-none", "no-still.mp4", "3 MB", 240.dp, 160.dp, video = true, thumbnail = false, onOpen = {})
                    MediaTile("broken", "not-an-image.png", "12 Bytes", 240.dp, 160.dp, video = false, thumbnail = true, onOpen = {})
                    FileTile("Q3 plan — final.pdf", "2.13 MB", Icons.Paperclip, onOpen = {})
                    // A sender's right-to-left override is dropped, so this reads as it is written.
                    FileTile("invoice\u202Efdp.exe", "18 KB", Icons.Paperclip, onOpen = {})
                    FileTile("a file name long enough that it cannot fit on one phone line at all.tar.gz", "10 MB", Icons.Paperclip, onOpen = {})
                    FileTile("theme.ogg", "640 KB", Icons.Music, onOpen = {})
                }
            }
        }
    },
    Story("kit-attachments-save") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                FileTile("Q3 plan — final.pdf", "2.13 MB", Icons.Paperclip, onOpen = {}, onSave = {})
                FileTile("a file name long enough that it cannot fit on one phone line at all.tar.gz", "10 MB", Icons.Paperclip, onOpen = {}, onSave = {})
                AudioTile("theme.ogg", "625 KB", AudioPlayback("a-1", speedLabel = "1x"), onPlayPause = {}, onSeek = {}, onSpeed = {}, onSave = {})
                AudioTile("voice memo.ogg", "1.2 MB", AudioPlayback("a-3", AudioPhase.Playing, 42_000, 185_000, speedLabel = "1.25x"), onPlayPause = {}, onSeek = {}, onSpeed = {}, onSave = {})
                AudioTile("a paused recording with a very long name indeed.ogg", "2.8 MB", AudioPlayback("a-4", AudioPhase.Paused, 3_612_000, 7_200_000, speedLabel = "0.5x"), onPlayPause = {}, onSeek = {}, onSpeed = {}, onSave = {})
            }
        }
    },
    Story("kit-attachments-saving") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                FileTile("Q3 plan — final.pdf", "2.13 MB", Icons.Paperclip, onOpen = {}, onSave = {}, saving = true)
                FileTile("a file name long enough that it cannot fit on one phone line at all.tar.gz", "10 MB", Icons.Paperclip, onOpen = {}, onSave = {}, saving = true)
                FileTile("not being saved.txt", "2 KB", Icons.Paperclip, onOpen = {}, onSave = {})
                AudioTile("theme.ogg", "625 KB", AudioPlayback("a-1", speedLabel = "1x"), onPlayPause = {}, onSeek = {}, onSpeed = {}, onSave = {}, saving = true)
                AudioTile("voice memo.ogg", "1.2 MB", AudioPlayback("a-3", AudioPhase.Playing, 42_000, 185_000, speedLabel = "1.25x"), onPlayPause = {}, onSeek = {}, onSpeed = {}, onSave = {}, saving = true)
            }
        }
    },
    // Notifications off: the row itself shows how far the download is, with Cancel.
    Story("kit-attachments-downloading") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                FileTile("Q3 plan — final.pdf", "212 MB", Icons.Paperclip, onOpen = {}, onSave = {}, saving = true, progress = 0.02f, onCancelDownload = {})
                FileTile("a file name long enough that it cannot fit on one phone line at all.tar.gz", "1.9 GB", Icons.Paperclip, onOpen = {}, onSave = {}, saving = true, progress = 0.64f, onCancelDownload = {})
                AudioTile("a long recording of the whole meeting.ogg", "48 MB · 40%", AudioPlayback("a-1", speedLabel = "1x"), onPlayPause = {}, onSeek = {}, onSpeed = {}, onSave = {}, onCancelDownload = {})
            }
        }
    },
    Story("kit-uploads") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                UploadTile("notes.txt", "12 KB", onRemove = {})
                // Pictures draw small once decoded; one that can't be read keeps the paperclip.
                WithImages {
                    UploadTile("sunset.png", "1.1 MB", onRemove = {}, picture = "sunset")
                    UploadTile("skyline.png", "2.4 MB", progress = 0.35f, onRemove = {}, picture = "skyline")
                    UploadTile("damaged.png", "3 KB", onRemove = {}, picture = "broken")
                }
                UploadTile("holiday.jpg", "4.2 MB", progress = 0f, onRemove = {})
                UploadTile("holiday-2.jpg", "4.2 MB", progress = 0.6f, onRemove = {})
                UploadTile("big.zip", "9.9 MB", failed = "The file is too large for this server", onRetry = {}, onRemove = {})
                UploadTile("a file name long enough that it cannot fit on one phone line at all.tar.gz", "10 MB", failed = "Something went wrong. Please try again.", onRetry = {}, onRemove = {})
            }
        }
    },
    // The inline audio player (#1176), laid out like the file card above and below it: idle with
    // the file's size, loading, playing mid-way, paused, ended with its length, failed, and a long
    // name at phone width.
    Story("kit-audio-rows") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                AudioTile("theme.ogg", "625 KB", AudioPlayback("a-1"), onPlayPause = {}, onSeek = {})
                AudioTile("take-two.ogg", "1.2 MB", AudioPlayback("a-2", AudioPhase.Loading), onPlayPause = {}, onSeek = {})
                AudioTile("voice memo.ogg", "1.2 MB", AudioPlayback("a-3", AudioPhase.Playing, 42_000, 185_000), onPlayPause = {}, onSeek = {})
                AudioTile("paused take.ogg", "2.8 MB", AudioPlayback("a-4", AudioPhase.Paused, 12_000, 240_000), onPlayPause = {}, onSeek = {})
                AudioTile("finished.ogg", "620 KB", AudioPlayback("a-5", AudioPhase.Ended, 185_000, 185_000), onPlayPause = {}, onSeek = {})
                AudioTile("broken.ogg", "640 KB", AudioPlayback("a-6", AudioPhase.Failed, error = AudioText.FAILED), onPlayPause = {}, onSeek = {})
                AudioTile("long-recording.ogg", "9 MB", AudioPlayback("a-8", AudioPhase.Failed, error = "This server doesn't support partial downloads"), onPlayPause = {}, onSeek = {})
                AudioTile(
                    "a recording name long enough that it cannot fit on one phone line at all.ogg",
                    "940 KB",
                    AudioPlayback("a-7", AudioPhase.Idle, durationMs = 7_200_000),
                    onPlayPause = {},
                    onSeek = {},
                )
            }
        }
    },
    Story("kit-message-text") {
        WithImages { ChatPage { Column(Modifier.padding(horizontal = Tokens.Space.Md)) { MessageText(RICH_PIECES) } } }
    },
    // A #channel mention: the channel's name when the reader can see it (tap opens it), and
    // "#private-channel" in secondary colour and italic when they can't (no chip, no tap). A long
    // name wraps with the words around it. Light and dark are the story themes.
    Story("kit-message-text-channel-mentions") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                MessageText(
                    listOf(
                        ChatPiece("Visible: join "),
                        ChatPiece("#design", PieceKind.Mention(MentionTarget.Channel("ch-design", "c-1"))),
                        ChatPiece(" for the review."),
                    ),
                )
                MessageText(
                    listOf(
                        ChatPiece("Hidden: it was moved to "),
                        ChatPiece("#private-channel", PieceKind.Mention(MentionTarget.Hidden)),
                        ChatPiece(", which you can't see."),
                    ),
                )
                MessageText(
                    listOf(
                        ChatPiece("Long: "),
                        ChatPiece(
                            "#a-channel-name-that-keeps-going-well-past-the-end-of-the-line-on-a-phone",
                            PieceKind.Mention(MentionTarget.Channel("ch-long", "c-1")),
                        ),
                        ChatPiece(" and then "),
                        ChatPiece("#private-channel", PieceKind.Mention(MentionTarget.Hidden)),
                        ChatPiece(" again, with "),
                        ChatPiece("@me", PieceKind.Mention(MentionTarget.User("u-me"), mine = true)),
                        ChatPiece(" beside them."),
                    ),
                )
            }
        }
    },
    // Custom emoji in a message's words: drawn as their picture at text size, with `:name:` while
    // one loads, when one fails and in a DM (no community list, so no picture). An emoji-only
    // message stays at text size (design guide, MessageText).
    Story("kit-message-text-custom-emoji") {
        WithImages {
            ChatPage {
                Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    MessageText(
                        listOf(
                            ChatPiece("Shipped "),
                            ChatPiece("x", PieceKind.Emoji("ship_it", "emoji-2")),
                            ChatPiece(" and it went fine "),
                            ChatPiece("x", PieceKind.Emoji("this_is_fine", "emoji-4")),
                            ChatPiece(", really", style = PieceStyle(bold = true)),
                            ChatPiece(" "),
                            ChatPiece("x", PieceKind.Emoji("party_parrot", "emoji-1")),
                        ),
                    )
                    MessageText(
                        listOf(
                            ChatPiece("Loading "),
                            ChatPiece("x", PieceKind.Emoji("slow_loading", "slow-5")),
                            ChatPiece(", failed "),
                            ChatPiece("x", PieceKind.Emoji("broken_image", "broken-6")),
                            ChatPiece(", in a DM "),
                            ChatPiece("x", PieceKind.Emoji("party_parrot")),
                        ),
                    )
                    MessageText(
                        listOf(
                            ChatPiece("x", PieceKind.Emoji("party_parrot", "emoji-1")),
                            ChatPiece("x", PieceKind.Emoji("party_parrot", "emoji-1")),
                            ChatPiece("x", PieceKind.Emoji("lgtm", "emoji-3")),
                        ),
                    )
                    MessageText(
                        words("A long line that wraps around a picture " + "and keeps going ".repeat(3)) +
                            ChatPiece("x", PieceKind.Emoji("lgtm", "emoji-3")) +
                            words(" right in the middle of the second line of words."),
                    )
                }
            }
        }
    },
    Story("kit-message-row") {
        ChatPage {
            MessageRow("Priya Raman", "u-priya", "8:19 PM", words("Has anyone looked at the new brief yet?"))
            MessageRow("Priya Raman", "u-priya", "8:19 PM", words("It's in the shared folder."), continued = true)
            MessageRow("Sam", "u-sam", "8:21 PM", words("Yes, the type looks great."), edited = true)
            MessageRow("Noor", "u-noor", "8:22 PM", listOf(ChatPiece("Ping "), ChatPiece("@me", PieceKind.Mention(MentionTarget.User("u-me"), mine = true))), mentioned = true)
            MessageRow(
                "Ivan",
                "u-ivan",
                "8:23 PM",
                words("Agreed, ship it."),
                quote = MessageQuoteItem("Sam", "Yes, the type looks great."),
                replyCount = 3,
            )
            MessageRow("Mae", "u-mae", "8:24 PM", words("photo"), attachments = {
                WithImages { MediaTile("img-wide", "moodboard.png", "2.1 MB", 320.dp, 180.dp, video = false, thumbnail = true, onOpen = {}) }
            })
            MessageRow("Sam", "u-sam", "8:25 PM", emptyList(), removed = true)
        }
    },
    // Names in role colours; a mentioned row draws them in `text`.
    Story("kit-message-row-role-colour") {
        WithRoleColours {
            ChatPage {
                MessageRow("Priya Raman", "u-priya", "8:19 PM", words("Has anyone looked at the new brief yet?"), authorColour = roleColour(STORY_PINK))
                MessageRow(
                    "Sam",
                    "u-sam",
                    "8:21 PM",
                    words("Yes, the type looks great."),
                    authorColour = roleColour(STORY_BLUE),
                    quote = MessageQuoteItem("Priya Raman", "Has anyone looked at the new brief yet?", authorColour = roleColour(STORY_PINK)),
                )
                MessageRow(
                    "Noor",
                    "u-noor",
                    "8:22 PM",
                    listOf(ChatPiece("Ping "), ChatPiece("@me", PieceKind.Mention(MentionTarget.User("u-me"), mine = true))),
                    mentioned = true,
                    authorColour = roleColour(STORY_GREEN),
                    quote = MessageQuoteItem("Priya Raman", "Who can take it?", authorColour = roleColour(STORY_PINK)),
                )
                MessageRow("Someone With A Display Name Long Enough To Never Fit On One Phone Row", "u-long", "8:23 PM", words("Long name."), authorColour = roleColour(STORY_ORANGE))
            }
        }
    },
    Story("kit-message-row-marks") {
        ChatPage {
            MessageRow("Deploy bot", "w1", "8:19 PM", listOf(ChatPiece("Build 512 passed.")), tag = ChatKitText.APP_TAG)
            MessageRow(
                "An integration with a name far too long for one line on a phone", "w2", "8:20 PM",
                listOf(ChatPiece("The tag and the time stay.")), tag = ChatKitText.APP_TAG, pinned = true,
            )
            MessageRow("Ada", "u1", "8:21 PM", listOf(ChatPiece("Pinned, and edited.")), pinned = true, edited = true)
            MessageRow("Ada", "u1", "8:21 PM", listOf(ChatPiece("Pinned, on a continued row.")), pinned = true, continued = true)
            MessageRow(
                "Kofi", "u2", "8:22 PM", listOf(ChatPiece("The one you jumped to.")), highlighted = true,
                quote = MessageQuoteItem("Ada", "the plan"), onOpenQuote = {},
            )
            MessageRow(
                "Kofi", "u2", "8:23 PM", listOf(ChatPiece("A thread.")), replyCount = 12,
                lastReply = "Last reply about 2 months ago", onOpenThread = {},
            )
            MessageRow("Mei", "u3", "8:24 PM", emptyList(), removed = true, removedBy = "Removed by Ada: posted the same advert for the fourth time today")
        }
    },
    Story("kit-reaction-chip") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                ReactionRow {
                    ReactionChip("\uD83D\uDC4D", "thumbs up", 3, onToggle = {})
                    ReactionChip("\uD83D\uDE02", "laughing", 1, onToggle = {}, mine = true)
                    ReactionChip("\uD83C\uDF89", "party", 1200, onToggle = {}, onShowPeople = {})
                    ReactionChip("\uD83D\uDE22", "sad", 12, onToggle = {}, busy = true)
                    ReactionChip("\u2753", "Custom emoji", 999, onToggle = {})
                    ReactionChip("\uD83D\uDD25", "fire", 15_300, onToggle = {}, mine = true)
                    ReactionChip("\uD83D\uDE4F", "folded hands", 2, onToggle = {})
                    ReactionChip("\uD83D\uDC4F", "clapping", 7, onToggle = {})
                }
            }
            MessageRow("Priya Raman", "u-priya", "8:19 PM", words("With reactions under it."), reactions = {
                ReactionRow {
                    ReactionChip("\uD83D\uDC4D", "thumbs up", 3, onToggle = {}, mine = true)
                    ReactionChip("\uD83D\uDE02", "laughing", 1, onToggle = {})
                }
            }, onLongPress = {})
        }
    },
    Story("kit-message-row-states") {
        ChatPage {
            MessageRow("You", "u-me", "8:30 PM", words("On its way"), state = RowState.Pending)
            MessageRow("You", "u-me", "8:30 PM", words("This one didn't make it"), state = RowState.Failed(null))
            MessageRow("You", "u-me", "8:31 PM", words("Slow down"), state = RowState.Failed("You are sending messages too quickly."))
            MessageRow("You", "u-me", "8:32 PM", words("Retry me"), state = RowState.Failed(null), onRetry = {}, onDelete = {})
            MessageRow("You", "u-me", "8:32 PM", words("Retrying"), state = RowState.Failed(null, retrying = true), onRetry = {}, onDelete = {}, continued = true)
            MessageRow(
                "A display name long enough that it cannot possibly fit on one phone line",
                "u-long",
                "12:59 AM",
                words("Averyveryverylongwordwithoutanyspacesthatmustwrapsomewhereinsteadofoverflowingtheedge and some normal words after it."),
            )
            MessageRow("Noor", "u-noor", "9:00 PM", words("مرحبا بالجميع، هذه رسالة من اليمين إلى اليسار"))
        }
    },
    Story("kit-chat-bits") {
        ChatPage {
            DayDivider("Today")
            DayDivider("Friday, September 18, 2025")
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                MessageQuote(MessageQuoteItem("Priya", "The brief is in the shared folder, take a look when you can"))
                MessageQuote(MessageQuoteItem("Priya", "", deleted = true))
                JumpToLatest("Jump to latest", "Jump to latest", counted = false, onJump = {})
                JumpToLatest("3 new", "Jump to latest, 3 new messages", counted = true, onJump = {})
                JumpToLatest("99+ new", "Jump to latest, 99+ new messages", counted = true, onJump = {})
            }
            TypingLine("Priya is typing…")
            TypingLine("Priya and Sam are typing…")
            TypingLine("Priya and 4 others are typing…")
            TypingLine("")
        }
    },
    Story("kit-list-separator") {
        ChatPage {
            ListSeparator("Today", ListSeparatorVariant.Day)
            ListSeparator("New", ListSeparatorVariant.Unread)
            ListSeparator("Friday, September 18, 2025 and a label far too long to fit on one phone line", ListSeparatorVariant.Day)
            ListSeparator("New messages and a label far too long to fit on one phone line at all", ListSeparatorVariant.Unread)
        }
    },
    Story("kit-unread-bar") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                UnreadBar("1 new message since 3:42 PM", onJump = {}, onMarkRead = {})
                UnreadBar("128 new messages since yesterday", onJump = {}, onMarkRead = {})
                UnreadBar("40 new messages", onJump = {}, onMarkRead = {})
                UnreadBar("12 new messages since Friday, September 18, 2025 at a very late hour", onJump = {}, onMarkRead = {})
            }
        }
    },
    // "Seen by" (desktop's SeenLine): one reader, two, more than fit ("+N" never cut), names too
    // long for the width, a tappable one (group DMs), and under its message row.
    Story("kit-seen-line") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                SeenLine("Seen by Priya Raman", null)
                SeenLine("Seen by Sam, Noor", null, onShow = {})
                SeenLine("Seen by Sam, Noor", "+12", onShow = {})
                SeenLine("Seen by Bartholomew Fitzgerald-Wainwright, Maximiliana Oyelaran-Castellanos", "+3", onShow = {})
                MessageRow(
                    author = "You",
                    authorColourId = "u-me",
                    time = "8:41 PM",
                    pieces = words("Shout if the headings feel tight."),
                    replyCount = 2,
                    seen = { SeenLine("Seen by Priya Raman", null) },
                )
            }
        }
    },
    Story("kit-suggestions-pictures") {
        ChatPage {
            WithImages {
                SuggestionList(
                    "Suggestions",
                    listOf(
                        SuggestionItem("Priya Raman", "@priya", SuggestionLook.Person("u-priya", "avatar-warm-priya")),
                        SuggestionItem("Sam", "@sam", SuggestionLook.Person("u-sam", "avatar-sam")),
                        SuggestionItem("Noor", "@noor", SuggestionLook.Person("u-noor", "slow-noor")),
                        SuggestionItem("here", null, SuggestionLook.Group),
                    ),
                    shown = 6,
                    onPick = {},
                )
            }
        }
    },
    // Near the server's limit: what is left, then over it in red with Send off.
    Story("kit-composer-counter") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                ComposerField(TextFieldValue(NEAR_LIMIT), {}, ComposerText.placeholder("design"), maxLines = 2, canSend = true, onSend = {}, counter = 212)
                ComposerField(TextFieldValue(NEAR_LIMIT), {}, ComposerText.placeholder("design"), maxLines = 2, canSend = true, onSend = {}, counter = 0, onAttach = {})
                ComposerField(TextFieldValue(NEAR_LIMIT), {}, ComposerText.placeholder("design"), maxLines = 2, canSend = false, onSend = {}, counter = -27, onEmoji = {})
                ComposerField(
                    TextFieldValue(NEAR_LIMIT),
                    {},
                    ComposerText.EDIT_PLACEHOLDER,
                    maxLines = 2,
                    canSend = false,
                    onSend = {},
                    counter = -1204,
                    sendIcon = Icons.Check,
                    sendLabel = ComposerText.SAVE,
                )
            }
        }
    },
    Story("kit-composer") {
        ChatPage {
            Column(Modifier.padding(horizontal = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                ComposerField(TextFieldValue(), {}, ComposerText.placeholder("design"), maxLines = 4, canSend = false, onSend = {})
                ComposerField(TextFieldValue("On it"), {}, ComposerText.placeholder("design"), maxLines = 4, canSend = true, onSend = {})
                ComposerField(TextFieldValue(), {}, ComposerText.placeholder("design"), maxLines = 4, canSend = false, onSend = {}, onAttach = {})
                ComposerField(TextFieldValue("With files"), {}, ComposerText.placeholder("design"), maxLines = 4, canSend = true, onSend = {}, onAttach = {})
                ComposerField(
                    TextFieldValue("Line one\nLine two\nLine three\nLine four\nLine five, past the cap"),
                    {},
                    ComposerText.placeholder("design"),
                    maxLines = 4,
                    canSend = true,
                    onSend = {},
                )
                ComposerNotice("You can't send messages in #announcements", Icons.Lock)
                ComposerNotice("Timed out, 12 min left", Icons.Info, reason = "Spamming links")
                ComposerNotice("You can't send messages to a user you blocked.", Icons.Lock, action = ComposerNoticeAction("Unblock", {}, icon = Icons.LockOpen))
                ComposerNotice("You can't send messages to a user you blocked.", Icons.Lock, action = ComposerNoticeAction("Unblock", {}, busy = true, icon = Icons.LockOpen))
                SuggestionList(
                    "Suggestions",
                    listOf(
                        SuggestionItem("Priya Raman", "@priya", SuggestionLook.Person("u-priya")),
                        SuggestionItem("Sam", "@sam", SuggestionLook.Person("u-sam")),
                        SuggestionItem("here", null, SuggestionLook.Group),
                        SuggestionItem("design", null, SuggestionLook.Channel),
                    ),
                    shown = 6,
                    onPick = {},
                )
            }
        }
    },
)

/** A long draft, near the limit: the field shows its last lines. */
private val NEAR_LIMIT = "Release notes for the week, every change in order. ".repeat(70)
