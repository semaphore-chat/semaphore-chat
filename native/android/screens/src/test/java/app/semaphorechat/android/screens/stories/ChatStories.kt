// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.CompositionLocalProvider
import app.semaphorechat.android.screens.LocalAuthorColours
import app.semaphorechat.android.kit.stories.WithRoleColours
import app.semaphorechat.android.kit.stories.STORY_BLUE
import app.semaphorechat.android.kit.stories.STORY_PINK
import app.semaphorechat.android.kit.stories.STORY_GREEN
import app.semaphorechat.android.kit.stories.STORY_ORANGE
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.chat.AudioPhase
import app.semaphorechat.android.kit.chat.AudioPlayback
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.MentionTarget
import app.semaphorechat.android.kit.chat.PieceKind
import app.semaphorechat.android.kit.chat.PieceStyle
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.AttachmentLook
import app.semaphorechat.android.screens.AttachmentModel
import app.semaphorechat.android.screens.BlockedKind
import app.semaphorechat.android.screens.ChannelIcon
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatConnection
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.ComposerAccess
import app.semaphorechat.android.screens.ComposerMode
import app.semaphorechat.android.screens.ComposerModel
import app.semaphorechat.android.screens.DmHeaderModel
import app.semaphorechat.android.screens.DmPerson
import app.semaphorechat.android.screens.JumpLabel
import app.semaphorechat.android.screens.MentionSuggestion
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.PickedFileModel
import app.semaphorechat.android.screens.PreparingModel
import app.semaphorechat.android.screens.QuoteItem
import app.semaphorechat.android.screens.ReactionModel
import app.semaphorechat.android.screens.ReactionPerson
import app.semaphorechat.android.screens.SeenByModel
import app.semaphorechat.android.screens.SeenBySheet
import app.semaphorechat.android.screens.SuggestionKind
import app.semaphorechat.android.screens.ThreadHeaderModel
import app.semaphorechat.android.screens.ThreadScreen
import app.semaphorechat.android.screens.UnreadModel
import app.semaphorechat.android.screens.UploadModel

/** Friday 18 September 2026, 20:30 UTC: "now" in every chat story. */
private const val NOW = 1_789_763_400_000L
private const val MINUTE = 60_000L
private const val DAY = 24 * 60 * MINUTE

private val FORMAT = ChatFormat.fixed(NOW)
private val HEADER = ChatHeaderModel("design", ChannelIcon.Hash, "Lumen Studio")

private fun text(value: String) = listOf(ChatPiece(value))

private fun message(
    key: Long,
    author: String,
    authorId: String,
    minutesAgo: Long,
    pieces: List<ChatPiece>,
    state: MessageState = MessageState.Sent,
    continues: Boolean = false,
) = ChatMessage(key, "m$key", authorId, author, NOW - minutesAgo * MINUTE, pieces, state = state, continues = continues)

/** A day ago and today, grouped and not, with every kind of row the read side draws. */
private val CONVERSATION: List<ChatMessage> = listOf(
    message(1, "Sam", "u-sam", DAY / MINUTE + 30, text("Kick-off notes are in the doc.")),
    message(2, "Sam", "u-sam", DAY / MINUTE + 29, text("Shout if anything is missing."), continues = true),
    message(3, "Priya Raman", "u-priya", 42, text("Morning! Has anyone looked at the new brief yet?")).copy(replyCount = 2),
    message(4, "Priya Raman", "u-priya", 41, text("It's in the shared folder.")),
    message(
        5,
        "Noor",
        "u-noor",
        30,
        listOf(
            ChatPiece("@Mike", PieceKind.Mention(MentionTarget.User("u-me"), mine = true)),
            ChatPiece(" can you check the "),
            ChatPiece("type scale", style = PieceStyle(bold = true)),
            ChatPiece(" in "),
            ChatPiece("#design-system", PieceKind.Mention(MentionTarget.Channel("ch-ds", "c-1"))),
            ChatPiece("? "),
            ChatPiece("https://lumen.studio/type", PieceKind.Link("https://lumen.studio/type")),
        ),
    ).copy(mentionsMe = true),
    message(6, "Ivan", "u-ivan", 20, text("Looks good to me.")).copy(replyTo = QuoteItem("Priya Raman", "It's in the shared folder."), edited = true),
    message(7, "Mae", "u-mae", 12, text("moodboard")).copy(
        attachments = listOf(AttachmentModel("img-mood", "moodboard.png", "image/png", 2_202_010, AttachmentLook.Image, 320f, 180f, thumbnail = true)),
    ),
    message(8, "Sam", "u-sam", 8, emptyList()).copy(removed = true),
    message(
        9,
        "Ivan",
        "u-ivan",
        5,
        listOf(
            ChatPiece("Use "),
            ChatPiece("npm run tokens", style = PieceStyle(code = true)),
            ChatPiece(" then:\n"),
            ChatPiece("pnpm --filter design build\npnpm --filter design test -- --watch=false", PieceKind.CodeBlock),
        ),
    ),
    message(10, "You", "u-me", 1, text("On it, give me ten minutes.")),
)

