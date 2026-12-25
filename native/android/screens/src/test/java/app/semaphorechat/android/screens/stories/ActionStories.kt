// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import kotlinx.coroutines.flow.MutableStateFlow
import app.semaphorechat.android.screens.ComposerAccess
import app.semaphorechat.android.screens.BlockedKind
import app.semaphorechat.android.screens.GifTab
import app.semaphorechat.android.kit.stories.storyImage
import app.semaphorechat.android.kit.chat.RemotePictures
import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.kit.chat.LocalRemotePictures
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.kit.chat.GifItem
import app.semaphorechat.android.kit.chat.GifAllow
import app.semaphorechat.android.kit.Kit
import androidx.compose.runtime.remember
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Composable
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.kit.stories.storyEmojiData
import app.semaphorechat.android.screens.ChannelIcon
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.ComposerMode
import app.semaphorechat.android.screens.ComposerModel
import app.semaphorechat.android.screens.DmHeaderModel
import app.semaphorechat.android.screens.DmPerson
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.MessageRights
import app.semaphorechat.android.screens.ReactionModel
import app.semaphorechat.android.screens.ReactionPeopleGroup
import app.semaphorechat.android.screens.ReactionPeopleModel
import app.semaphorechat.android.screens.ReactionPerson

private const val NOW = 1_789_763_400_000L
private const val MINUTE = 60_000L
private val FORMAT = ChatFormat.fixed(NOW)
private val HEADER = ChatHeaderModel("design", ChannelIcon.Hash, "Lumen Studio")

private val EMOJI_NAMES = mapOf(
    "👍" to "thumbs up",
    "❤️" to "heart",
    "😂" to "laughing",
    "😮" to "surprised",
    "😢" to "sad",
    "🎉" to "party",
)

private fun reaction(emoji: String, count: Int, mine: Boolean = false, busy: Boolean = false, key: String = emoji, label: String = EMOJI_NAMES[emoji] ?: emoji) =
    ReactionModel(key, emoji, label, count, mine, busy)

private fun message(key: Long, author: String, authorId: String, minutesAgo: Long, words: String, mine: Boolean = false) =
    ChatMessage(key, "m$key", authorId, author, NOW - minutesAgo * MINUTE, listOf(ChatPiece(words)), mine = mine, copyText = words)

/** Three messages: a teammate's with reactions (one the reader's), the reader's own, and a teammate's plain one. */
private val THREAD: List<ChatMessage> = listOf(
    message(1, "Priya Raman", "u-priya", 20, "Has anyone looked at the new brief yet?").copy(
        reactions = listOf(reaction("👍", 3, mine = true), reaction("😂", 1)),
    ),
    message(2, "You", "u-me", 10, "On it, give me ten minutes.", mine = true).copy(
        reactions = listOf(reaction("❤️", 2)),
    ),
    message(3, "Sam", "u-sam", 2, "Great, thanks."),
)

private fun ready(messages: List<ChatMessage>, rights: MessageRights = MessageRights(), people: ReactionPeopleModel? = null, problem: String? = null) =
    ChatModel(face = ChatFace.Ready, messages = messages, atStart = true, rights = rights, people = people, actionProblem = problem)

@Composable
private fun Chat(
    chat: ChatModel,
    header: ChatHeaderModel = HEADER,
    actionsFor: Long? = null,
    confirming: Boolean = false,
    moreHook: Boolean = false,
    reactFor: Long? = null,
    panel: Boolean = false,
    mode: ComposerMode = ComposerMode.Normal,
    draft: String = "",
    gifs: GifTab? = null,
    gifTab: Boolean = false,
    sharedIntoDraft: Boolean = false,
    access: ComposerAccess = ComposerAccess.Open,
) {
    WithImages { WithStoryGifs {
        ChatScreen(
            header,
            chat,
            FORMAT,
            // The app offers "Copy message link" on every sent message (#1177).
            ChatActions(onCopyLink = {}),
            draft = TextFieldValue(draft, TextRange(draft.length)),
            composer = ComposerModel(access, mode = mode, sharedIntoDraft = sharedIntoDraft, canReplyInThread = true),
            initialActionsFor = actionsFor,
            initialConfirming = confirming,
            emoji = if (moreHook || reactFor != null || panel) storyEmojiData() else null,
            initialReactFor = reactFor,
            initialEmojiPanel = panel,
            gifs = gifs,
            initialGifTab = gifTab,
        )
    } }
}

