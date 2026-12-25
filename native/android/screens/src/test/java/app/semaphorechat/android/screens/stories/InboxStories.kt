// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.kit.layout.PhonePane
import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.BlockedDmText
import app.semaphorechat.android.screens.BlockedKind
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.ComposerAccess
import app.semaphorechat.android.screens.ComposerModel
import app.semaphorechat.android.screens.DmCallMode
import app.semaphorechat.android.screens.DmCallModel
import app.semaphorechat.android.screens.DmHeaderModel
import app.semaphorechat.android.screens.DmItem
import app.semaphorechat.android.screens.DmPerson
import app.semaphorechat.android.screens.FriendsSummary
import app.semaphorechat.android.screens.InboxActions
import app.semaphorechat.android.screens.InboxCounts
import app.semaphorechat.android.screens.InboxModel
import app.semaphorechat.android.screens.InboxScreen
import app.semaphorechat.android.screens.InboxTab
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LoungeScreen
import app.semaphorechat.android.screens.MentionAction
import app.semaphorechat.android.screens.MentionItem
import app.semaphorechat.android.screens.MentionOptions
import app.semaphorechat.android.screens.inboxRows

/** Friday 18 September 2026, 20:30 UTC: "now" in every inbox story. */
private const val NOW = 1_789_763_400_000L
private const val MINUTE = 60_000L
private const val DAY = 24 * 60 * MINUTE

private val FORMAT = ChatFormat.fixed(NOW)

private val COMMUNITIES = Load.Ready(
    listOf(
        CommunitySummary("c-couch", "Couch Co-op", unread = true),
        CommunitySummary("c-lumen", "Lumen Studio", mentions = 1, unread = true),
        CommunitySummary("c-trail", "Trailheads"),
    ),
)

private val PRIYA = DmPerson("u-priya", "Priya Raman")
private val SAM = DmPerson("u-sam", "Sam")
private val NOOR = DmPerson("u-noor", "Noor")
private val DIEGO = DmPerson("u-diego", "Diego")
private val GRACE = DmPerson("u-grace", "gracie")

private val DMS = listOf(
    DmItem("dm-priya", "Priya Raman", false, listOf(PRIYA), "See you at the shoot tomorrow!", NOW - 3 * MINUTE, unread = 2, online = true),
    DmItem(
        "dm-launch",
        "Launch crew 🚀",
        true,
        listOf(SAM, NOOR, DIEGO),
        "Sam: Signed off. Ship it.",
        NOW - 70 * MINUTE,
        unread = 3,
    ),
    DmItem("dm-grace", "gracie", false, listOf(GRACE), "haha same", NOW - DAY - 5 * MINUTE, online = false),
    DmItem("dm-new", "Diego", false, listOf(DIEGO), null, null, online = false),
)

private val MENTIONS = listOf(
    MentionItem("n1", "Noor in #design", "@alex can you look at the type scale?", NOOR, NOW - 20 * MINUTE, read = false, isMention = true),
    MentionItem("n3", "Priya in #design", "Mentioned everyone: @channel the type scale is ready for review", PRIYA, NOW - 10 * MINUTE, read = false, isMention = true),
    MentionItem("n2", "Sam replied in #general", "Agreed, Friday works", SAM, NOW - 3 * DAY, read = true, isMention = false),
)

private val COUNTS = InboxCounts(directMessages = 5, mentions = 2)

private val none: () -> Unit = {}
private val ignore: (String) -> Unit = {}

@Composable
private fun Inbox(model: InboxModel, friends: FriendsSummary? = null) = InboxScreen(
    communities = COMMUNITIES,
    inbox = model,
    format = FORMAT,
    actions = InboxActions(),
    allOpen = false,
    sheetQuery = "",
    onSheetQuery = ignore,
    onOpenCommunity = ignore,
    onOpenAll = none,
    onCloseAll = none,
    friends = friends,
)

private fun ready(tab: InboxTab, dms: List<DmItem> = DMS, mentions: List<MentionItem> = MENTIONS, counts: InboxCounts = COUNTS) =
    InboxModel(
        tab = tab,
        counts = counts,
        dms = Load.Ready(dms),
        mentions = Load.Ready(mentions),
        // The app's order is core's; a story puts its rows newest first.
        order = inboxRows(InboxTab.All, dms, mentions, emptyList()).sortedByDescending { it.atMs }.map { it.key },
    )

private const val LONG_NAME = "Someone With A Name Long Enough To Never Fit On One Phone Row"

/** A long list: names, previews and counts that overflow, and groups of every size. */
private val LONG_DMS = listOf(
    DmItem("l1", LONG_NAME, false, listOf(DmPerson("u-long", LONG_NAME)), "A preview that goes on and on well past the end of the row, as messages do", NOW - MINUTE, unread = 120, online = true),
    DmItem("l2", "Priya Raman, Sam", true, listOf(PRIYA, SAM), "You: two people", NOW - 2 * MINUTE),
    DmItem(
        "l3",
        "Priya Raman, Sam + 3",
        true,
        listOf(PRIYA, SAM, NOOR, DIEGO, GRACE),
        "Noor: five of us",
        NOW - 400 * DAY,
        unread = 1,
    ),
) + DMS

