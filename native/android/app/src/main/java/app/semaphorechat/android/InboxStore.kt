// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.DmHeaderModel
import app.semaphorechat.android.screens.DmItem
import app.semaphorechat.android.screens.DmPerson
import app.semaphorechat.android.screens.InboxCounts
import app.semaphorechat.android.screens.InboxModel
import app.semaphorechat.android.screens.InboxTab
import app.semaphorechat.android.screens.InboxText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MentionItem
import app.semaphorechat.android.screens.MentionAction
import app.semaphorechat.android.screens.MentionKind
import app.semaphorechat.android.screens.MentionOptions
import app.semaphorechat.android.screens.dmName
import app.semaphorechat.android.screens.dmPreview
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.mentionTitle
import app.semaphorechat.android.screens.mentionTypeLine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreException
import uniffi.semaphore.DmList
import uniffi.semaphore.DmRow
import uniffi.semaphore.LoadState
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotificationList
import uniffi.semaphore.NotificationRow
import uniffi.semaphore.RailCounts
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.UserView

/** A person's name as the app shows it: the display name, else the username. */
fun personName(user: UserView): String = user.displayName?.takeIf { it.isNotBlank() } ?: user.username

/** A conversation as its inbox row (the web's `toDmConversation`), for the reader [meId]. */
fun dmItem(row: DmRow, meId: String?): DmItem {
    val people = row.members.map { DmPerson(it.id, personName(it), it.avatarFileId) }
    val last = row.lastMessage
    return DmItem(
        id = row.id,
        name = dmName(row.name, row.isGroup, people.map { it.name }),
        isGroup = row.isGroup,
        people = people,
        preview = last?.let { dmPreview(it.text, it.authorId, meId, row.isGroup, people) },
        atMs = last?.sentAtMs,
        unread = row.unread.toInt(),
        online = if (row.isGroup) null else row.online,
    )
}

/** A conversation's header in its chat, from its row. */
fun dmHeader(row: DmRow): DmHeaderModel = DmHeaderModel(
    isGroup = row.isGroup,
    people = row.members.map { DmPerson(it.id, personName(it), it.avatarFileId) },
    online = if (row.isGroup) null else row.online,
)

/**
 * Whether a notification belongs on the Mentions tab (the web's `isMentionNotification`): all but
 * direct messages, which are the Messages tab's, and calls, which the inbox does not list.
 */
fun isMentionNotification(row: NotificationRow): Boolean =
    row.kind != NotificationKind.DIRECT_MESSAGE &&
        row.kind != NotificationKind.INCOMING_CALL &&
        row.link.conversation !is Conversation.DirectMessage

/** A notification as a Mentions row (the web's `toInboxMention`). */
fun mentionItem(row: NotificationRow): MentionItem {
    val kind = when (row.kind) {
        NotificationKind.MENTION -> MentionKind.Mention
        NotificationKind.THREAD_REPLY -> MentionKind.ThreadReply
        else -> MentionKind.ChannelMessage
    }
    // A notification with no author is the server's own: "Someone", with no avatar of a person.
    val author = row.author.takeIf { it.id.isNotEmpty() }
    val name = author?.let(::personName)
    return MentionItem(
        id = row.id,
        title = mentionTitle(name, row.channelName, kind),
        preview = row.preview.ifBlank { mentionTypeLine(kind) },
        author = author?.let { DmPerson(it.id, personName(it), it.avatarFileId) },
        atMs = row.createdAtMs,
        read = row.read,
        isMention = kind == MentionKind.Mention,
    )
}

/** Core's load state with the rows it has: rows win over a failure or a reload, as the lists elsewhere. */
fun <T> loadOf(state: LoadState, rows: List<T>): Load<List<T>> = when (state) {
    is LoadState.Failed -> if (rows.isEmpty()) Load.Failed(errorText(state.error.code, state.error.message)) else Load.Ready(rows)
    LoadState.Loading -> if (rows.isEmpty()) Load.Loading else Load.Ready(rows)
    LoadState.Ready -> Load.Ready(rows)
}

/** The inbox's lists, from core's reads. */
fun inboxDms(list: DmList, meId: String?): Load<List<DmItem>> = loadOf(list.state, list.rows.map { dmItem(it, meId) })

