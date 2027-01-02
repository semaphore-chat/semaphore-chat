// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelIcon
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.Navigator
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.ChannelPage
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MemberItem
import app.semaphorechat.android.screens.MembersModel
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.PersonItem
import app.semaphorechat.android.screens.ProfileCard
import app.semaphorechat.android.screens.ProfileState
import app.semaphorechat.android.screens.TextChannelItem
import app.semaphorechat.android.screens.VoiceRoomItem
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import uniffi.semaphore.entranceMaxMs
import uniffi.semaphore.Appearance
import uniffi.semaphore.AppearanceView
import uniffi.semaphore.BrowserSignInView
import uniffi.semaphore.CodeSignInView
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.NotifyLevel
import uniffi.semaphore.CommunityRow
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.DmPresence
import uniffi.semaphore.CoreException
import uniffi.semaphore.shownError
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LoadState
import uniffi.semaphore.MemberSource
import uniffi.semaphore.MemberList
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.ProfileView
import uniffi.semaphore.RemovalCause
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.ViewKey

/**
 * Core's events, handed on and nothing else: core calls [onEvent] on whatever thread changed its
 * state (a Tokio worker, often while it holds its own locks), so this never calls back into core
 * and never blocks. The channel is unbounded, so [trySend] only fails once it is closed.
 */
class EventPipe : CoreListener {
    private val channel = Channel<CoreEvent>(Channel.UNLIMITED)
    val events: ReceiveChannel<CoreEvent> = channel

    /**
     * The same events for observers beside [CoreStore]'s one channel collector (the voice
     * heartbeat's status). A slow observer may miss an old one; the view it reads is current.
     */
    private val broadcast = MutableSharedFlow<CoreEvent>(
        extraBufferCapacity = 64,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )
    val observed: SharedFlow<CoreEvent> = broadcast.asSharedFlow()

    private val outgoingCount = MutableStateFlow(0L)

    /** Counts `ViewKey.Outgoing`: a state, so the last change is never dropped. */
    val outgoing: StateFlow<Long> = outgoingCount.asStateFlow()

    override fun onEvent(event: CoreEvent) {
        channel.trySend(event)
        broadcast.tryEmit(event)
        if (event is CoreEvent.ViewChanged && event.view == ViewKey.Outgoing) outgoingCount.update { it + 1 }
    }

    fun close() {
        channel.close()
    }
}

/** How many conversations' lists CoreStore keeps: core keeps 8 idle windows. */
const val KEPT_CONVERSATIONS = 8

/** How many conversations' searches CoreStore keeps, with what was typed in them. */
const val KEPT_SEARCHES = 8

/** Something to say once, from a core event: a community or a channel went away. */
sealed interface CoreNotice {
    data class CommunityRemoved(val communityId: String, val message: String) : CoreNotice
    data class ChannelRemoved(val communityId: String, val channelId: String) : CoreNotice

    /** [userId]'s account was signed in to on another device, from [ipAddress] if the server knows it. */
    data class DesktopSignedIn(val userId: String, val ipAddress: String?, val atMs: Long, val providerLinked: Boolean) : CoreNotice
}

/**
 * Core's views as Kotlin state for Compose. One collector, on [scope], drains each burst of
 * events (and of [refresh] and [retry] requests) and then re-reads core's views: the session, the connection, the appearance and the
 * communities every time, and the channels of each community a screen [watch]es (all of them
 * unless the burst only touched some communities' channels). Core's reads are in-memory, and a
 * `MutableStateFlow` drops a value equal to the last, so a re-read that changes nothing redraws
 * nothing.
 */