/** "Seen by" in DMs (#1173): a 1:1 with Priya and a group of five. */
private val DM_ONE = ChatHeaderModel("Priya Raman", dm = DmHeaderModel(isGroup = false, people = listOf(DmPerson("u-priya", "Priya Raman")), online = true))
private val DM_GROUP = ChatHeaderModel(
    "Launch crew",
    dm = DmHeaderModel(isGroup = true, people = listOf(DmPerson("u-sam", "Sam"), DmPerson("u-noor", "Noor"), DmPerson("u-ivan", "Ivan"))),
)

private val DM_ROWS: List<ChatMessage> = listOf(
    message(31, "Priya Raman", "u-priya", 40, text("Did the new type scale land?")),
    message(32, "You", "u-me", 35, text("Yes, it's on main.")).copy(mine = true),
    message(33, "Priya Raman", "u-priya", 20, text("Lovely. I'll look after lunch.")),
    message(34, "You", "u-me", 3, text("Shout if the headings feel tight.")).copy(mine = true),
)

private val SAM = ReactionPerson("u-sam", "Sam")
private val NOOR = ReactionPerson("u-noor", "Noor")
private val IVAN = ReactionPerson("u-ivan", "Ivan")
private val MAE = ReactionPerson("u-mae", "Mae")
private val DIEGO = ReactionPerson("u-diego", "Diego")

private val SEEN_ONE = SeenByModel(34, "m34", listOf(ReactionPerson("u-priya", "Priya Raman")), count = 1)
private val SEEN_GROUP = SeenByModel(34, "m34", listOf(SAM, NOOR, IVAN, MAE, DIEGO), count = 5)

private fun dm(seen: SeenByModel?, rows: List<ChatMessage> = DM_ROWS) = ready(rows).copy(seen = seen)

@Composable
private fun Chat(
    chat: ChatModel,
    header: ChatHeaderModel = HEADER,
    draft: TextFieldValue = TextFieldValue(),
    composer: ComposerModel = ComposerModel(),
    attaching: Boolean = false,
    actions: ChatActions = ChatActions(),
    audio: AudioPlayback = AudioPlayback(),
) {
    WithImages { ChatScreen(header, chat, FORMAT, actions, draft = draft, composer = composer, attaching = attaching, audio = audio) }
}

/** Every kind of file on a row, and a send whose files are still on their way. */
private val WITH_FILES: List<ChatMessage> = listOf(
    message(30, "Priya Raman", "u-priya", 30, text("Shots from the shoot")).copy(
        attachments = listOf(
            AttachmentModel("img-1", "shoot-01.jpg", "image/jpeg", 3_400_000, AttachmentLook.Image, 320f, 180f, thumbnail = true),
            AttachmentModel("img-tall", "shoot-02.jpg", "image/jpeg", 2_900_000, AttachmentLook.Image, 135f, 240f, thumbnail = true),
        ),
    ),
    message(31, "Sam", "u-sam", 20, emptyList()).copy(
        attachments = listOf(AttachmentModel("img-v", "walkthrough.mp4", "video/mp4", 8_800_000, AttachmentLook.Video, 320f, 180f, thumbnail = true)),
    ),
    message(32, "Sam", "u-sam", 19, text("And the brief"), continues = true).copy(
        attachments = listOf(
            AttachmentModel("f-1", "Brief — final v3.pdf", "application/pdf", 1_250_000, AttachmentLook.File),
            AttachmentModel("f-2", "theme.ogg", "audio/ogg", 640_000, AttachmentLook.File),
            AttachmentModel("broken", "damaged.png", "image/png", 120, AttachmentLook.Image, 240f, 160f, thumbnail = true),
        ),
    ),
    message(33, "You", "u-me", 1, text("Uploading mine"), MessageState.Pending).copy(
        clientNonce = "n33",
        uploads = listOf(
            UploadModel(1u, "render.png", 4_000_000, 2_400_000),
            UploadModel(2u, "archive.zip", 9_900_000, 0, failed = "The file is too large for this server"),
        ),
    ),
)