fun inboxMentions(list: NotificationList): Load<List<MentionItem>> =
    loadOf(list.state, list.rows.filter(::isMentionNotification).map(::mentionItem))

/** The calls the inbox makes on core; a fake in the unit tests. */
interface InboxBackend {
    fun railCounts(): RailCounts
    fun inboxMentions(): UInt
    fun dmList(): DmList
    fun notifications(): NotificationList
    suspend fun loadMoreNotifications()
    suspend fun markNotificationRead(id: String)
    suspend fun markAllNotificationsRead()
    suspend fun dismissNotification(id: String)
    fun retryFailed()
}

/** [InboxBackend] over core. */
class CoreInbox(private val core: SemaphoreCoreInterface) : InboxBackend {
    override fun railCounts() = core.railCounts()
    override fun inboxMentions() = core.inboxMentions()
    override fun dmList() = core.dmList()
    override fun notifications() = core.notifications()
    override suspend fun loadMoreNotifications() = core.loadMoreNotifications()
    override suspend fun markNotificationRead(id: String) = core.markNotificationRead(id)
    override suspend fun markAllNotificationsRead() = core.markAllNotificationsRead()
    override suspend fun dismissNotification(id: String) = core.dismissNotification(id)
    override fun retryFailed() = core.retryFailed()
}

/**
 * The inbox as Compose state. [counts] are the dock's Inbox badge, on every screen: core's unread
 * DMs plus the mentions waiting in text channels ([SemaphoreCoreInterface.inboxMentions]), never
 * the notification count, which counts each DM's notification a second time. They are re-read when
 * the session or the rail changed, or on a refresh. The lists ([state]) are read only once the
 * inbox has been shown ([watch]), and only when the DM list or the notifications changed: reading
 * them fetches them.
 *
 * CoreStore calls [refresh] on its collector after each burst with the views the burst changed; a
 * burst that changed none of them reads nothing, and a StateFlow drops an equal value.
 *
 * Mentions page as the list nears its end ([loadMore]); core adds the page to its list, and the
 * next [refresh] shows it. A mention's long press opens its options ([openOptions]): Mark as read
 * and Dismiss, each busy in the sheet until core has it, closing it once done or showing the
 * server's words. A call that answers after a sign-out changes nothing.
 */
class InboxStore(private val core: InboxBackend, private val scope: CoroutineScope) {
    private val countsState = MutableStateFlow(InboxCounts())
    private val modelState = MutableStateFlow(InboxModel())
    private val dmsState = MutableStateFlow<Map<String, DmRow>>(emptyMap())

    @Volatile
    private var watched = false

    /** Bumped on each sign-out: a call started before it changes nothing after it. */
    @Volatile
    private var session = 0L

    /** The dock's Inbox badge and the tabs' counts. */
    val counts: StateFlow<InboxCounts> = countsState

    /** The inbox screen's model (its lists stay Loading until [watch]). */
    val state: StateFlow<InboxModel> = modelState

    /** Every conversation core lists, by id: a conversation's header. */
    val dms: StateFlow<Map<String, DmRow>> = dmsState

    /**
     * The inbox (or a conversation's header) is shown: its lists are read from now on. `true` the
     * first time, when the caller asks the collector for a read.
     */
    fun watch(): Boolean {
        if (watched) return false
        watched = true
        return true
    }

    fun setTab(tab: InboxTab) = modelState.update { it.copy(tab = tab) }

    /**
     * On CoreStore's collector: re-reads the counts when [counts] says they changed, and each list
     * once watched when [dms] or [notifications] says it changed; the others keep their values.
     * A signed-out session clears everything, whatever the flags say.
     */
    fun refresh(signedIn: Boolean, meId: String?, counts: Boolean, dms: Boolean, notifications: Boolean) {
        if (!signedIn) {
            session++
            watched = false
            countsState.value = InboxCounts()
            dmsState.value = emptyMap()
            modelState.value = InboxModel()
            return
        }
        val freshCounts = if (counts) {
            val rail = core.railCounts()
            InboxCounts(directMessages = rail.dmUnread.toInt(), mentions = core.inboxMentions().toInt())
                .also { countsState.value = it }
        } else {
            null
        }
        if (!watched) {
            freshCounts?.let { fresh -> modelState.update { it.copy(counts = fresh) } }
            return
        }
        val freshDms = if (dms) {
            val list = core.dmList()
            dmsState.value = list.rows.associateBy { it.id }
            inboxDms(list, meId)
        } else {
            null
        }
        val notificationList = if (notifications) core.notifications() else null
        val freshMentions = notificationList?.let(::inboxMentions)
        if (freshCounts == null && freshDms == null && freshMentions == null) return
        modelState.update {
            it.copy(
                counts = freshCounts ?: it.counts,
                dms = freshDms ?: it.dms,
                mentions = freshMentions ?: it.mentions,
                hasMore = notificationList?.hasMore ?: it.hasMore,
            )
        }
    }