class CoreStore(
    private val core: SemaphoreCoreInterface,
    private val scope: CoroutineScope,
    private val events: ReceiveChannel<CoreEvent>,
    /** Where core's notifications are shown and withdrawn (AndroidNotifier in the app). */
    private val notifier: Notifier = Notifier.None,
    /** Core's `play_sound`, cached for push, whose payload cannot carry a user's settings. */
    private val onPlaySound: (Boolean) -> Unit = {},
    /** "Notifications on this phone": core raises by it, not by the account's `desktopEnabled`. */
    private val phoneNotifications: () -> Boolean = { true },
    /** After each burst's re-read: the Privacy setting's gate follows core's appearance ([RemoteContent.refresh]). */
    private val onRefreshed: () -> Unit = {},
    /** The reader's recent emoji, given to every conversation's picker. */
    private val recentEmoji: RecentEmoji? = null,
    /** Members' and Webhooks' calls on core; a fake in the tests. */
    private val channelAccess: (SemaphoreCoreInterface) -> ChannelAccessBackend = ::CoreChannelAccess,
    /** Custom emoji's and Soundboard's calls on core and the phone's player and readers; fakes in the tests. */
    internal val assets: AssetPlatform = AssetPlatform(),
    /** A channel's Permissions' calls on core; a fake in the tests. */
    private val channelPermissions: (SemaphoreCoreInterface) -> ChannelPermissionsBackend = ::CoreChannelPermissions,
    /** The app is on screen: a friend request raises no notification there (the badge counts it). */
    private val inForeground: () -> Boolean = { false },
    /** Told of each send a composer prepares ([UploadWatch] in the app). */
    private val sends: SendWatch = SendWatch.None,
    /** Reads what is pasted into a composer (the app's content resolver); null in the tests that don't. */
    private val intake: ContentIntake? = null,
    /** A session ended: what the app keeps for it besides the lists (pictures, opened files) goes too. */
    private val onSessionEnded: () -> Unit = {},
) {
    private val sessionState = MutableStateFlow(core.session())
    private val connectionState = MutableStateFlow(core.connection())
    private val appearanceViewState = MutableStateFlow(core.appearance())
    private val appearanceState = MutableStateFlow(appearanceViewState.value.appearance)
    private val browserSignInState = MutableStateFlow(core.browserSignIn())
    private val communityState = MutableStateFlow(readCommunities())
    private val channelStates = ConcurrentHashMap<String, MutableStateFlow<Load<CommunityChannels>>>()
    private val memberStates = ConcurrentHashMap<String, MutableStateFlow<MembersModel>>()
    /** Each community's stored role colours by user id, for names on messages and results. */
    private val authorColourStates = ConcurrentHashMap<String, MutableStateFlow<Map<String, String>>>()
    private val noAuthorColours = MutableStateFlow(emptyMap<String, String>())

    /** A members sheet open over a channel: the community it is in, and what it shows. */
    private class ChannelMembersWatch(val communityId: String, val state: MutableStateFlow<MembersModel>)

    /** By channel id: at most one members sheet is open at a time. */
    private val channelMemberStates = ConcurrentHashMap<String, ChannelMembersWatch>()
    private val profileStates = ConcurrentHashMap<String, MutableStateFlow<ProfileState>>()
    private val profileWatchers = ConcurrentHashMap<String, Int>()
    /** By conversation id: the details sheet that is open. */
    private val dmPresenceStates = ConcurrentHashMap<String, MutableStateFlow<DmPresence?>>()
    private val noticeFlow = MutableSharedFlow<CoreNotice>(extraBufferCapacity = 16)
    /**
     * The lists, the most recently opened last, at most [KEPT_CONVERSATIONS] beside those in the
     * stack ([trimConversations]). Guarded by itself.
     */
    private val conversations = LinkedHashMap<Conversation, ConversationStore>(16, 0.75f, true)

    /**
     * Each channel's composer, with its unsent draft: kept while the session lasts (not bounded
     * like the lists, so no draft is lost by visiting other channels). Guarded by itself.
     */
    private val composers = HashMap<Conversation, ComposerStore>()

    /** The open channel sheets' stores (one at a time in practice), re-read on core's bursts. Guarded by itself. */
    private val channelMenus = LinkedHashSet<ChannelMenuStore>()

    /**
     * Each conversation's search, kept for the session (what was typed shows again when it is
     * opened again), the most recently opened last, at most [KEPT_SEARCHES]. Guarded by itself.
     */
    private val searches = object : LinkedHashMap<Route.Search, SearchStore>(8, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Route.Search, SearchStore>) = size > KEPT_SEARCHES
    }

    /**
     * The communities' menu-and-settings stores open now (the home's menu, the settings pages),
     * re-read on core's bursts. Guarded by itself.
     */
    private val communityAdmins = LinkedHashSet<CommunityAdminStore>()
    private val channelAdmins = HashMap<String, CommunityChannelsStore>()
    /** Open Members pages (by channel), and open Webhooks pages: the latter hold a new webhook's URL, in memory only. */
    private val channelMembers = HashMap<String, ChannelMembersStore>()
    private val webhookPages = HashMap<String, WebhooksStore>()
    /** Open Permissions pages, by channel: each holds its unsaved preset choice and a save on its way. */
    private val permissionPages = HashMap<String, ChannelPermissionsStore>()
    private val overviews = HashMap<String, CommunityOverviewStore>()
    /** Guarded by [overviews], and dropped with them. */
    private val customLinks = HashMap<String, CustomLinkStore>()
    private val memberAdmins = HashMap<String, MembersAdminStore>()
    private val mentionGroupStores = HashMap<String, MentionGroupsStore>()
    private val roleAdmins = HashMap<String, CommunityRolesStore>()
    private val roleAssigns = HashMap<String, RoleAssignStore>()
    private val moderationPages = HashMap<String, ModerationSettingsStore>()
    private val emojiPages = HashMap<String, CustomEmojiStore>()
    private val soundPages = HashMap<String, SoundboardAdminStore>()

    /** The call's soundboard (#1182): one, for the community the call is in. */
    private var callSoundboardStore: CallSoundboardStore? = null
    private val callSoundboardLock = Any()

    /** The open "Entrance sound" sheet's store, one at a time. Guarded by [entranceLock]. */
    private val entranceState = MutableStateFlow<EntranceSoundStore?>(null)
    /** Where the app was when the sheet opened: going anywhere else closes it. */
    private var entranceAt: List<Route> = emptyList()
    private val entranceLock = Any()
    val entranceSound: StateFlow<EntranceSoundStore?> = entranceState

    /** The open pins lists' stores (the channel sheet's count, the pins sheet), re-read on core's bursts. Guarded by itself. */
    private val pinLists = LinkedHashSet<PinsStore>()

    val session: StateFlow<SessionState> = sessionState
    val connection: StateFlow<ConnectionState> = connectionState
    val appearance: StateFlow<Appearance> = appearanceState
    /** [appearance] with whether the server has answered it and whether a save failed. */
    val appearanceView: StateFlow<AppearanceView> = appearanceViewState
    /** Sign in with browser's attempt (#1170), read again when core says it changed. */
    val browserSignIn: StateFlow<BrowserSignInView> = browserSignInState

    private val codeSignInState = MutableStateFlow(core.codeSignIn())

    /** Signing in with a code, the new device's half; read again when core says it changed. */
    val codeSignIn: StateFlow<CodeSignInView> = codeSignInState
    val communities: StateFlow<Load<List<CommunitySummary>>> = communityState
    val notices: SharedFlow<CoreNotice> = noticeFlow

    /** The composer's GIF tab: offered when the server has GIF search, read only while it is shown. */
    val gifs = GifStore(core, scope)

    /** The inbox: its counts (the dock's badge) always, its lists once [watchInbox] was called. */
    val inbox = InboxStore(CoreInbox(core), scope)

    /** Friends, requests and blocked people: read once [watchFriends] was called (#1174). */
    val friends = FriendsStore(CoreFriends(core), scope)

    /** Moderating members (#1190): what may be done to each shown, the long-press sheet and the dialog. */
    val moderation = ModerationStore(CoreModeration(core), scope)

    /** This session's encrypted chats: its devices, their question and notices. */
    val e2ee = E2eeStore(CoreE2ee(core), scope)

    /**
     * The settings sections (notifications, sessions, profile), each read only while it is shown:
     * [openSettings] and [closeSettings] say which.
     */
    val settings = SettingsStore(
        backend = CoreSettings(core),
        scope = scope,
        meId = { (sessionState.value as? SessionState.SignedIn)?.me?.id },
        timezone = { java.time.ZoneId.systemDefault().id },
        onOpened = { refresh() },
        onCollector = ::onCollector,
        e2ee = e2ee,
    )

    /** "Add a community": create one, or join with an invite. */
    val communityAdd = CommunityAddStore(CoreCommunityAdd(core), scope, onCollector = ::onCollector)

    /** The instance admin (#1191): rights always, and the page it has open. */
    val instanceAdmin = InstanceAdminStore(CoreInstanceAdmin(core), scope)

    /** Core's events and the callers' requests: one coroutine reads and writes. */
    private sealed interface Input {
        data class Event(val event: CoreEvent) : Input
        data object Refresh : Input
        data object Retry : Input
        /** Work that must see every event core sent before it was asked for (see [onCollector]). */
        data class Run(val block: () -> Unit) : Input
    }

    private val requests = Channel<Input>(Channel.UNLIMITED)

    init {
        scope.launch {
            while (true) {
                // Events first whenever both are waiting.
                val first = select<Input?> {
                    events.onReceiveCatching { it.getOrNull()?.let(Input::Event) }
                    requests.onReceive { it }
                } ?: break
                val burst = mutableListOf<Input>()
                var next: Input? = first
                while (next != null) {
                    // A request goes behind every event core sent before it was made (a command
                    // that returned, and the rows it loaded). Looking at the events before taking
                    // the request isn't enough: both can arrive between the two looks. Once the
                    // request is in hand, its events are in the channel.
                    if (next !is Input.Event) {
                        while (true) burst += waitingEvent() ?: break
                    }
                    burst += next
                    next = waitingEvent() ?: requests.tryReceive().getOrNull()
                }
                apply(burst)
            }
        }
    }

    /** The next event already sent, if there is one. */
    private fun waitingEvent(): Input? = events.tryReceive().getOrNull()?.let(Input::Event)

    /**
     * Runs [block] on the collector, after every event core has sent so far. A command's result
     * is applied this way: a command returns only once core has sent its list changes (the FFI's
     * `run` waits for their delivery), so the state built after it holds them (and core's flags,
     * read then, agree with the rows).
     */
    private fun onCollector(block: () -> Unit) {
        requests.trySend(Input.Run(block))
    }

    /** A community's channels, read now and kept current from here on. */
    fun watch(communityId: String): StateFlow<Load<CommunityChannels>> {
        var created = false
        val state = channelStates.getOrPut(communityId) {
            created = true
            MutableStateFlow(readChannels(communityId))
        }
        // The read above ran on the caller's thread and core's view can change (and say so) before
        // the entry is stored: that burst found no entry and skipped it, so the first value would
        // stay stale until a later event. Re-read on the collector, after that burst.
        if (created) onCollector { channelStates[communityId]?.let { it.value = readChannels(communityId) } }
        loadChannelLevels(communityId)
        return state
    }

    /**
     * Core reads the levels that dim muted channels, those it doesn't know yet or a reconnect left
     * stale; nothing until the channel list is in, so its arrival asks again.
     */
    private fun loadChannelLevels(communityId: String) {
        scope.launch { core.loadChannelLevels(communityId) }
    }

    /**
     * The stored colour of each coloured person in [communityId] by user id (core's
     * `author_colours`), read again only when core says the role styles changed: names look it up
     * as they are drawn. Empty for a DM (null).
     */
    fun authorColours(communityId: String?): StateFlow<Map<String, String>> {
        if (communityId == null) return noAuthorColours
        var created = false
        val state = authorColourStates.getOrPut(communityId) {
            created = true
            MutableStateFlow(readAuthorColours(communityId))
        }
        // As [watch]: the styles can land between the read and the entry being stored.
        if (created) onCollector { authorColourStates[communityId]?.let { it.value = readAuthorColours(communityId) } }
        return state
    }

    private fun readAuthorColours(communityId: String): Map<String, String> =
        if (core.session() is SessionState.SignedIn) core.authorColours(communityId) else emptyMap()

    /**
     * A community's members with who is online, read now and kept current from here on: presence
     * changes, joins and leaves, and the voice rooms their "In <room>" line names.
     */
    fun watchMembers(communityId: String): StateFlow<MembersModel> {
        var created = false
        val state = memberStates.getOrPut(communityId) {
            created = true
            MutableStateFlow(readMembers(communityId))
        }
        // As [watch]: a change applied before the entry was stored is read again here.
        if (created) onCollector { memberStates[communityId]?.let { it.value = readMembers(communityId) } }
        return state
    }

    /**
     * The members sheet over a channel, read now (again on every call: opening the sheet reads again,
     * where [watchMembers] keeps its first read) and kept current until [forgetChannelMembers]. A
     * restricted channel shows who sees it; any other, the community's; never the community's
     * for a restricted channel, nor while the channel list loads or failed ([readChannelMembers]).
     */
    fun watchChannelMembers(communityId: String, channelId: String): StateFlow<MembersModel> {
        val watch = ChannelMembersWatch(communityId, MutableStateFlow(readChannelMembers(communityId, channelId)))
        channelMemberStates[channelId] = watch
        // As [watch]: a change applied before the entry was stored is read again here.
        onCollector { if (channelMemberStates[channelId] === watch) watch.state.value = readChannelMembers(communityId, channelId) }
        return watch.state
    }

    /**
     * The members sheet that [watched] ([watchChannelMembers]) is for closed: it is no longer read
     * again. Another sheet opened since over the same channel keeps its own.
     */
    fun forgetChannelMembers(channelId: String, watched: StateFlow<MembersModel>) {
        channelMemberStates.computeIfPresent(channelId) { _, watch -> watch.takeIf { it.state !== watched } }
    }

    /** Who in a conversation is around, read now and kept current from here on (`ViewKey.DirectMessages`). */
    fun watchDmPresence(dmId: String): StateFlow<DmPresence?> {
        val state = dmPresenceStates.getOrPut(dmId) { MutableStateFlow(null) }
        onCollector { dmPresenceStates[dmId]?.let { it.value = core.dmPresence(dmId) } }
        return state
    }

    fun forgetDmPresence(dmId: String) {
        dmPresenceStates.remove(dmId)
    }

    /** A person's profile, read now and kept current from here on (`ViewKey.Profile`). */
    fun watchProfile(userId: String): StateFlow<ProfileState> {
        profileWatchers.merge(userId, 1, Int::plus)
        var created = false
        val state = profileStates.getOrPut(userId) {
            created = true
            MutableStateFlow(readProfile(userId))
        }
        // As [watch]: a change applied before the entry was stored is read again here.
        if (created) onCollector { profileStates[userId]?.let { it.value = readProfile(userId) } }
        return state
    }

    /**
     * A watcher of [userId]'s profile closed (the sheet, Settings' account card): once the last
     * has, it is no longer read again (watch it to read it anew).
     */
    fun forgetProfile(userId: String) {
        if (profileWatchers.computeIfPresent(userId) { _, count -> (count - 1).takeIf { it > 0 } } == null) profileStates.remove(userId)
    }

    /**
     * A conversation's list, kept current by core's list changes from here on. Created before the
     * conversation is opened, so the reset core sends on opening lands in it.
     */
    fun conversation(
        conversation: Conversation,
        communityId: String? = null,
        /** A thread's channel, for its moderation rights; null in a DM (or a DM thread). */
        channelId: String? = null,
    ): ConversationStore = synchronized(conversations) {
        conversations.getOrPut(conversation) {
            ConversationStore(conversation, core, scope, communityId = communityId, channelId = channelId, onCollector = ::onCollector, recentEmoji = recentEmoji)
        }.also { trimConversations(it) }
    }

    /**
     * Drops the lists least recently used, never one a screen shows or Back returns to. Core is
     * told a dropped one is closed: it may still hold its window, and would send a new list no
     * rows. Under `synchronized(conversations)`.
     */
    private fun trimConversations(asked: ConversationStore) {
        val entries = conversations.entries.iterator()
        while (conversations.size > KEPT_CONVERSATIONS && entries.hasNext()) {
            val (conversation, list) = entries.next()
            if (list === asked || list.kept) continue
            entries.remove()
            core.closeConversation(conversation)
        }
    }

    /** A refused edit, said on the conversation's problem line (on the collector, after core put the row back). */
    /** A refused edit: the server's words when it gave some ("Messages can be at most..."). */
    private fun editFailed(conversation: Conversation): (String?) -> Unit = { reason ->
        onCollector {
            synchronized(conversations) { conversations[conversation] }?.showProblem(reason ?: MessageActionText.COULDNT_EDIT)
        }
    }

    /** A channel sheet's store, read now and on every burst until [closeChannelMenu]. */
    fun channelMenu(channelId: String): ChannelMenuStore {
        val store = ChannelMenuStore(channelId, CoreChannelMenu(core), scope)
        synchronized(channelMenus) { channelMenus += store }
        store.read()
        return store
    }

    fun closeChannelMenu(store: ChannelMenuStore) {
        synchronized(channelMenus) { channelMenus -= store }
    }

    /** A community's rights, invites and Invite people sheet, read now and on every burst until [closeCommunityAdmin]. */
    fun communityAdmin(communityId: String): CommunityAdminStore {
        val store = CommunityAdminStore(communityId, CoreCommunityAdmin(core), scope)
        synchronized(communityAdmins) { communityAdmins += store }
        store.read()
        return store
    }

    fun closeCommunityAdmin(store: CommunityAdminStore) {
        synchronized(communityAdmins) { communityAdmins -= store }
    }

    /**
     * A community's Settings > Overview form, one per community while its settings are open: it
     * outlives the activity (a rotation keeps the draft, a save on its way and the delete
     * question), as Settings > Profile's does. [keepOverviews] drops the rest.
     */
    fun communityOverview(communityId: String): CommunityOverviewStore = synchronized(overviews) {
        overviews.getOrPut(communityId) {
            // Deleted from Overview: said as any removal is, and the settings close with it.
            CommunityOverviewStore(communityId, CoreCommunityAdmin(core), scope, onDeleted = { message ->
                noticeFlow.tryEmit(CoreNotice.CommunityRemoved(communityId, message))
            })
        }
    }

    /** A community's custom link card, kept like its Overview form: see [keepOverviews]. */
    fun customLink(communityId: String): CustomLinkStore = synchronized(overviews) {
        customLinks.getOrPut(communityId) { CustomLinkStore(communityId, CoreCustomLink(core), scope) }
    }

    /**
     * Only the communities whose settings are still open ([open], read under the same lock as
     * [communityOverview], so a form made after its route was pushed is never dropped) keep theirs.
     */
    fun keepOverviews(open: () -> Set<String>) {
        synchronized(overviews) {
            val communities = open()
            overviews.keys.retainAll(communities)
            customLinks.keys.retainAll(communities)
        }
    }

    /**
     * The soundboard of the call in [communityId] (#1182): made when the call screen asks, kept
     * while the call is in that community ([keepCallSoundboard] drops it when the call goes).
     */
    fun callSoundboard(communityId: String): CallSoundboardStore = synchronized(callSoundboardLock) {
        callSoundboardStore?.takeIf { it.communityId == communityId }
            ?: CallSoundboardStore(communityId, CoreCallSoundboard(core), scope).also { callSoundboardStore = it }
    }

    /** The call is now in [communityId] (null: no call, or a DM call): any other soundboard goes. */
    fun keepCallSoundboard(communityId: String?) = synchronized(callSoundboardLock) {
        if (callSoundboardStore?.communityId != communityId) callSoundboardStore = null
    }

    /** Whether "Entrance sound" is offered in [communityId] (core's `has_own_entrance`). */
    fun hasOwnEntrance(communityId: String): Boolean = core.hasOwnEntrance(communityId)

    /** Opens the "Entrance sound" sheet for [communityId], over the screens of [stack]. */
    fun openEntranceSound(communityId: String, stack: List<Route>) = synchronized(entranceLock) {
        closeEntranceSound()
        entranceAt = stack
        entranceState.value = EntranceSoundStore(
            communityId, assets.entrance(core), ENTRANCE_WORDS, scope, assets.entrancePreviewer(), entranceMaxMs().toLong(),
        )
    }

    /** Closes the sheet and stops its preview. */
    fun closeEntranceSound() = synchronized(entranceLock) {
        entranceState.value?.dispose()
        entranceState.value = null
    }

    /** Another screen came up (another community, a tapped notification, the call's end): the sheet goes. */
    fun keepEntranceSound(stack: List<Route>) = synchronized(entranceLock) {
        if (entranceState.value != null && stack != entranceAt) closeEntranceSound()
    }

    /** [communityId] is lost: its sheet goes. */
    fun forgetEntranceSound(communityId: String) = synchronized(entranceLock) {
        if (entranceState.value?.communityId == communityId) closeEntranceSound()
    }

    /**
     * A community's Settings > Moderation (#1190), one per community while that page is on the
     * stack: it outlives the activity (the tab, the filter, a page on its way).
     * [keepModerationSettings] drops the rest.
     */
    fun moderationSettings(communityId: String): ModerationSettingsStore = synchronized(moderationPages) {
        moderationPages.getOrPut(communityId) { ModerationSettingsStore(communityId, CoreModerationLists(core), scope) }
    }

    /**
     * Only the communities whose Settings > Moderation is on [stack] (read under the same lock as
     * [moderationSettings], so a page made after its route was pushed is never dropped) keep theirs.
     */
    fun keepModerationSettings(stack: () -> List<Route>) = synchronized(moderationPages) {
        val open = stack().mapNotNullTo(HashSet()) { route ->
            (route as? Route.CommunitySettings)?.takeIf { it.section == CommunitySection.Moderation }?.communityId
        }
        val gone = moderationPages.filterKeys { it !in open }
        gone.values.forEach { it.dispose() }
        moderationPages.keys.removeAll(gone.keys)
    }

    /**
     * A community's Settings > Custom emoji (#1189), one per community while that page is on the
     * stack: a picked image and its sheet outlive the activity. [keepAssetPages] drops the rest.
     */
    fun customEmoji(communityId: String): CustomEmojiStore {
        var made: CustomEmojiStore? = null
        val store = synchronized(emojiPages) {
            emojiPages.getOrPut(communityId) {
                CustomEmojiStore(communityId, assets.backend(core), scope, assets.decode).also { made = it }
            }
        }
        made?.read()
        return store
    }

    /** A community's Settings > Soundboard (#1189), likewise; leaving it stops its preview. */
    fun soundboardAdmin(communityId: String): SoundboardAdminStore {
        var made: SoundboardAdminStore? = null
        val store = synchronized(soundPages) {
            soundPages.getOrPut(communityId) {
                SoundboardAdminStore(communityId, assets.backend(core), scope, assets.previewer(), assets.durationMs).also { made = it }
            }
        }
        made?.read()
        return store
    }

    /**
     * Only the communities whose Custom emoji or Soundboard page is on [stack] (read under each
     * map's lock, so a page made after its route was pushed is never dropped) keep their stores.
     */
    fun keepAssetPages(stack: () -> List<Route>) {
        fun open(section: CommunitySection) = stack().mapNotNullTo(HashSet()) { route ->
            (route as? Route.CommunitySettings)?.takeIf { it.section == section }?.communityId
        }
        synchronized(emojiPages) {
            val gone = emojiPages.filterKeys { it !in open(CommunitySection.CustomEmoji) }
            gone.values.forEach { it.dispose() }
            emojiPages.keys.removeAll(gone.keys)
        }
        synchronized(soundPages) {
            val gone = soundPages.filterKeys { it !in open(CommunitySection.Soundboard) }
            gone.values.forEach { it.dispose() }
            soundPages.keys.removeAll(gone.keys)
        }
    }

    /**
     * A community's channel settings (Settings > Channels, Edit channel, Create channel), one per
     * community while it is on the stack: it outlives the activity, so a rotation keeps a draft,
     * an open sheet and a call on its way. [keepCommunityChannels] drops the rest.
     */
    fun communityChannels(communityId: String): CommunityChannelsStore {
        var made: CommunityChannelsStore? = null
        val store = synchronized(channelAdmins) {
            channelAdmins.getOrPut(communityId) { CommunityChannelsStore(communityId, CoreChannelAdmin(core), scope).also { made = it } }
        }
        made?.read()
        return store
    }

    /**
     * Only the communities on [stack] (read under the same lock as [communityChannels], so a store
     * made after its route was pushed is never dropped) keep theirs, only the channels whose Edit
     * channel is on it keep a draft, and only a community whose Settings > Channels is on it keeps
     * that page's sheet and question.
     */
    fun keepCommunityChannels(stack: () -> List<Route>) = synchronized(channelAdmins) {
        val routes = stack()
        channelAdmins.keys.retainAll(routes.mapNotNullTo(HashSet()) { Navigator.communityOf(it) })
        val editing = routes.filterIsInstance<Route.ChannelSettings>().mapTo(HashSet()) { it.channelId }
        val pages = routes.mapNotNullTo(HashSet()) { route ->
            (route as? Route.CommunitySettings)?.takeIf { it.section == CommunitySection.Channels }?.communityId
        }
        channelAdmins.values.forEach { store ->
            store.forgetEditor(editing)
            if (store.communityId !in pages) store.leavePage()
        }
    }

    /**
     * A community's roles settings (Settings > Roles, the role editor, Create role), one per
     * community while one of those pages is on the stack: it outlives the activity, so a rotation
     * keeps a draft, an open sheet and a call on its way. [keepCommunityRoles] drops the rest.
     */
    fun communityRoles(communityId: String): CommunityRolesStore {
        var made: CommunityRolesStore? = null
        val store = synchronized(roleAdmins) {
            roleAdmins.getOrPut(communityId) { CommunityRolesStore(communityId, CoreRoles(core), scope).also { made = it } }
        }
        made?.read()
        return store
    }

    /**
     * A community's role assignment (a member's Manage roles, a role's Members), one per community
     * while one of those pages is on the stack: a rotation keeps a give or take on its way.
     * [keepRoleAssign] drops the rest.
     */
    fun roleAssign(communityId: String): RoleAssignStore = synchronized(roleAssigns) {
        roleAssigns.getOrPut(communityId) { RoleAssignStore(communityId, CoreRoleAssign(core), scope) }
    }

    /**
     * Only the communities with a Manage roles or a role's Members page on [stack] (read under the
     * same lock as [roleAssign]) keep theirs, and only those pages their reads.
     */
    fun keepRoleAssign(stack: () -> List<Route>) = synchronized(roleAssigns) {
        val routes = stack()
        val members = routes.filterIsInstance<Route.MemberRoles>()
        val roles = routes.filterIsInstance<Route.RoleMembers>()
        roleAssigns.keys.retainAll(members.map { it.communityId } + roles.map { it.communityId })
        roleAssigns.values.forEach { store ->
            store.keep(
                members.filter { it.communityId == store.communityId }.mapTo(HashSet()) { it.userId },
                roles.filter { it.communityId == store.communityId }.mapTo(HashSet()) { it.roleId },
            )
        }
    }

    /** A private channel's Members page, while it is on the stack ([keepChannelPages]). */
    fun channelMembers(communityId: String, channelId: String): ChannelMembersStore {
        var made: ChannelMembersStore? = null
        val store = synchronized(channelMembers) {
            channelMembers.getOrPut(channelId) { ChannelMembersStore(channelId, communityId, channelAccess(core), scope).also { made = it } }
        }
        made?.read()
        return store
    }

    /**
     * Only the communities with Settings > Roles or a role's editor on [stack] (read under the same
     * lock as [communityRoles], so a store made after its route was pushed is never dropped) keep
     * theirs; only an editor on it keeps its draft, and only a Roles page on it its sheet and questions.
     */
    fun keepCommunityRoles(stack: () -> List<Route>) = synchronized(roleAdmins) {
        val routes = stack()
        val pages = routes.mapNotNullTo(HashSet()) { route ->
            (route as? Route.CommunitySettings)?.takeIf { it.section == CommunitySection.Roles }?.communityId
        }
        val editors = routes.filterIsInstance<Route.RoleSettings>()
        roleAdmins.keys.retainAll(pages + editors.map { it.communityId })
        roleAdmins.values.forEach { store ->
            store.forgetEditor(editors.filter { it.communityId == store.communityId }.mapTo(HashSet()) { it.roleId })
            if (store.communityId !in pages) store.leavePage()
        }
    }

    /**
     * A text channel's Webhooks page, while it is on the stack ([keepChannelPages]). A new
     * webhook's URL lives here and nowhere else: never saved, gone when the page leaves.
     */
    fun webhooks(channelId: String): WebhooksStore {
        var made: WebhooksStore? = null
        val store = synchronized(webhookPages) {
            webhookPages.getOrPut(channelId) { WebhooksStore(channelId, channelAccess(core), scope).also { made = it } }
        }
        made?.read()
        return store
    }

    /** A channel's Permissions page, while it is on the stack ([keepChannelPages]). */
    fun permissionsPage(communityId: String, channelId: String): ChannelPermissionsStore {
        var made: ChannelPermissionsStore? = null
        val store = synchronized(permissionPages) {
            permissionPages.getOrPut(channelId) { ChannelPermissionsStore(channelId, communityId, channelPermissions(core), scope).also { made = it } }
        }
        made?.read()
        return store
    }

    /** Only the Members, Webhooks and Permissions pages on [stack] (read under each map's lock) keep their stores. */
    fun keepChannelPages(stack: () -> List<Route>) {
        fun open(page: ChannelPage) = stack().mapNotNullTo(HashSet()) { route ->
            (route as? Route.ChannelSettings)?.takeIf { it.page == page }?.channelId
        }
        synchronized(channelMembers) { channelMembers.keys.retainAll(open(ChannelPage.Members)) }
        synchronized(webhookPages) { webhookPages.keys.retainAll(open(ChannelPage.Webhooks)) }
        synchronized(permissionPages) {
            permissionPages.keys.retainAll(open(ChannelPage.Permissions) + open(ChannelPage.AdvancedPermissions))
        }
    }

    private fun membersAdminBackend() = CoreMembersAdmin(core) { (sessionState.value as? SessionState.SignedIn)?.me?.id }

    /**
     * A community's Settings > Members, one per community while that page is on the stack: it
     * outlives the activity, so a rotation keeps the search and an add on its way.
     * [keepMembersPages] drops the rest.
     */
    fun membersAdmin(communityId: String): MembersAdminStore {
        var made: MembersAdminStore? = null
        val store = synchronized(memberAdmins) {
            memberAdmins.getOrPut(communityId) { MembersAdminStore(communityId, membersAdminBackend(), scope).also { made = it } }
        }
        made?.read()
        return store
    }

    /**
     * A community's mention groups (Settings > Mention groups and a group's editor), one per
     * community while one of those pages is on the stack. [keepMembersPages] drops the rest.
     */
    fun mentionGroups(communityId: String): MentionGroupsStore {
        var made: MentionGroupsStore? = null
        val store = synchronized(mentionGroupStores) {
            mentionGroupStores.getOrPut(communityId) { MentionGroupsStore(communityId, membersAdminBackend(), scope).also { made = it } }
        }
        made?.read()
        return store
    }

    /**
     * Only the communities with Settings > Members on [stack] keep that store, and only those with
     * Settings > Mention groups or a group's editor on it keep theirs (read under the stores'
     * locks, so one made after its route was pushed is never dropped); only an editor on the stack
     * keeps its draft.
     */
    fun keepMembersPages(stack: () -> List<Route>) {
        synchronized(memberAdmins) {
            val pages = stack().mapNotNullTo(HashSet()) { route ->
                (route as? Route.CommunitySettings)?.takeIf { it.section == CommunitySection.Members }?.communityId
            }
            memberAdmins.values.filter { it.communityId !in pages }.forEach { it.leavePage() }
            memberAdmins.keys.retainAll(pages)
        }
        synchronized(mentionGroupStores) {
            val routes = stack()
            val pages = routes.mapNotNullTo(HashSet()) { route ->
                (route as? Route.CommunitySettings)?.takeIf { it.section == CommunitySection.MentionGroups }?.communityId
            }
            val editors = routes.filterIsInstance<Route.MentionGroupSettings>()
            mentionGroupStores.keys.retainAll(pages + editors.map { it.communityId })
            mentionGroupStores.values.forEach { store ->
                store.forgetEditor(editors.filter { it.communityId == store.communityId }.mapTo(HashSet()) { it.groupId })
            }
        }
    }

    /** A channel's pins list, read now and on every burst until [closePins]. */
    fun pins(channelId: String): PinsStore {
        val store = PinsStore(channelId, CorePins(core), scope)
        synchronized(pinLists) { pinLists += store }
        store.read()
        // As [watch]: the read above runs on the caller's thread, and the fetch it started can land
        // (and the collector read it into the store) before it writes, so it writes the Loading it
        // saw over that Ready, and no later burst corrects it. Read again on the collector, after it.
        onCollector { if (synchronized(pinLists) { store in pinLists }) store.read() }
        return store
    }

    fun closePins(store: PinsStore) {
        synchronized(pinLists) { pinLists -= store }
    }

    /** A conversation's search ([route]), as it was left, its results read again now. */
    fun search(route: Route.Search): SearchStore {
        val store = synchronized(searches) { searches.getOrPut(route) { SearchStore(route, CoreMessageSearch(core), scope) } }
        store.read()
        return store
    }

    /** A channel's composer, with the draft left in it. */
    fun composer(communityId: String, channelId: String): ComposerStore {
        val conversation = Conversation.Channel(channelId)
        return synchronized(composers) {
            composers.getOrPut(conversation) { ComposerStore(conversation, communityId, channelId, core, scope, onEditFailed = editFailed(conversation), sends = sends, intake = intake) }
        }
    }

    /** A conversation's composer, with the draft left in it: no mentions, nothing to gate posting. */
    fun dmComposer(dmId: String): ComposerStore {
        val conversation = Conversation.DirectMessage(dmId)
        return synchronized(composers) {
            composers.getOrPut(conversation) { ComposerStore(conversation, null, null, core, scope, onEditFailed = editFailed(conversation), sends = sends, intake = intake) }
        }
    }

    /**
     * A thread's composer, with the draft left in it. Its community gives mention suggestions;
     * [channelId] is its channel, whose posting rights and timeout gate it as that channel's own
     * composer is gated (null in a DM thread, where anyone in it may post). [dmId] is that DM: a
     * failed send's notice leads back through it.
     */
    fun threadComposer(parentMessageId: String, communityId: String?, channelId: String?, dmId: String? = null): ComposerStore {
        val conversation = Conversation.Thread(parentMessageId)
        return synchronized(composers) {
            composers.getOrPut(conversation) {
                ComposerStore(conversation, communityId, channelId, core, scope, onEditFailed = editFailed(conversation), sends = sends, intake = intake, dmId = dmId)
            }
        }
    }

    /**
     * A conversation left the app's stack (#1415): core treats it as closed, so choosing it again is
     * a new visit, and its list, if kept, is forgotten. Says nothing about what is on screen now.
     */
    fun leave(conversation: Conversation) {
        val list = synchronized(conversations) { conversations.entries.firstOrNull { it.key == conversation }?.value }
        if (list != null) list.forget() else core.closeConversation(conversation)
    }

    /** The inbox (or a conversation) is shown: read its lists from now on, starting now. */
    fun watchInbox() {
        if (inbox.watch()) refresh()
    }

    /** Friends are shown (the inbox's entry, the Friends screen, a profile): read them from now on. */
    fun watchFriends() {
        if (friends.watch()) refresh()
    }

    /** The conversation was left: its OS notification goes with it. */
    fun withdrawDmNotifications(dmId: String) = notifier.withdraw(dmNotificationTag(dmId))

    /** How many lists are kept now (for the tests). */
    val keptConversations: Int get() = synchronized(conversations) { conversations.size }

    /**
     * Re-reads everything: at start, on resume, and after a retry. Asks the collector to, so every
     * core read and every state write is on its one coroutine; returns at once.
     */
    fun refresh() {
        requests.trySend(Input.Refresh)
    }

    /** Fetches again whatever failed to load, then re-reads (on the collector, like [refresh]). */
    fun retry() {
        requests.trySend(Input.Retry)
    }

    private fun apply(burst: List<Input>) {
        if (burst.any { it is Input.Retry }) core.retryFailed()
        val events = burst.filterIsInstance<Input.Event>().map { it.event }
        // In order: events and the work queued behind them.
        burst.forEach { input ->
            if (input is Input.Run) {
                input.block()
                return@forEach
            }
            val event = (input as? Input.Event)?.event ?: return@forEach
            when (event) {
                // Leaving is the user's own doing: no notice (the list change takes them home).
                is CoreEvent.CommunityRemoved -> removalMessage(event.name, event.cause)?.let { message ->
                    noticeFlow.tryEmit(CoreNotice.CommunityRemoved(event.communityId, message))
                }
                is CoreEvent.ChannelRemoved -> noticeFlow.tryEmit(
                    CoreNotice.ChannelRemoved(event.communityId, event.channelId),
                )
                is CoreEvent.DesktopSignedIn -> noticeFlow.tryEmit(
                    CoreNotice.DesktopSignedIn(event.userId, event.ipAddress, event.atMs, event.providerLinked),
                )
                // In order, on this one coroutine: a reset and the inserts after it stay in order.
                is CoreEvent.MessagesChanged ->
                    synchronized(conversations) { conversations.entries.firstOrNull { it.key == event.conversation }?.value }
                        ?.apply(event.ops)
                // After its rows, in order: where the list goes.
                is CoreEvent.Landed ->
                    synchronized(conversations) { conversations.entries.firstOrNull { it.key == event.conversation }?.value }
                        ?.landed(event.id.toLong(), event.at)
                // Core decided it is due (notify.rs::decide) and says what it is. An incoming call
                // is not posted here: the session's IncomingCalls reads core's ring and shows it as
                // the in-app prompt or the call notification, by whether the app is on screen.
                is CoreEvent.Notify -> if (event.notification.kind != NotificationKind.INCOMING_CALL) {
                    notifier.show(event.notification)
                }
                is CoreEvent.FriendRequestNotify -> if (!inForeground()) notifier.friendRequest(event.request)
                is CoreEvent.WithdrawNotifications -> when (val read = event.read) {
                    null -> notifier.withdraw(event.tag)
                    else -> notifier.withdrawReceipt(event.tag, read.messageId, read.atMs)
                }
                else -> Unit
            }
        }
        val session = core.session()
        // A new session starts with no lists: the old one's rows are another account's.
        if (session !is SessionState.SignedIn) {
            // Also for a cold start that restores no session: whatever the previous session posted
            // (and whatever it cached) goes now, once per signed-out stretch.
            if (!ended) {
                ended = true
                notifier.clearAll()
                onSessionEnded()
            }
            synchronized(conversations) { conversations.values.toList().also { conversations.clear() } }.forEach { it.retire() }
            synchronized(searches) { searches.clear() }
            // The members are the old account's (and so is who looked online): back to loading,
            // which the next account's bursts read afresh. Reset, not removed, so a screen still
            // collecting an entry sees the new account's list in it.
            memberStates.values.forEach { it.value = MembersModel() }
            channelMemberStates.values.forEach { it.state.value = MembersModel() }
            profileStates.values.forEach { it.value = ProfileState.Loading }
            dmPresenceStates.values.forEach { it.value = null }
            authorColourStates.values.forEach { it.value = emptyMap() }
            settings.reset()
            e2ee.reset()
            closeEntranceSound()
            synchronized(composers) { composers.values.toList().also { composers.clear() } }.forEach { it.close() }
        } else {
            ended = false
        }
        sessionState.value = session
        // A push can arrive with no core running: keep the one setting its payload cannot carry.
        // Reading the settings also asks core to load them once per session.
        if (session is SessionState.SignedIn) {
            onPlaySound(core.notificationSettings().settings.playSound)
            // Again after each change: a sign-out has put the switch back on.
            core.setDeviceNotifications(phoneNotifications())
        }
        val connection = core.connection()
        connectionState.value = connection
        // A refresh asks for everything; a burst re-reads a community's channels or one channel's
        // moderation only when it says those views changed.
        val requested = burst.any { it is Input.Refresh || it is Input.Retry }
        val views = events.mapNotNull { (it as? CoreEvent.ViewChanged)?.view }.toSet()
        val changed = ChangedViews(views)
        // Core holds one attempt: the read is always its newest state.
        if (requested || changed.browserSignIn) browserSignInState.value = core.browserSignIn()
        if (requested || changed.codeSignIn) codeSignInState.value = core.codeSignIn()
        // The edges, the typing line and the connection line, which change without a list change.
        synchronized(conversations) { conversations.values.toList() }.forEach { it.refresh(connection, views, requested) }
        // Who may post (channel permissions, a timeout), and the mention candidates that changed.
        val composers = synchronized(composers) { composers.values.toList() }
        // A DM's blocked partner (#1259) is read again when the block list or the DM list changed.
        val blocks = requested || changed.friends || changed.directMessages
        composers.forEach { it.refresh(blocks) }
        composers.filter { it.community in changed.mentionables }.forEach { it.mentionablesChanged() }
        appearanceViewState.value = core.appearance()
        appearanceState.value = appearanceViewState.value.appearance
        onRefreshed()
        // After the Privacy gate: core's GIF view follows the switch it just set.
        if (session is SessionState.SignedIn) gifs.refresh() else gifs.reset()
        if (session is SessionState.SignedIn) e2ee.refresh(views, requested)
        if (session is SessionState.SignedIn) settings.refresh(views, requested)
        if (session is SessionState.SignedIn) synchronized(channelMenus) { channelMenus.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(pinLists) { pinLists.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(communityAdmins) { communityAdmins.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(overviews) { overviews.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(overviews) { customLinks.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(callSoundboardLock) { callSoundboardStore }?.refresh(views, requested)
        // Under the lock: a sheet being made reads core before it is kept here, and must not miss this burst.
        if (session is SessionState.SignedIn) synchronized(entranceLock) { entranceState.value }?.refresh(views, requested)
        moderation.refresh(views, requested, signedIn = session is SessionState.SignedIn)
        if (session is SessionState.SignedIn) synchronized(moderationPages) { moderationPages.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(channelAdmins) { channelAdmins.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(roleAdmins) { roleAdmins.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(roleAssigns) { roleAssigns.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(channelMembers) { channelMembers.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(webhookPages) { webhookPages.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(emojiPages) { emojiPages.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(soundPages) { soundPages.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(permissionPages) { permissionPages.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(memberAdmins) { memberAdmins.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(mentionGroupStores) { mentionGroupStores.values.toList() }.forEach { it.refresh(views, requested) }
        if (session is SessionState.SignedIn) synchronized(searches) { searches.values.toList() }.forEach { it.refresh(views, requested) }
        communityAdd.refresh(views, requested, signedIn = session is SessionState.SignedIn)
        instanceAdmin.refresh(views, requested)
        communityState.value = readCommunities()
        // The inbox re-reads only what the burst changed: its counts on a session or the rail, each
        // list on its own key; a refresh (or a retry) re-reads all three. A Typing change, or any
        // other view the inbox does not show, re-reads nothing.
        inbox.refresh(
            signedIn = session is SessionState.SignedIn,
            meId = (session as? SessionState.SignedIn)?.me?.id,
            counts = requested || changed.rail || changed.session,
            dms = requested || changed.directMessages,
            notifications = requested || changed.notifications,
        )
        friends.refresh(
            signedIn = session is SessionState.SignedIn,
            changed = requested || changed.friends || changed.session,
        )
        // Only some communities' channels changed: re-read those; anything else, all of them.
        val everything = requested || events.any { (it as? CoreEvent.ViewChanged)?.view !is ViewKey.Channels }
        val ids = if (everything) channelStates.keys.toSet() else changed.channels
        ids.forEach { id -> channelStates[id]?.let { it.value = readChannels(id) } }
        changed.channels.forEach { id -> if (channelStates.containsKey(id)) loadChannelLevels(id) }
        // The names' colours: only when the role styles changed, as `author_colours` copies them all.
        authorColourStates.forEach { (id, state) ->
            if (requested || id in changed.roleStyles || changed.session) state.value = readAuthorColours(id)
        }
        // The members: those whose list or channels (the voice rooms) changed, and any still
        // loading (the online map's arrival or failure need not name a community).
        val membersTouched = changed.members + changed.channels + changed.roleStyles
        memberStates.forEach { (id, state) ->
            if (requested || id in membersTouched || state.value.members !is Load.Ready) state.value = readMembers(id)
        }
        // The sheet over a channel: its own list (presence and user changes say so too), or the
        // community's, or the channel list that says which; and any still loading or failed.
        channelMemberStates.forEach { (id, watch) ->
            if (requested || id in changed.privateMembers || watch.communityId in membersTouched || watch.state.value.members !is Load.Ready) {
                watch.state.value = readChannelMembers(watch.communityId, id)
            }
        }
        // The profiles whose view changed, and any not yet ready (a load that ended says so too).
        profileStates.forEach { (id, state) ->
            if (requested || id in changed.profiles || state.value !is ProfileState.Ready) state.value = readProfile(id)
        }
        // Who is around in the open details: on the DM list's view, and while still loading.
        if (session is SessionState.SignedIn) {
            dmPresenceStates.forEach { (id, state) ->
                if (requested || changed.directMessages || state.value?.state !is LoadState.Ready) state.value = core.dmPresence(id)
            }
        }
    }

    /** Whether this signed-out stretch's notifications and kept files were already cleared. */
    private var ended = false

    private fun readCommunities(): Load<List<CommunitySummary>> {
        if (core.session() !is SessionState.SignedIn) return Load.Loading
        // The load state first, as in readChannels: the list can land between the two reads.
        val state = core.loadState(ViewKey.Communities)
        val rows = core.communities()
        return when (state) {
            is LoadState.Failed -> if (rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(rows.map(::summary))
            LoadState.Loading -> if (rows.isEmpty()) Load.Loading else Load.Ready(rows.map(::summary))
            LoadState.Ready -> Load.Ready(rows.map(::summary))
        }
    }

    private fun readChannels(communityId: String): Load<CommunityChannels> {
        if (core.session() !is SessionState.SignedIn) return Load.Loading
        // The load state first: the list can land between the two reads, and rows read before it
        // with Ready read after would be an empty list called Ready (#1053).
        val state = core.loadState(ViewKey.Channels(communityId))
        val rows = core.channels(communityId)
        val me = (core.session() as? SessionState.SignedIn)?.me?.id
        return when (state) {
            is LoadState.Failed -> if (rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(channelsOf(rows, ::isMuted, me))
            LoadState.Loading -> if (rows.isEmpty()) Load.Loading else Load.Ready(channelsOf(rows, ::isMuted, me))
            LoadState.Ready -> Load.Ready(channelsOf(rows, ::isMuted, me))
        }
    }

    /** Core's rule for a muted channel (its own level, else the default, is Nothing), if the level is known. */
    private fun isMuted(channelId: String): Boolean =
        core.channelNotifyLevelKnown(channelId)?.effective == NotifyLevel.MUTED

    /**
     * The members once both they and the online map have loaded: until the map has, everyone but
     * the reader would read as offline, so the sheet keeps its skeletons.
     */
    private fun readMembers(communityId: String): MembersModel {
        if (core.session() !is SessionState.SignedIn) return MembersModel()
        val list = core.members(communityId)
        val state = core.loadState(ViewKey.Members(communityId))
        val presence = core.membersPresence()
        return when {
            list == null && state is LoadState.Failed -> MembersModel(Load.Failed(viewErrorText(state.error)))
            presence is LoadState.Failed -> MembersModel(Load.Failed(viewErrorText(presence.error)))
            list == null || presence != LoadState.Ready -> MembersModel()
            else -> membersOf(list, core.channels(communityId))
        }
    }

    /**
     * Which people the sheet over a channel shows:
     *
     * - the channel list failed, or has no such channel: a failure, never the community's members;
     * - the channel list still loading: the skeleton;
     * - a restricted channel (core's `member_source`): the people who see it (core's
     *   `channel_members`, failed if the list or the online map failed), the skeleton while they
     *   load, or while it isn't known which list is the channel's;
     * - any other: the community's ([readMembers]), unless the channel list failed: the row is then
     *   an old one, and the channel may have become private since.
     */
    private fun readChannelMembers(communityId: String, channelId: String): MembersModel {
        if (core.session() !is SessionState.SignedIn) return MembersModel()
        // The load state first, as [readChannels] does.
        val listState = core.loadState(ViewKey.Channels(communityId))
        val rows = core.channels(communityId)
        val row = rows.firstOrNull { it.id == channelId }
        if (row == null) {
            return when (listState) {
                is LoadState.Failed -> MembersModel(Load.Failed(viewErrorText(listState.error)))
                LoadState.Loading -> MembersModel()
                LoadState.Ready -> MembersModel(Load.Failed(CHANNEL_GONE))
            }
        }
        // Restricted channels (private, or hidden from some role) list who sees them (#1349).
        when (core.memberSource(channelId)) {
            MemberSource.PENDING -> return MembersModel()
            MemberSource.COMMUNITY -> {
                if (listState is LoadState.Failed) return MembersModel(Load.Failed(viewErrorText(listState.error)))
                return readMembers(communityId)
            }
            MemberSource.CHANNEL -> Unit
        }
        val view = core.channelMembers(channelId)
        return when (val state = view.state) {
            is LoadState.Failed -> MembersModel(Load.Failed(viewErrorText(state.error)))
            LoadState.Loading -> MembersModel()
            LoadState.Ready -> membersOf(MemberList(view.members, view.truncated, onlineTotal = null, onlineTruncated = false), rows)
        }
    }

    private fun readProfile(userId: String): ProfileState {
        if (core.session() !is SessionState.SignedIn) return ProfileState.Loading
        return profileOf(core.profile(userId))
    }

    companion object {
        /** The channel list loaded and has no such channel (it was deleted): the sheet has no list to show. */
        const val CHANNEL_GONE = "This channel isn't available any more."

        /**
         * Core's profile as the sheet shows it: what is cached stands whatever the load state (an
         * offline phone shows the last copy); with nothing cached, NOT_FOUND is a deleted user.
         */
        fun profileOf(view: ProfileView): ProfileState {
            val profile = view.profile
            if (profile != null) {
                val user = profile.user
                return ProfileState.Ready(
                    ProfileCard(
                        id = user.id,
                        name = user.displayName?.takeIf { it.isNotBlank() } ?: user.username,
                        username = user.username,
                        avatarFileId = user.avatarFileId?.takeIf { it.isNotBlank() },
                        bannerFileId = profile.bannerFileId?.takeIf { it.isNotBlank() },
                        status = profile.status?.takeIf { it.isNotBlank() },
                        bio = profile.bio?.takeIf { it.isNotBlank() },
                        isMe = profile.isMe,
                    ),
                )
            }
            return when (val state = view.state) {
                LoadState.Loading -> ProfileState.Loading
                LoadState.Ready -> ProfileState.NotFound
                is LoadState.Failed -> if (state.error.code == "NOT_FOUND") {
                    ProfileState.NotFound
                } else {
                    ProfileState.Failed(viewErrorText(state.error))
                }
            }
        }

        /** Core's members as the sheet shows them; "In <room>" from the community's voice rooms. */
        fun membersOf(list: MemberList, channels: List<ChannelRow>): MembersModel {
            val rooms = channels.filter { it.kind == ChannelKind.VOICE }
            return MembersModel(
                Load.Ready(
                    list.members.map { member ->
                        val user = member.user
                        MemberItem(
                            id = user.id,
                            name = user.displayName?.takeIf { it.isNotBlank() } ?: user.username,
                            avatarFileId = user.avatarFileId,
                            role = member.displayRole?.name,
                            roleId = member.displayRole?.id,
                            rolePosition = member.displayRole?.position,
                            colour = member.colour,
                            roles = member.roles.map { it.name },
                            roleColours = member.roles.map { it.colour },
                            online = member.online,
                            idle = member.idle,
                            status = member.status,
                            inRoom = rooms.firstOrNull { room -> room.voiceUsers.any { it.id == user.id } }?.name,
                            joinedAtMs = member.joinedAtMs,
                        )
                    },
                ),
                truncated = list.truncated,
                onlineTotal = list.onlineTotal?.toInt(),
                onlineTruncated = list.onlineTruncated,
            )
        }

        fun summary(row: CommunityRow) = CommunitySummary(
            id = row.id,
            name = row.name,
            mentions = row.mentionCount.toInt(),
            unread = row.unreadCount > 0u,
            iconFileId = row.avatarFileId,
        )

        /** Text channels, then voice rooms, each in core's order (by position). */
        fun channelsOf(rows: List<ChannelRow>, muted: (String) -> Boolean = { false }, me: String? = null): CommunityChannels = CommunityChannels(
            text = rows.filter { it.kind == ChannelKind.TEXT }.map { row ->
                TextChannelItem(
                    id = row.id,
                    name = row.name,
                    icon = when {
                        row.preset == ChannelPreset.ANNOUNCEMENT -> ChannelIcon.Megaphone
                        row.isPrivate -> ChannelIcon.Lock
                        else -> ChannelIcon.Hash
                    },
                    unread = row.unreadCount > 0u,
                    mentions = row.mentionCount.toInt(),
                    muted = muted(row.id),
                )
            },
            voice = rows.filter { it.kind == ChannelKind.VOICE }.map { row ->
                VoiceRoomItem(
                    id = row.id,
                    name = row.name,
                    people = row.voiceUsers.map {
                        PersonItem(
                            it.id,
                            it.displayName ?: it.username,
                            avatarFileId = it.avatarFileId,
                            deafened = it.id in row.voiceDeafened,
                            serverMuted = it.id in row.voiceServerMuted,
                            replay = row.voiceReplays.firstOrNull { mark -> mark.userId == it.id }?.text,
                            you = it.id == me,
                        )
                    },
                )
            },
        )

        /** "You were removed from Lumen Studio", as core's event asks a UI to say; null after leaving. */
        fun removalMessage(name: String, cause: RemovalCause): String? {
            val community = name.ifBlank { "a community" }
            return when (cause) {
                is RemovalCause.Banned -> "You were banned from $community."
                is RemovalCause.Deleted -> if (name.isBlank()) "A community you were in was deleted." else "$name was deleted."
                is RemovalCause.Left -> null
                is RemovalCause.Kicked -> "You were removed from $community."
            }
        }
    }
}

/** What leaving a community says when the server gave no reason. */
const val LEAVE_COMMUNITY_FAILED = "Couldn't leave the community. Try again."

/**
 * What core lets the user see of [error] ("The owner can't leave..."), or null: anything else
 * (offline, a 5xx, not core's) reads as the caller's own friendly line.
 */
fun coreErrorText(error: Throwable): String? = (error as? CoreException)?.let { shownError(it) }

/**
 * Runs [action] for what this flow emits, a burst merged into one run that follows it. The flow is
 * read where it is emitted, so nothing is dropped while [action] waits (`EventPipe.observed` drops
 * the oldest of a slow collector's events). For an [action] that reads the state as it is then.
 */
internal suspend fun <T> Flow<T>.collectMerged(action: suspend () -> Unit): Unit = coroutineScope {
    val due = Channel<Unit>(Channel.CONFLATED)
    launch(Dispatchers.Unconfined) { collect { due.trySend(Unit) } }
    for (next in due) action()
}