private val PICKED = listOf(
    PickedFileModel("holiday.jpg", 4_200_000),
    PickedFileModel("notes.txt", 12_000),
    PickedFileModel("a file name long enough that it cannot fit on one phone line at all.tar.gz", 10L * 1024 * 1024),
)

private fun suggestion(kind: SuggestionKind, id: String, label: String, insert: String, detail: String? = insert.takeIf { kind == SuggestionKind.User }) =
    MentionSuggestion(kind, id, label, insert, detail = detail)

/** Forty rows, three authors, a few minutes apart. */
private val LONG: List<ChatMessage> = (1L..40L).map { n ->
    message(n, if (n % 3 == 0L) "Priya Raman" else "Sam", if (n % 3 == 0L) "u-priya" else "u-sam", 200 - n * 4, text("Message number $n in a long conversation"), continues = n % 3 == 2L)
}

private fun ready(messages: List<ChatMessage>, atStart: Boolean = false) =
    ChatModel(face = ChatFace.Ready, messages = messages, atStart = atStart)

private val THREAD_PARENT = message(40, "Priya Raman", "u-priya", 60, text("Has anyone tried the new type scale?")).copy(replyCount = 4)

private val THREAD_REPLIES: List<ChatMessage> = listOf(
    message(41, "Sam", "u-sam", 55, text("Just did, it reads much better.")),
    message(42, "Noor", "u-noor", 50, text("Agreed. The headings are calmer now.")).copy(mentionsMe = true),
    message(43, "Ivan", "u-ivan", 45, text("One nit: the small text is a touch tight.")),
    message(44, "You", "u-me", 40, text("I'll tighten the meta line.")),
)

@Composable
private fun ThreadChat(
    chat: ChatModel,
    thread: ThreadHeaderModel = ThreadHeaderModel(following = true, loading = false, replyCount = 4),
    parent: ChatMessage? = THREAD_PARENT,
    channelName: String = "design",
    draft: TextFieldValue = TextFieldValue(),
    composer: ComposerModel = ComposerModel(),
) {
    WithImages {
        ThreadScreen(
            thread = thread,
            channelName = channelName,
            backLabel = "Back to #$channelName",
            parent = parent,
            chat = chat,
            format = FORMAT,
            actions = ChatActions(),
            draft = draft,
            composer = composer,
        )
    }
}