    /** A mention row was tapped: marked read (Mentions), and where it goes. */
    fun openMention(id: String): NotificationRow? {
        val row = core.notifications().rows.firstOrNull { it.id == id } ?: return null
        if (!row.read) {
            scope.launch {
                try {
                    core.markNotificationRead(id)
                } catch (_: CoreException) {
                    // It stays unread; the next tap tries again.
                }
            }
        }
        return row
    }

    /** "Mark all read" on the Mentions tab: busy until core has it. */
    fun markAllRead() {
        if (modelState.value.markingAll) return
        modelState.update { it.copy(markingAll = true) }
        scope.launch {
            try {
                core.markAllNotificationsRead()
            } catch (_: CoreException) {
                // Nothing changed: the rows stay unread, and the button is there to try again.
            } finally {
                modelState.update { it.copy(markingAll = false) }
            }
        }
    }

    /**
     * The list neared its end: core reads the next page of notifications. Nothing while one is on
     * its way, with none left, or before the inbox is shown; a failure stays until asked again.
     */
    fun loadMore() {
        val model = modelState.value
        if (!watched || !model.hasMore || model.loadingMore) return
        val started = session
        modelState.update { it.copy(loadingMore = true, moreFailed = null) }
        scope.launch {
            val failed = try {
                core.loadMoreNotifications()
                null
            } catch (failure: CoreException) {
                failureLine(failure)
            }
            // Checked inside the update: a sign-out bumps the session before it resets the model,
            // so a page that answers across one never writes into the fresh model.
            modelState.update { if (session != started) it else it.copy(loadingMore = false, moreFailed = failed) }
        }
    }

    /** A mention's long press (or its options button): its options sheet. */
    fun openOptions(id: String) = modelState.update { it.copy(options = MentionOptions(id)) }

    /** The sheet closed: a call still on its way finishes, but no longer shows. */
    fun closeOptions() = modelState.update { it.copy(options = null) }

    /** The sheet's "Mark as read". */
    fun markRead(id: String) = act(id, MentionAction.MarkRead) { core.markNotificationRead(id) }

    /** The sheet's "Dismiss": off the list once the server agrees. */
    fun dismiss(id: String) = act(id, MentionAction.Dismiss) { core.dismissNotification(id) }

    /** Runs [action] for the open sheet's mention [id]: busy, then closed, or the server's words. */
    private fun act(id: String, action: MentionAction, call: suspend () -> Unit) {
        val options = modelState.value.options
        if (options == null || options.id != id || options.busy != null) return
        val started = session
        modelState.update { it.copy(options = options.copy(busy = action, failed = null, error = null)) }
        scope.launch {
            val error = try {
                call()
                null
            } catch (failure: CoreException) {
                failureLine(failure)
            }
            modelState.update { model ->
                if (session != started) return@update model
                val open = model.options?.takeIf { it.id == id && it.busy == action } ?: return@update model
                model.copy(options = if (error == null) null else open.copy(busy = null, failed = action, error = error))
            }
        }
    }

    /**
     * A failed call's line: the server's words (a refusal's or a failure's), else a plain line.
     * The same rule as the shared `failureText` (#1305); a member, so it never clashes with it.
     */
    private fun failureLine(failure: CoreException): String {
        val words = when (failure) {
            is CoreException.Refused -> failure.refusalMessage
            is CoreException.Failed -> failure.failureMessage
            else -> null
        }
        return words?.takeIf { it.isNotBlank() } ?: InboxText.TRY_LATER
    }

    /** Fetches what failed again. */
    fun retry() {
        core.retryFailed()
    }
}