private fun text(value: String) = listOf(ChatPiece(value))

private fun message(key: Long, author: DmPerson, minutesAgo: Long, words: String) =
    ChatMessage(key, "m$key", author.id, author.name, NOW - minutesAgo * MINUTE, text(words))

private val DM_CONVERSATION = listOf(
    message(1, PRIYA, 30, "Are we still on for the shoot tomorrow?"),
    message(2, DmPerson("u-me", "Alex"), 25, "Yes! 9am at the studio."),
    message(3, PRIYA, 3, "See you at the shoot tomorrow!"),
)

private val GROUP_CONVERSATION = listOf(
    message(1, SAM, 90, "Final build is up."),
    message(2, NOOR, 80, "Checked the release notes, all good."),
    message(3, SAM, 70, "Signed off. Ship it."),
)

@Composable
private fun DmChat(header: ChatHeaderModel, chat: ChatModel, composer: ComposerModel = ComposerModel()) {
    WithImages { ChatScreen(header, chat, FORMAT, ChatActions(), composer = composer) }
}

/** A 1:1 with someone the reader blocked (#1259): the notice with Unblock, [busy] while it goes. */
private fun blockedComposer(busy: Boolean) =
    ComposerModel(ComposerAccess.Blocked(BlockedDmText.NOTICE, BlockedKind.BlockedUser(PRIYA.id, busy)))

// As the app draws a DM's header: always with its call buttons (idle unless a story says otherwise).
private val ONE_TO_ONE = ChatHeaderModel("Priya Raman", dm = DmHeaderModel(isGroup = false, people = listOf(PRIYA), online = true), call = DmCallModel())
private val GROUP = ChatHeaderModel("Launch crew 🚀", dm = DmHeaderModel(isGroup = true, people = listOf(SAM, NOOR, DIEGO)), call = DmCallModel(isGroup = true))