val CHAT_STORIES: List<Story> = listOf(
    // Names and quoted names in role colours; the row that mentions the reader draws them in `text`.
    Story("screen-chat-role-colours") {
        WithRoleColours {
            CompositionLocalProvider(
                LocalAuthorColours provides mapOf("u-sam" to STORY_BLUE, "u-priya" to STORY_PINK, "u-noor" to STORY_GREEN, "u-ivan" to STORY_ORANGE),
            ) {
                Chat(ready(CONVERSATION.map { if (it.replyTo != null) it.copy(replyTo = it.replyTo?.copy(authorId = "u-priya")) else it }, atStart = true))
            }
        }
    },
    Story("screen-chat-loading") { Chat(ChatModel()) },
    Story("screen-chat-failed") { Chat(ChatModel(face = ChatFace.Failed("Can't reach the server. Check your connection and try again."))) },
    Story("screen-chat-empty") { Chat(ready(emptyList(), atStart = true)) },
    Story("screen-chat-list") { Chat(ready(CONVERSATION)) },
    // Quotes of webhook posts: marked as an app, and a long name is cut before the mark.
    Story("screen-chat-quote-webhook") {
        Chat(
            ready(
                listOf("Build bot", "Continuous integration bot for the release branch").mapIndexed { i, name ->
                    message(i + 1L, "Ivan", "u-ivan", 2L - i, text("looking"))
                        .copy(replyTo = QuoteItem(name, "Build 42 failed on main", mark = "(APP)"))
                },
            ),
        )
    },
    // Priya and Sam have pictures, Noor's is still loading and Ivan's fails: both keep their initials.
    Story("screen-chat-avatars") {
        val pictures = mapOf("u-priya" to "avatar-warm-priya", "u-sam" to "avatar-sam", "u-noor" to "slow-noor", "u-ivan" to "broken-ivan")
        Chat(ready(CONVERSATION.map { it.copy(authorAvatarFileId = pictures[it.authorId]) }))
    },
    Story("screen-chat-start") { Chat(ready(CONVERSATION.take(3), atStart = true)) },
    Story("screen-chat-loading-older") { Chat(ready(CONVERSATION.take(3)).copy(loadingOlder = true)) },
    Story("screen-chat-older-failed") {
        Chat(ready(CONVERSATION.take(3)).copy(olderFailed = "The server answered with an error. Try again in a moment."))
    },
    Story("screen-chat-sending") {
        Chat(
            ready(
                CONVERSATION.take(4) + listOf(
                    message(20, "You", "u-me", 1, text("This one is on its way"), MessageState.Pending).copy(clientNonce = "n20"),
                    message(21, "You", "u-me", 0, text("This one didn't make it"), MessageState.Failed("You are sending messages too quickly."), continues = true).copy(clientNonce = "n21"),
                ),
            ),
        )
    },
    // Picked files being copied in: Send waits. One file of unknown size, and several with a long name.
    Story("screen-chat-preparing") {
        Chat(
            ready(CONVERSATION.take(3)),
            draft = TextFieldValue("Here they are"),
            composer = ComposerModel(files = PICKED.take(1), preparing = PreparingModel("walkthrough.mp4", 1, 1, 84L * 1024 * 1024, 300L * 1024 * 1024)),
        )
    },
    Story("screen-chat-preparing-many") {
        Chat(
            ready(CONVERSATION.take(3)),
            composer = ComposerModel(
                preparing = PreparingModel("a file name long enough that it cannot fit on one phone line at all.tar.gz", 2, 10, 1_200_000, null),
            ),
        )
    },
    Story("screen-chat-attachments") { Chat(ready(WITH_FILES)) },
    // Inline audio (#1176): the row of the take playing mid-way, and idle, failed and long-name rows.
    Story("screen-chat-audio") {
        val sounds = listOf(
            AttachmentModel("aud-1", "take-one.ogg", "audio/ogg", 640_000, AttachmentLook.File),
            AttachmentModel("aud-2", "take-two.mp3", "audio/mpeg", 1_240_000, AttachmentLook.File),
            AttachmentModel("aud-3", "damaged.ogg", "audio/ogg", 120_000, AttachmentLook.File),
            AttachmentModel("aud-4", "a recording name long enough that it cannot fit on one phone line at all.ogg", "audio/ogg", 940_000, AttachmentLook.File),
        )
        Chat(ready(listOf(message(70, "Sam", "u-sam", 9, text("The two takes")).copy(attachments = sounds))), audio = AudioPlayback("aud-2", AudioPhase.Playing, 42_000, 185_000))
    },
    // With a camera app: Take a photo and Record a video (#1178).
    Story("screen-chat-attach-sheet") { Chat(ready(CONVERSATION), attaching = true, actions = ChatActions(onTakePhoto = {}, onRecordVideo = {})) },
    // No camera app on the phone: the camera rows are hidden.
    Story("screen-chat-attach-sheet-no-camera") { Chat(ready(CONVERSATION), attaching = true) },
    Story("screen-composer-files") {
        Chat(ready(CONVERSATION), draft = TextFieldValue("Here they are", TextRange(13)), composer = ComposerModel(files = PICKED))
    },
    // Pictures in the tray draw small; a file that isn't one keeps the paperclip.
    Story("screen-composer-files-pictures") {
        Chat(
            ready(CONVERSATION),
            composer = ComposerModel(
                files = listOf(
                    PickedFileModel("holiday.jpg", 4_200_000, picture = "holiday"),
                    PickedFileModel("notes.txt", 12_000),
                    PickedFileModel("damaged.png", 3_000, picture = "broken"),
                ),
            ),
        )
    },
    Story("screen-composer-files-refused") {
        Chat(ready(CONVERSATION), composer = ComposerModel(files = PICKED.take(1), fileProblem = "Maximum 10 files per message"))
    },
    // Two failures that arrived before the reader could clear the first: each on its own line.
    Story("screen-composer-files-problems") {
        Chat(
            ready(CONVERSATION),
            composer = ComposerModel(
                files = PICKED.take(1),
                fileProblem = "Couldn't read \"holiday.mov\"\nFile \"a file name long enough that it cannot fit on one phone line at all.tar.gz\" exceeds the 100 MB size limit",
            ),
        )
    },
    // @here, @channel and mention groups say what they reach (core's words).
    Story("screen-composer-mention-groups") {
        Chat(
            ready(CONVERSATION),
            draft = TextFieldValue("@", TextRange(1)),
            composer = ComposerModel(
                suggestions = listOf(
                    suggestion(SuggestionKind.Special, "here", "@here", "@here", "Notify online members in this channel"),
                    suggestion(SuggestionKind.Special, "channel", "@channel", "@channel", "Notify all members in this channel"),
                    suggestion(SuggestionKind.Alias, "g1", "@designers", "@designers", "4 members"),
                    suggestion(SuggestionKind.Alias, "g2", "@the-release-and-incident-response-on-call-group", "@the-release-and-incident-response-on-call-group", "1 member"),
                ),
            ),
        )
    },
    // Slow mode: the words stay, Send is off and the wait counts down.
    Story("screen-composer-slow-mode") {
        Chat(
            ready(CONVERSATION),
            draft = TextFieldValue("And another thing", TextRange(17)),
            composer = ComposerModel(slowmode = "Slow mode: you can send again in 42 s"),
        )
    },
    // An edit the server refused while something else was being written: offered back.
    Story("screen-composer-edit-not-saved") {
        Chat(
            ready(CONVERSATION),
            draft = TextFieldValue("Something new I was writing", TextRange(27)),
            composer = ComposerModel(refusedEdit = "The meeting moved to Thursday, not Wednesday as I wrote before, so bring the notes then"),
        )
    },
    Story("screen-composer-attach-off") { Chat(ready(CONVERSATION), composer = ComposerModel(canAttach = false)) },
    Story("screen-chat-typing-jump") {
        Chat(ready(CONVERSATION).copy(typing = "Priya and Sam are typing…", jump = JumpLabel("3 new", "Jump to latest, 3 new messages", true)))
    },
    // The unread divider (#1173): a few unread, the divider in view; many, read on below the
    // divider (the bar and Jump to latest); and the bar while the first unread isn't loaded, in
    // rows opened short of the newest.
    Story("screen-chat-unread") { Chat(ready(CONVERSATION).copy(unread = UnreadModel(afterKey = 6, count = 4))) },
    Story("screen-chat-unread-many") {
        Chat(ready(LONG).copy(unread = UnreadModel(afterKey = 8, count = 32), atLiveEdge = false, jump = JumpLabel("Jump to latest", "Jump to latest", false)))
    },
    Story("screen-chat-unread-bar") {
        Chat(ready(LONG).copy(unread = UnreadModel(afterKey = null, count = 128), atLiveEdge = false, jump = JumpLabel("Jump to latest", "Jump to latest", false)))
    },
    // "Seen by" under my newest message in a DM (#1173): seen in a 1:1, not seen yet, a group
    // with "+N", long names cut at phone width, under reactions and a thread link, kept on the
    // last sent message while a new one is on its way, and the group's list of everyone.
    Story("screen-chat-dm-seen") { Chat(dm(SEEN_ONE), header = DM_ONE) },
    Story("screen-chat-dm-not-seen") { Chat(dm(null), header = DM_ONE) },
    Story("screen-chat-dm-seen-group") { Chat(dm(SEEN_GROUP), header = DM_GROUP) },
    Story("screen-chat-dm-seen-long-names") {
        val long = SeenByModel(
            34,
            "m34",
            listOf(ReactionPerson("u-a", "Bartholomew Fitzgerald-Wainwright"), ReactionPerson("u-b", "Maximiliana Oyelaran-Castellanos")),
            count = 14,
        )
        Chat(dm(long), header = DM_GROUP)
    },
    Story("screen-chat-dm-seen-reactions") {
        val rows = DM_ROWS.dropLast(1) + DM_ROWS.last().copy(
            replyCount = 3,
            reactions = listOf(ReactionModel("👍", "👍", "thumbs up", 2, mine = false)),
        )
        Chat(dm(SEEN_GROUP.copy(readers = listOf(SAM, NOOR), count = 2), rows), header = DM_GROUP)
    },
    Story("screen-chat-dm-seen-sending") {
        val rows = DM_ROWS + message(35, "You", "u-me", 0, text("And the captions too"), MessageState.Pending, continues = true).copy(mine = true, clientNonce = "n35")
        Chat(dm(SEEN_ONE, rows), header = DM_ONE)
    },
    Story("screen-chat-dm-seen-sheet") {
        Chat(dm(SEEN_GROUP), header = DM_GROUP)
        SeenBySheet(SEEN_GROUP.copy(count = 9), onClose = {})
    },
    Story("screen-chat-reconnecting") { Chat(ready(CONVERSATION).copy(connection = ChatConnection.Reconnecting)) },
    Story("screen-chat-offline") {
        Chat(ready(CONVERSATION).copy(connection = ChatConnection.Offline, jump = JumpLabel("Jump to latest", "Jump to latest", false)))
    },
    Story("screen-chat-long") {
        val long = ChatHeaderModel("a-channel-name-that-goes-on-and-on-past-the-edge", ChannelIcon.Lock, "A community with a name far too long for a phone", members = true, menu = true)
        Chat(
            ready(
                (1L..40L).map { n ->
                    message(n, if (n % 3 == 0L) "Priya Raman" else "Sam", if (n % 3 == 0L) "u-priya" else "u-sam", 200 - n * 4, text("Message number $n in a long conversation"), continues = n % 3 == 2L)
                },
            ),
            long,
        )
    },
    Story("screen-chat-retrying") {
        Chat(
            ready(
                CONVERSATION.take(4) + listOf(
                    message(21, "You", "u-me", 0, text("Not sent, retrying"), MessageState.Failed("Not sent", retrying = true)).copy(clientNonce = "n21"),
                ),
            ),
        )
    },
    Story("screen-composer-typed") {
        Chat(ready(CONVERSATION), draft = TextFieldValue("On it, give me ten 🙂", TextRange(21)))
    },
    Story("screen-composer-long") {
        val long = (1..8).joinToString("\n") { "Line $it of a long message that wraps on a phone screen" }
        Chat(ready(CONVERSATION), draft = TextFieldValue(long, TextRange(long.length)))
    },
    Story("screen-composer-cant-post") {
        Chat(
            ready(CONVERSATION),
            HEADER.copy(name = "announcements", icon = ChannelIcon.Megaphone),
            composer = ComposerModel(ComposerAccess.Blocked("You can't send messages in #announcements", BlockedKind.NoPermission)),
        )
    },
    Story("screen-composer-read-only") {
        Chat(
            ready(CONVERSATION),
            HEADER.copy(name = "announcements", icon = ChannelIcon.Megaphone),
            composer = ComposerModel(ComposerAccess.Blocked("#announcements is read-only. Only Moderator and Admin can post.", BlockedKind.ReadOnly)),
        )
    },
    Story("screen-composer-timed-out") {
        Chat(ready(CONVERSATION), composer = ComposerModel(ComposerAccess.Blocked("Timed out, 12 min left", BlockedKind.TimedOut)))
    },
    Story("screen-composer-mentions") {
        Chat(
            ready(CONVERSATION),
            draft = TextFieldValue("Thanks @pr", TextRange(10)),
            composer = ComposerModel(
                suggestions = listOf(
                    suggestion(SuggestionKind.User, "u-priya", "Priya Raman", "@priya"),
                    suggestion(SuggestionKind.User, "u-prem", "Prem", "@prem"),
                    suggestion(SuggestionKind.User, "u-pr", "A member whose display name is far too long for one line", "@prudence_with_a_long_username"),
                ),
            ),
        )
    },
    Story("screen-composer-channels") {
        Chat(
            ready(CONVERSATION),
            draft = TextFieldValue("See #", TextRange(5)),
            composer = ComposerModel(
                suggestions = (1..9).map { suggestion(SuggestionKind.Channel, "ch-$it", "design-$it", "#design-$it") },
            ),
        )
    },
    Story("screen-composer-mentions-keyboard") {
        // The room a 360x800 phone leaves with the keyboard up: the list shrinks, the field stays.
        Box(Modifier.fillMaxWidth().height(500.dp)) {
            Chat(
                ready(CONVERSATION),
                draft = TextFieldValue("Thanks @", TextRange(8)),
                composer = ComposerModel(
                    suggestions = listOf(
                        suggestion(SuggestionKind.Special, "here", "here", "@here"),
                        suggestion(SuggestionKind.Special, "channel", "channel", "@channel"),
                    ) + (1..10).map { suggestion(SuggestionKind.User, "u-$it", "Member $it", "@member$it") },
                ),
            )
        }
    },
    Story("screen-thread") { ThreadChat(ready(THREAD_REPLIES)) },
    Story("screen-thread-not-following") {
        ThreadChat(ready(THREAD_REPLIES), thread = ThreadHeaderModel(following = false, loading = false, replyCount = 4))
    },
    Story("screen-thread-loading") { ThreadChat(ChatModel(), ThreadHeaderModel(loading = true)) },
    Story("screen-thread-failed") {
        ThreadChat(
            ChatModel(face = ChatFace.Failed("Can't reach the server. Check your connection and try again.")),
            ThreadHeaderModel(loading = false),
        )
    },
    Story("screen-thread-gone") {
        ThreadChat(
            ChatModel(face = ChatFace.Failed("Thread not found")),
            ThreadHeaderModel(loading = false, failed = "Thread not found"),
            parent = null,
        )
    },
    Story("screen-thread-parent-missing") {
        ThreadChat(ready(THREAD_REPLIES), parent = null)
    },
    Story("screen-thread-empty") {
        ThreadChat(ready(emptyList()), ThreadHeaderModel(following = true, loading = false, replyCount = 0), THREAD_PARENT.copy(replyCount = 0))
    },
    Story("screen-thread-draft") {
        ThreadChat(ready(THREAD_REPLIES), draft = TextFieldValue("I'll take the small text too", TextRange(28)))
    },
    Story("screen-thread-replying") {
        ThreadChat(
            ready(THREAD_REPLIES),
            composer = ComposerModel(mode = ComposerMode.Replying("m42", "Noor", "Agreed. The headings are calmer now.")),
        )
    },
    Story("screen-thread-later-day") {
        // The parent yesterday, its first reply today: the divider under the count.
        val parent = message(60, "Priya Raman", "u-priya", DAY / MINUTE + 30, text("Let's pick this up tomorrow.")).copy(replyCount = 4)
        ThreadChat(ready(THREAD_REPLIES), ThreadHeaderModel(following = true, loading = false, replyCount = 4), parent)
    },
    Story("screen-thread-long") {
        val parent = message(50, "A member whose display name is far too long for one phone line", "u-long", 300, text("A parent message with a long first line that wraps across a phone screen, twice over, so the thread header and the count below it stay in view.")).copy(replyCount = 30)
        val replies = (1L..30L).map { n ->
            message(50 + n, if (n % 3 == 0L) "Priya Raman" else "Sam", if (n % 3 == 0L) "u-priya" else "u-sam", 300 - n * 5, text("Reply number $n in a long thread"))
        }
        ThreadChat(ready(replies), ThreadHeaderModel(following = true, loading = false, replyCount = 30), parent)
    },
) + ACTION_STORIES

/** The `design` channel's chat as the Lounge's centre: first page over its list, so no Back arrow beside it. */
@Composable
internal fun WideChat(listShown: Boolean? = null) {
    WithImages { ChatScreen(HEADER.copy(members = true, menu = true, firstLevel = true, listShown = listShown), ready(CONVERSATION), FORMAT, ChatActions()) }
}
