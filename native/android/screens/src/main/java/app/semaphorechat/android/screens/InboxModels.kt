// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * What the inbox draws, as plain Kotlin (the web's `data/inbox.ts` and `pieces/inbox/inboxModel.ts`):
 * the app's InboxStore builds it from core's DM list and notifications, and the stories by hand.
 */

/** The inbox's tabs, in the web's order. */
enum class InboxTab(val label: String) { All("All"), Messages("Messages"), Mentions("Mentions") }

/** The inbox's texts, shared with the tests (the web's `inboxModel.ts`). */
object InboxText {
    /** The mark on the conversation whose call this phone is in, as TalkBack says it. */
    const val IN_CALL = "in call"
    const val TITLE = "Inbox"
    const val TABS = "Inbox"
    const val MARK_ALL = "Mark all read"
    const val DMS_FAILED = "Couldn't load your messages"
    const val MENTIONS_FAILED = "Couldn't load mentions"
    const val TRY_AGAIN = "Try again"
    const val NO_MESSAGES_YET = "No messages yet"
    const val CONVERSATION = "Conversation"
    const val GROUP_CHAT = "Group Chat"
    const val SOMEONE = "Someone"
    const val LIST_TAG = "inbox-list"
    const val LOADING_MORE = "Loading older mentions"
    const val MORE_FAILED = "Couldn't load older mentions"
    /** A failure's line when the server gave no words of its own. */
    const val TRY_LATER = "Something went wrong. Try again."
    const val OPTIONS = "Mention options"
    const val MARK_READ = "Mark as read"
    const val DISMISS = "Dismiss"
    const val MARK_READ_FAILED = "Couldn't mark it as read"
    const val DISMISS_FAILED = "Couldn't dismiss it"
    const val OPTIONS_TAG = "inbox-mention-options"

    fun failedTitle(action: MentionAction) = when (action) {
        MentionAction.MarkRead -> MARK_READ_FAILED
        MentionAction.Dismiss -> DISMISS_FAILED
    }

    fun emptyTitle(tab: InboxTab) = when (tab) {
        InboxTab.All -> "Nothing here yet"
        InboxTab.Messages -> "No messages yet"
        InboxTab.Mentions -> "No mentions yet"
    }

    fun emptyBody(tab: InboxTab) = when (tab) {
        InboxTab.All -> "Direct messages and mentions of you show up here."
        InboxTab.Messages -> "Your direct messages and group chats show up here."
        InboxTab.Mentions -> "When someone @mentions you or replies in your thread, it shows up here."
    }

    /** "1 new message", "4 new messages". */
    fun newMessages(count: Int) = if (count == 1) "1 new message" else "$count new messages"
}

/** Someone in a conversation, for its avatar. */
data class DmPerson(val id: String, val name: String, val avatarFileId: String? = null)

/** A conversation as an inbox row (the web's `DmConversation`). */
data class DmItem(
    val id: String,
    /** The group's name, or the people's ([dmName]). */
    val name: String,
    val isGroup: Boolean,
    /** Everyone in it but the reader. */
    val people: List<DmPerson>,
    /** "You: see you then", "Ava: sounds good", or the words alone in a 1:1; null with no messages. */
    val preview: String?,
    /** The newest message's time, for the row and the order; null with no messages. */
    val atMs: Long?,
    val unread: Int = 0,
    /** A 1:1's other person is online; null for a group. */
    val online: Boolean? = null,
    /** A 1:1's other person is online but idle. */
    val idle: Boolean = false,
    /** This phone is in the conversation's call. */
    val inCall: Boolean = false,
)

/** What kind of notification a mention row is (core's `NotificationKind`, less DMs and calls). */
enum class MentionKind { Mention, Everyone, ThreadReply, ChannelMessage }

/** A notification as a Mentions row (the web's `InboxMention`). */
data class MentionItem(
    val id: String,
    /** "aiko in #general", "aiko replied in #general", "aiko mentioned you". */
    val title: String,
    /** The message's words, else what happened ("Mentioned you"). */
    val preview: String,
    val author: DmPerson?,
    val atMs: Long,
    val read: Boolean,
    /** An @mention: the only kind that wears the @ while unread. */
    val isMention: Boolean,
)