val INBOX_STORIES: List<Story> = listOf(
    Story("screen-inbox-all") { Inbox(ready(InboxTab.All)) },
    // H4: the conversation whose call you are in.
    Story("screen-inbox-in-call") { Inbox(ready(InboxTab.Messages, DMS.map { if (it.id == "dm-priya") it.copy(inCall = true) else it })) },
    Story("screen-inbox-messages") { Inbox(ready(InboxTab.Messages)) },
    // The Friends entry above the tabs: online friends, and a badge for requests waiting on you.
    Story("screen-inbox-friends") { Inbox(ready(InboxTab.All), FriendsSummary(online = 3)) },
    Story("screen-inbox-friends-requests") { Inbox(ready(InboxTab.All), FriendsSummary(online = 0, incoming = 2)) },
    Story("screen-inbox-mentions") { Inbox(ready(InboxTab.Mentions)) },
    Story("screen-inbox-loading") { Inbox(InboxModel(counts = COUNTS)) },
    Story("screen-inbox-failed") {
        Inbox(InboxModel(counts = COUNTS, dms = Load.Failed("Can't reach the server. Check your connection and try again."), mentions = Load.Ready(MENTIONS)))
    },
    Story("screen-inbox-empty") { Inbox(ready(InboxTab.All, emptyList(), emptyList(), InboxCounts())) },
    Story("screen-inbox-messages-empty") { Inbox(ready(InboxTab.Messages, emptyList(), MENTIONS, InboxCounts(mentions = 1))) },
    Story("screen-inbox-mentions-empty") { Inbox(ready(InboxTab.Mentions, DMS, emptyList(), InboxCounts(directMessages = 5))) },
    Story("screen-inbox-mentions-marking") { Inbox(ready(InboxTab.Mentions).copy(markingAll = true)) },
    // #1180: older mentions page in at the end; a mention's options sheet.
    Story("screen-inbox-mentions-loading-more") { Inbox(ready(InboxTab.Mentions).copy(hasMore = true, loadingMore = true)) },
    Story("screen-inbox-mentions-more-failed") {
        Inbox(ready(InboxTab.Mentions).copy(hasMore = true, moreFailed = "Service Unavailable (503)"))
    },
    Story("screen-inbox-all-more") { Inbox(ready(InboxTab.All).copy(hasMore = true)) },
    Story("screen-inbox-mentions-empty-more") {
        Inbox(ready(InboxTab.Mentions, DMS, emptyList(), InboxCounts(directMessages = 5)).copy(hasMore = true, loadingMore = true))
    },
    Story("screen-inbox-mention-options") { Inbox(ready(InboxTab.Mentions).copy(options = MentionOptions("n1"))) },
    Story("screen-inbox-mention-options-read") { Inbox(ready(InboxTab.Mentions).copy(options = MentionOptions("n2"))) },
    Story("screen-inbox-mention-options-dismissing") {
        Inbox(ready(InboxTab.Mentions).copy(options = MentionOptions("n1", busy = MentionAction.Dismiss)))
    },
    Story("screen-inbox-mention-options-failed") {
        Inbox(
            ready(InboxTab.Mentions).copy(
                options = MentionOptions(
                    "n1",
                    failed = MentionAction.Dismiss,
                    error = "This notification can't be dismissed right now because the server is busy. Try again in a few minutes.",
                ),
            ),
        )
    },
    Story("screen-inbox-long") { Inbox(ready(InboxTab.All, LONG_DMS, MENTIONS, InboxCounts(directMessages = 124, mentions = 1))) },
    Story("screen-lounge-inbox-badge") {
        LoungeScreen(COMMUNITIES, null, false, "", ignore, ignore, none, none, ignore, none, inboxCount = 7)
    },
    Story("screen-dm-chat") { DmChat(ONE_TO_ONE, ChatModel(face = ChatFace.Ready, messages = DM_CONVERSATION, atStart = true)) },
    Story("screen-dm-group-chat") { DmChat(GROUP, ChatModel(face = ChatFace.Ready, messages = GROUP_CONVERSATION, atStart = true)) },
    Story("screen-dm-empty") {
        DmChat(
            ChatHeaderModel("Diego", dm = DmHeaderModel(isGroup = false, people = listOf(DIEGO), online = false)),
            ChatModel(face = ChatFace.Ready, atStart = true),
        )
    },
    Story("screen-dm-loading") { DmChat(ONE_TO_ONE, ChatModel()) },
    // DM calls: the header's call buttons, its ring prompt (also while in another call), and the
    // call yours ("Open call").
    Story("screen-dm-call-idle") {
        DmChat(ONE_TO_ONE.copy(call = DmCallModel()), ChatModel(face = ChatFace.Ready, messages = DM_CONVERSATION, atStart = true))
    },
    Story("screen-dm-call-ringing") {
        DmChat(
            ONE_TO_ONE.copy(call = DmCallModel(DmCallMode.Ringing, caller = "Priya Raman")),
            ChatModel(face = ChatFace.Ready, messages = DM_CONVERSATION, atStart = true),
        )
    },
    Story("screen-dm-call-ringing-elsewhere") {
        DmChat(
            GROUP.copy(call = DmCallModel(DmCallMode.Ringing, caller = "Launch crew 🚀", isGroup = true, elsewhere = "Late-night Lounge with a very long name")),
            ChatModel(face = ChatFace.Ready, messages = GROUP_CONVERSATION, atStart = true),
        )
    },
    // A 1:1 with someone the reader blocked: the notice with Unblock in place of the composer, and
    // the call buttons off (#1259). Busy while the unblock is on its way.
    Story("screen-dm-blocked") {
        DmChat(ONE_TO_ONE, ChatModel(face = ChatFace.Ready, messages = DM_CONVERSATION, atStart = true), blockedComposer(busy = false))
    },
    Story("screen-dm-blocked-unblocking") {
        DmChat(ONE_TO_ONE, ChatModel(face = ChatFace.Ready, messages = DM_CONVERSATION, atStart = true), blockedComposer(busy = true))
    },
    Story("screen-dm-call-in-call") {
        DmChat(ONE_TO_ONE.copy(call = DmCallModel(DmCallMode.InCall)), ChatModel(face = ChatFace.Ready, messages = DM_CONVERSATION, atStart = true))
    },
)

/** The inbox as the Lounge's list with [selectedDmId] or Friends open, and [centre] beside it. */
@Composable
internal fun WideInbox(
    selectedDmId: String? = null,
    friendsSelected: Boolean = false,
    phonePane: PhonePane = PhonePane.Left,
    right: (@Composable () -> Unit)? = null,
    rightLabel: String = "",
    centre: @Composable () -> Unit,
) = InboxScreen(
    communities = COMMUNITIES,
    inbox = ready(InboxTab.All),
    format = FORMAT,
    actions = InboxActions(),
    allOpen = false,
    sheetQuery = "",
    onSheetQuery = ignore,
    onOpenCommunity = ignore,
    onOpenAll = none,
    onCloseAll = none,
    friends = FriendsSummary(online = 3),
    selectedDmId = selectedDmId,
    friendsSelected = friendsSelected,
    centre = centre,
    phonePane = phonePane,
    right = right,
    rightLabel = rightLabel,
)

/** Priya's conversation as the Lounge's centre. */
@Composable
internal fun WideDm() {
    DmChat(ONE_TO_ONE.copy(firstLevel = true), ChatModel(face = ChatFace.Ready, messages = DM_CONVERSATION, atStart = true))
}

internal const val WIDE_DM = "dm-priya"