/** GIF previews for the stories: still pictures in the theme's colours. */
@Composable
private fun WithStoryGifs(content: @Composable () -> Unit) {
    val palette = Kit.palette
    val pictures = remember(palette) {
        val looks = listOf(
            storyImage(200, 150, palette.accent, palette.surface),
            storyImage(200, 150, palette.positive, palette.surface),
            storyImage(200, 150, palette.warning, palette.accent),
        )
        RemotePictures { url, _ -> MutableStateFlow(RemotePicture.Still(looks[(url.filter { it.isDigit() }.toIntOrNull() ?: 0) % looks.size])) }
    }
    CompositionLocalProvider(LocalRemotePictures provides pictures) { content() }
}

private val STORY_GIFS = GifTab(
    panel = GifPanel.Results((1..8).map { GifItem("g$it", "Fixture GIF $it", "https://media.example/gif-$it.gif") }, more = true),
)

private val DM_HEADER = ChatHeaderModel("Priya Raman", dm = DmHeaderModel(isGroup = false, people = listOf(DmPerson("u-priya", "Priya Raman")), online = true))

private val MODERATOR = MessageRights(pin = true, unpin = true, removeAny = true)

private val PEOPLE = ReactionPeopleModel(
    "m1",
    listOf(
        ReactionPeopleGroup("👍", "👍", "👍", 18, listOf(ReactionPerson("u-me", "You"), ReactionPerson("u-sam", "Sam"), ReactionPerson("u-noor", "Noor")), more = 15),
        ReactionPeopleGroup("😂", "😂", "😂", 1, listOf(ReactionPerson("u-ivan", "Ivan with a display name far too long for one phone line")), more = 0),
    ),
)