/** One row of a tab: a conversation or a mention. */
sealed interface InboxRowItem {
    val key: String
    val atMs: Long

    data class Dm(val dm: DmItem) : InboxRowItem {
        override val key get() = "dm:${dm.id}"
        override val atMs get() = dm.atMs ?: 0L
    }

    data class Mention(val mention: MentionItem) : InboxRowItem {
        override val key get() = "mention:${mention.id}"
        override val atMs get() = mention.atMs
    }
}

/**
 * The inbox's counts (the web's `inboxUnread`): unread direct messages, and mentions of the reader
 * in text channels, one source each, so a DM is counted once (its notification is not added again).
 */
data class InboxCounts(val directMessages: Int = 0, val mentions: Int = 0) {
    val total: Int get() = directMessages + mentions

    fun of(tab: InboxTab): Int = when (tab) {
        InboxTab.All -> total
        InboxTab.Messages -> directMessages
        InboxTab.Mentions -> mentions
    }
}

/** Everything the inbox screen shows. [dms] and [mentions] load on their own; a tab combines them. */
data class InboxModel(
    val tab: InboxTab = InboxTab.All,
    val counts: InboxCounts = InboxCounts(),
    val dms: Load<List<DmItem>> = Load.Loading,
    val mentions: Load<List<MentionItem>> = Load.Loading,
    /** "Mark all read" is on its way. */
    val markingAll: Boolean = false,
    /** Core has older notifications to page in (the Mentions and All tabs read them near their end). */
    val hasMore: Boolean = false,
    /** A page of older notifications is on its way. */
    val loadingMore: Boolean = false,
    /** The last page failed: its words, until Try again. */
    val moreFailed: String? = null,
    /** A mention's options sheet, while open. */
    val options: MentionOptions? = null,
)

/** What a mention's options sheet does. */
enum class MentionAction { MarkRead, Dismiss }

/**
 * A mention's options sheet: Mark as read (while unread) and Dismiss. [busy] while one is on its
 * way; [failed] and [error] (the server's words) when one was refused.
 */
data class MentionOptions(
    val id: String,
    val busy: MentionAction? = null,
    val failed: MentionAction? = null,
    val error: String? = null,
)

/** The tab reads older notifications at its end: Mentions and All (as desktop), not Messages. */
fun InboxModel.pages(): Boolean = tab != InboxTab.Messages && (hasMore || loadingMore || moreFailed != null)

/** The rows a tab shows, newest first (All merges both lists), as the web's `inboxRows`. */
fun inboxRows(tab: InboxTab, dms: List<DmItem>, mentions: List<MentionItem>): List<InboxRowItem> {
    val dmRows = if (tab == InboxTab.Mentions) emptyList() else dms.map { InboxRowItem.Dm(it) }
    val mentionRows = if (tab == InboxTab.Messages) emptyList() else mentions.map { InboxRowItem.Mention(it) }
    return (dmRows + mentionRows).sortedByDescending { it.atMs }
}

/**
 * One face for the loads a tab shows (the web's `combineLoads`): a failure wins, then loading;
 * with every load settled, the rows.
 */
fun inboxFace(model: InboxModel): Load<List<InboxRowItem>> {
    val loads = when (model.tab) {
        InboxTab.All -> listOf(model.dms, model.mentions)
        InboxTab.Messages -> listOf(model.dms)
        InboxTab.Mentions -> listOf(model.mentions)
    }
    loads.firstOrNull { it is Load.Failed }?.let { return it as Load.Failed }
    if (loads.any { it is Load.Loading }) return Load.Loading
    val dms = (model.dms as? Load.Ready)?.value.orEmpty()
    val mentions = (model.mentions as? Load.Ready)?.value.orEmpty()
    return Load.Ready(inboxRows(model.tab, dms, mentions))
}

/** The failure's title, for the tab that shows it. */
fun inboxFailedTitle(tab: InboxTab): String = if (tab == InboxTab.Mentions) InboxText.MENTIONS_FAILED else InboxText.DMS_FAILED

/**
 * A conversation's name (the web's `getCompactDmName`): its own name if it has one, the other
 * person in a 1:1, and up to three names in a group, then "A, B + 12".
 */
