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
import app.semaphorechat.android.screens.MentionOptions
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.DmLines
import uniffi.semaphore.DmList
import uniffi.semaphore.InboxLines
import uniffi.semaphore.MentionItem as CoreMentionItem
import uniffi.semaphore.inboxLines
import uniffi.semaphore.DmRow
import uniffi.semaphore.LoadState
import uniffi.semaphore.NotificationList
import uniffi.semaphore.NotificationRow
import uniffi.semaphore.RailCounts
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.UserView

/** A person's name as the app shows it: the display name, else the username. */
fun personName(user: UserView): String = user.displayName?.takeIf { it.isNotBlank() } ?: user.username

/** A conversation as its inbox row, from the row and core's [lines] for it. */
fun dmItem(row: DmRow, lines: DmLines): DmItem = DmItem(
    id = row.id,
    name = lines.title,
    isGroup = row.isGroup,
    people = row.members.zip(lines.names) { member, name -> DmPerson(member.id, name, member.avatarFileId) },
    preview = lines.preview,
    atMs = row.lastMessage?.sentAtMs,
    unread = row.unread.toInt(),
    online = if (row.isGroup) null else row.online,
    idle = if (row.isGroup) false else row.idle,
)

/** [inbox] with the conversation whose call this phone is in ([dmId]) marked. */
fun markingCall(inbox: InboxModel, dmId: String?): InboxModel {
    val dms = (inbox.dms as? Load.Ready)?.value ?: return inbox
    if (dmId == null) return inbox
    return inbox.copy(dms = Load.Ready(dms.map { if (it.id == dmId) it.copy(inCall = true) else it }))
}

/** A conversation's header in its chat, from its row. */
fun dmHeader(row: DmRow): DmHeaderModel = DmHeaderModel(
    isGroup = row.isGroup,
    people = row.members.map { DmPerson(it.id, personName(it), it.avatarFileId) },
    online = if (row.isGroup) null else row.online,
    idle = if (row.isGroup) false else row.idle,
)

/** Core's Mentions row as the screen's. */
fun mentionItem(line: CoreMentionItem): MentionItem = MentionItem(
    id = line.id,
    title = line.title,
    preview = line.preview,
    author = line.author?.let { DmPerson(it.id, personName(it), it.avatarFileId) },
    atMs = line.atMs,
    read = line.read,
    isMention = line.isMention,
)

/** Core's load state with the rows it has: rows win over a failure or a reload, as the lists elsewhere. */
fun <T> loadOf(state: LoadState, rows: List<T>): Load<List<T>> = when (state) {
    is LoadState.Failed -> if (rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(rows)
    LoadState.Loading -> if (rows.isEmpty()) Load.Loading else Load.Ready(rows)
    LoadState.Ready -> Load.Ready(rows)
}

/** The inbox's lists, from core's reads and its [lines] for their rows. */
fun inboxDms(list: DmList, lines: InboxLines): Load<List<DmItem>> = loadOf(list.state, list.rows.zip(lines.dms, ::dmItem))

fun inboxMentions(list: NotificationList, lines: InboxLines): Load<List<MentionItem>> =
    loadOf(list.state, lines.mentions.map(::mentionItem))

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

    /** The rows last read, which core works the lines and their order out from; the collector's. */
    private var dmRows: List<DmRow> = emptyList()
    private var notificationRows: List<NotificationRow> = emptyList()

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
            dmRows = emptyList()
            notificationRows = emptyList()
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
        val dmList = if (dms) core.dmList() else null
        dmList?.let { list ->
            dmsState.value = list.rows.associateBy { it.id }
            dmRows = list.rows
        }
        val notificationList = if (notifications) core.notifications() else null
        notificationList?.let { notificationRows = it.rows }
        val lines = if (dmList == null && notificationList == null) null else inboxLines(dmRows, notificationRows, meId)
        val freshDms = lines?.let { found -> dmList?.let { inboxDms(it, found) } }
        val freshMentions = lines?.let { found -> notificationList?.let { inboxMentions(it, found) } }
        if (freshCounts == null && freshDms == null && freshMentions == null) return
        modelState.update {
            it.copy(
                counts = freshCounts ?: it.counts,
                dms = freshDms ?: it.dms,
                mentions = freshMentions ?: it.mentions,
                hasMore = notificationList?.hasMore ?: it.hasMore,
                order = lines?.order ?: it.order,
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
                failureText(failure, InboxText.TRY_LATER)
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
                failureText(failure, InboxText.TRY_LATER)
            }
            modelState.update { model ->
                if (session != started) return@update model
                val open = model.options?.takeIf { it.id == id && it.busy == action } ?: return@update model
                model.copy(options = if (error == null) null else open.copy(busy = null, failed = action, error = error))
            }
        }
    }

    /** Fetches what failed again. */
    fun retry() {
        core.retryFailed()
    }
}