val ACTION_STORIES: List<Story> = listOf(
    Story("screen-reactions") {
        Chat(
            ready(
                listOf(
                    THREAD[0].copy(
                        reactions = listOf(
                            reaction("👍", 3, mine = true),
                            reaction("😂", 1),
                            reaction("🎉", 1200),
                            reaction("😮", 12),
                            reaction("😢", 7, busy = true),
                            reaction("🔥", 2),
                            reaction("❓", 4, key = "custom:e1").copy(label = "Custom emoji"),
                            reaction("🙏", 999),
                            reaction("👏", 5, mine = true),
                        ),
                    ),
                    THREAD[1],
                    THREAD[2],
                ),
            ),
        )
    },
    Story("screen-actions-own") { Chat(ready(THREAD), actionsFor = 2) },
    Story("screen-actions-other") { Chat(ready(THREAD), actionsFor = 1) },
    Story("screen-actions-moderator") { Chat(ready(THREAD, MODERATOR), actionsFor = 3) },
    Story("screen-actions-unpin") { Chat(ready(THREAD.map { if (it.key == 3L) it.copy(pinned = true) else it }, MODERATOR), actionsFor = 3) },
    Story("screen-actions-dm") {
        Chat(ready(THREAD, MessageRights(inDm = true)), DM_HEADER, actionsFor = 2)
    },
    Story("screen-actions-dm-other") {
        Chat(ready(THREAD, MessageRights(inDm = true)), DM_HEADER, actionsFor = 1)
    },
    Story("screen-actions-read-only") { Chat(ready(THREAD, MessageRights(canReact = false)), actionsFor = 3) },
    // Posting is off here, replying in threads is not.
    Story("screen-actions-read-only-channel") {
        Chat(ready(THREAD), actionsFor = 1, access = ComposerAccess.Blocked("Only Moderator can post in #general", BlockedKind.ReadOnly))
    },
    Story("screen-actions-more-hook") { Chat(ready(THREAD), actionsFor = 1, moreHook = true) },
    Story("screen-actions-delete-confirm") { Chat(ready(THREAD), actionsFor = 2, confirming = true) },
    // A moderator removing someone else's message gives a reason (#1190).
    Story("screen-actions-removal-confirm") { Chat(ready(THREAD, MODERATOR), actionsFor = 3, confirming = true) },
    Story("screen-actions-delete-replies") {
        Chat(ready(THREAD.map { if (it.key == 2L) it.copy(replyCount = 3) else it }), actionsFor = 2, confirming = true)
    },
    // The emoji picker (D10 PR 5): "More reactions" as a sheet, and the composer's panel under the field.
    Story("screen-emoji-reaction-sheet") { Chat(ready(THREAD), reactFor = 1) },
    Story("screen-emoji-composer-panel") { Chat(ready(THREAD), panel = true) },
    // The GIF tab (#1060, Discord's phone picker): the panel's tabs, the grid, the notice while
    // pictures from other sites are off, and no tabs while editing (an edit can't send a GIF).
    Story("screen-composer-panel-tabs") { Chat(ready(THREAD), panel = true, gifs = GifTab()) },
    Story("screen-composer-panel-gifs") { Chat(ready(THREAD), panel = true, gifs = STORY_GIFS, gifTab = true) },
    Story("screen-composer-panel-gifs-notice") { Chat(ready(THREAD), panel = true, gifs = GifTab(panel = GifPanel.Notice(GifAllow.Ready)), gifTab = true) },
    Story("screen-composer-edit-panel-no-gifs") { Chat(ready(THREAD), mode = ComposerMode.Editing("m2"), draft = "On it 👍", panel = true, gifs = STORY_GIFS) },
    // Community emoji reactions drawn as their images (and one that can't be), in the chips.
    Story("screen-reactions-custom") {
        Chat(
            ready(
                listOf(
                    THREAD[0].copy(
                        reactions = listOf(
                            reaction("👍", 3),
                            reaction("❓", 14, mine = true, key = "custom:e1", label = "party_parrot").copy(customFileId = "emoji-1"),
                            reaction("❓", 2, key = "custom:e2", label = "ship_it").copy(customFileId = "emoji-2"),
                            reaction("❓", 1, key = "custom:e9", label = "Custom emoji"),
                        ),
                    ),
                    THREAD[1],
                    THREAD[2],
                ),
            ),
        )
    },
    Story("screen-reaction-people-custom") {
        Chat(
            ready(
                THREAD,
                people = ReactionPeopleModel(
                    "m1",
                    listOf(
                        ReactionPeopleGroup("custom:e1", "❓", "party_parrot", 14, listOf(ReactionPerson("u-me", "You"), ReactionPerson("u-sam", "Sam")), more = 12, customFileId = "emoji-1"),
                        ReactionPeopleGroup("👍", "👍", "thumbs up", 3, listOf(ReactionPerson("u-noor", "Noor")), more = 2),
                    ),
                ),
            ),
        )
    },
    Story("screen-reaction-people") { Chat(ready(THREAD, people = PEOPLE)) },
    Story("screen-reaction-people-pictures") {
        val pictures = mapOf("u-me" to "avatar-warm-me", "u-sam" to "avatar-sam", "u-noor" to "slow-noor")
        Chat(ready(THREAD, people = PEOPLE.copy(groups = PEOPLE.groups.map { g -> g.copy(people = g.people.map { it.copy(avatarFileId = pictures[it.id]) }) })))
    },
    Story("screen-actions-problem") { Chat(ready(THREAD, problem = "Couldn't delete the message. Try again.")) },
    // Reply and Edit (PR 3b): the composer's bar, Save for an edit, and the panel open over a mode.
    Story("screen-composer-reply") {
        Chat(ready(THREAD), mode = ComposerMode.Replying("m1", "Priya Raman", "Has anyone looked at the new brief yet?"), draft = "Yes, reading it now")
    },
    Story("screen-composer-reply-long") {
        Chat(
            ready(THREAD),
            mode = ComposerMode.Replying(
                "m1",
                "Ivan with a display name far too long for one phone line",
                "A first line that goes on and on well past the width of any phone screen, so it has to be cut short",
            ),
        )
    },
    Story("screen-composer-edit") { Chat(ready(THREAD), mode = ComposerMode.Editing("m2"), draft = "On it, give me fifteen minutes.") },
    Story("screen-composer-edit-blank") { Chat(ready(THREAD), mode = ComposerMode.Editing("m2")) },
    Story("screen-composer-edit-panel") { Chat(ready(THREAD), mode = ComposerMode.Editing("m2"), draft = "On it 👍", panel = true) },
    Story("screen-composer-reply-dm") {
        Chat(ready(THREAD, MessageRights(inDm = true)), header = DM_HEADER, mode = ComposerMode.Replying("m1", "Priya Raman", "Has anyone looked at the new brief yet?"))
    },
    Story("screen-composer-edit-problem") {
        Chat(ready(THREAD, problem = MessageActionText.COULDNT_EDIT), mode = ComposerMode.Editing("m2"), draft = "On it, give me fifteen minutes.")
    },
    Story("screen-composer-edit-kept") {
        Chat(ready(THREAD, problem = MessageActionText.SAVE_OR_CANCEL_EDIT), mode = ComposerMode.Editing("m2"), draft = "On it, give me fifteen minutes.")
    },
    Story("screen-composer-edit-shared") {
        Chat(ready(THREAD), mode = ComposerMode.Editing("m2"), draft = "On it, give me fifteen minutes.", sharedIntoDraft = true)
    },
)