fun dmName(groupName: String?, isGroup: Boolean, people: List<String>): String {
    groupName?.takeIf { it.isNotBlank() }?.let { return it }
    if (people.isEmpty()) return if (isGroup) InboxText.GROUP_CHAT else InboxText.CONVERSATION
    if (!isGroup) return people.first()
    if (people.size <= DM_FULL_NAMES) return people.joinToString(", ")
    return people.take(DM_COLLAPSED_NAMES).joinToString(", ") + " + ${people.size - DM_COLLAPSED_NAMES}"
}

private const val DM_FULL_NAMES = 3
private const val DM_COLLAPSED_NAMES = 2

/**
 * A conversation row's last line (the web's `toDmConversation`): in a group the author first
 * ("You: ", "Ava: "), the words alone in a 1:1; "Message" for a message with no words (a file).
 */
fun dmPreview(text: String, authorId: String, meId: String?, isGroup: Boolean, people: List<DmPerson>): String {
    val words = text.ifBlank { "Message" }
    if (!isGroup) return words
    val prefix = when {
        authorId == meId -> "You: "
        else -> people.firstOrNull { it.id == authorId }?.let { "${it.name}: " }.orEmpty()
    }
    return prefix + words
}

/** "2 new messages, online": what a conversation row's trailing slot and avatar say, for its name. */
fun dmTrailingLabel(dm: DmItem): String? = listOfNotNull(
    if (dm.inCall) InboxText.IN_CALL else null,
    if (dm.unread > 0) InboxText.newMessages(dm.unread) else null,
    when {
        dm.online == null -> null
        dm.online == false -> "offline"
        dm.idle -> "idle"
        else -> "online"
    },
).joinToString(", ").ifEmpty { null }

/** What a notification says happened, when it has no words of its own (the web's `TYPE_LINE`). */
fun mentionTypeLine(kind: MentionKind): String = when (kind) {
    MentionKind.Mention -> "Mentioned you"
    MentionKind.Everyone -> "Mentioned everyone"
    MentionKind.ThreadReply -> "Replied in a thread"
    MentionKind.ChannelMessage -> "New message"
}

/** A mention row's title (the web's `toInboxMention`): "aiko in #general", "aiko replied in #general". */
fun mentionTitle(author: String?, channelName: String?, kind: MentionKind): String {
    val who = author ?: InboxText.SOMEONE
    if (channelName.isNullOrBlank()) return "$who ${mentionTypeLine(kind).lowercase()}"
    return if (kind == MentionKind.ThreadReply) "$who replied in #$channelName" else "$who in #$channelName"
}

/**
 * The line under the title: the message. An `@here` or `@channel` says so first, since the title has
 * no room for it beside the channel's name.
 */
fun mentionPreview(preview: String, channelName: String?, kind: MentionKind): String = when {
    preview.isBlank() -> mentionTypeLine(kind)
    kind == MentionKind.Everyone && !channelName.isNullOrBlank() -> "${mentionTypeLine(kind)}: $preview"
    else -> preview
}

/** A conversation's header in its chat: the people's avatars and its subtitle. */
data class DmHeaderModel(
    val isGroup: Boolean,
    val people: List<DmPerson>,
    /** A 1:1's other person is online; null for a group, or not known yet. */
    val online: Boolean? = null,
    /** A 1:1's other person is online but idle. */
    val idle: Boolean = false,
)

/** The header's second line (the web's `DmHeader`): "Online", "Offline", or "3 members" for a group. */
fun dmSubtitle(header: DmHeaderModel): String? = when {
    header.isGroup -> {
        // The members core lists leave out the reader.
        val count = header.people.size + 1
        if (count == 1) "1 member" else "$count members"
    }
    header.online == true && header.idle -> "Idle"
    header.online == true -> "Online"
    header.online == false -> "Offline"
    else -> null
}

/** The line at the start of a conversation's history, as Discord's. */
fun dmStartLine(name: String, isGroup: Boolean): String = when {
    // The conversation's row not read yet: no name to give.
    name.isBlank() -> "This is the beginning of your direct message history."
    isGroup -> "Welcome to the beginning of the $name group."
    else -> "This is the beginning of your direct message history with $name."
}
