// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.RemotePictures
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.telecom.TelecomCallController
import app.semaphorechat.android.screens.LoungeText
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.Frame
import app.semaphorechat.android.screens.LoungeSettler
import app.semaphorechat.android.screens.frameOf
import app.semaphorechat.android.screens.ConnectFailure
import app.semaphorechat.android.screens.ConnectState
import app.semaphorechat.android.screens.DmDetailsModel
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.InboxTab
import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Navigator
import app.semaphorechat.android.screens.PickerMode
import app.semaphorechat.android.screens.CommunityAddStart
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.anchorOf
import app.semaphorechat.android.screens.ServerScheme
import app.semaphorechat.android.screens.BrowserSignInText
import app.semaphorechat.android.screens.ServerSummary
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.ShareTarget
import app.semaphorechat.android.screens.SignInState
import app.semaphorechat.android.screens.StartState
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.AppLink
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreException
import uniffi.semaphore.MessageLink
import uniffi.semaphore.ProbeOutcome
import uniffi.semaphore.RegistrationMode
import uniffi.semaphore.RestoreOutcome
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ServerInfo
import uniffi.semaphore.serverTroubleWords
import uniffi.semaphore.ServerInput
import uniffi.semaphore.ServerInputException
import uniffi.semaphore.ServerScheme as CoreServerScheme
import uniffi.semaphore.InviteLink
import uniffi.semaphore.SessionState
import uniffi.semaphore.SessionStorage
import uniffi.semaphore.SignInProblem
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.canonicalServerUrl
import uniffi.semaphore.retryDelay
import uniffi.semaphore.serverInputFromSaved
import uniffi.semaphore.signInFailureText
import uniffi.semaphore.signInProblemText
import uniffi.semaphore.serverTooOldText
import uniffi.semaphore.serverTooOldTitle
import uniffi.semaphore.SignOutReason
import uniffi.semaphore.e2eeKeysKept
import uniffi.semaphore.signOutNotice
import uniffi.semaphore.splitServerInput

/** The last community opened on each server, so a cold start opens it again (as Discord does). */
interface LastCommunity {
    fun get(server: String): String?
    fun set(server: String, communityId: String)
}

private const val TAG = "SemaphoreModel"

/** A link to a community or channel this account is not in (or that is gone). */
const val LINK_NO_ACCESS = "You don't have access to that, or it no longer exists."

/**
 * Tells the model when the device gets a network, for as long as the handle it returns is open. The
 * one it already has when the watch starts is not news.
 * The platform part is thin (a `ConnectivityManager` callback); the model's logic stays JVM-testable.
 */
fun interface NetworkWatch {
    fun watch(onAvailable: () -> Unit): AutoCloseable

    companion object {
        val None = NetworkWatch { AutoCloseable { } }
    }
}

/**
 * Tells a network that came up from [alreadyThere], the one in use when the callback was
 * registered: Android reports that one at once, which is no reason to try the server again.
 */
internal class NewNetworks(private var alreadyThere: Any?) {
    @Synchronized
    fun cameUp(network: Any): Boolean {
        val known = network == alreadyThere
        // Only the first report can be about it: later it went away and came back.
        alreadyThere = null
        return !known
    }
}

/** What an Answer to a call that has ended says. */
const val CALL_OVER = "The call has ended."

/** A burst of "network available" callbacks gives one retry, this long after the last. */
const val NETWORK_RETRY_DEBOUNCE_MS = 750L

/**
 * The app's state between core and the screens: which screen ([navigator]), the signed-out
 * screens' forms, and the Lounge's sheet. Core's session decides the top of the stack: signing in
 * opens the Lounge, losing the session goes back to sign-in. Plain Kotlin over [store], so the JVM
 * test drives it against the fake server without Android.
 */
class AppModel(
    private val core: SemaphoreCoreInterface,
    val store: CoreStore,
    private val scope: CoroutineScope,
    private val lastCommunity: LastCommunity,
    /** The server the last session was on (semaphore-mobile remembers it), or null. */
    private val lastServer: String?,
    private val networks: NetworkWatch = NetworkWatch.None,
    /** A session just signed in on [server] (restored or new): the push decision has its origin. */
    private val onSignedIn: (String) -> Unit = {},
    /** A signed-in session ended (not the signed-out read a cold start makes): forget its push. */
    private val onSignedOut: () -> Unit = {},
    /** A start's restore came back with no session: what the last one left can go. */
    private val onRestoredSignedOut: () -> Unit = {},
    private val networkDebounceMs: Long = NETWORK_RETRY_DEBOUNCE_MS,
    /** The call's state and controls over core, when the app has a voice engine. */
    val voice: VoiceStore? = null,
    /** Settings > Voice & video, kept on this phone; null without a voice engine. */
    val voiceSettings: VoiceSettingsStore? = null,
    /** Settings > Voice & video > Call sounds, this phone's own (#1183). */
    val callSounds: CallSoundsStore? = null,
    /** The DM call ringing in the app ([IncomingCallController.ring]), for the in-app prompt. */
    val ringing: StateFlow<Ring?> = MutableStateFlow(null),
    /** Pictures from other sites and Settings > Privacy (none in a test that doesn't need them). */
    val remoteContent: RemoteContent? = null,
    /** The link cards' and GIFs' pictures, provided to the chat only while [remoteContent] allows. */
    val pictures: RemotePictures? = null,
    /** Reads an opened invite link (core's, or a test's). */
    private val communityRules: CommunityAddRules = CommunityAddRules.Core,
    /** The conversations opened last: the share picker's Recent (#1178). Cleared at sign-out. */
    val recents: RecentConversations = RecentConversations.InMemory(),
    /** Whether the app is on screen: a failed restore retries by itself only while it is. */
    private val inForeground: () -> Boolean = { true },
    /** Whether a notification's Reply or Mark as read is running: it retries a restore as the screen does. */
    private val actionRunning: () -> Boolean = { false },
    /** The id of the server this session is on ([Servers]). */
    private val serverId: () -> String? = { null },
    /** Whether that server owns what names no server. */
    private val legacyServer: () -> Boolean = { true },
    /** Where core keeps its files; null where no keys can be kept (a test's fake core). */
    private val dataDir: String? = null,
) {
    val navigator = Navigator(Route.Start, onGone = ::gone)

    private val widthRangeState = MutableStateFlow(WidthRange.Phone)

    /** The window's width range, set by the screen (see [setWidthRange]); a phone until it says. */
    val widthRange: StateFlow<WidthRange> = widthRangeState

    /** Settles a bare list root at two-pane, remembering last-viewed and removed channels. */
    private val lounge = LoungeSettler(navigator, widthRange) { id -> store.watch(id) }

    /** Create an account, Forgot password and Reset password, over sign-in. */
    val auth = AuthStore(
        CoreAuth(core),
        scope,
        navigator,
        browserView = store.browserSignIn,
        onCreatedNotSignedIn = ::createdNotSignedIn,
    )

    private val welcomeState = MutableStateFlow<String?>(null)

    /** "Signed in as Ana", after signing in with a code: shown once, then [welcomeShown]. */
    val welcome: StateFlow<String?> = welcomeState

    fun welcomeShown() {
        welcomeState.value = null
    }

    private val linkWaitingState = MutableStateFlow(false)

    /** A sign-in link is held until the start screen is left. */
    val signInLinkWaiting: StateFlow<Boolean> = linkWaitingState

    /** Signing in with a code, over the signed-out screens. */
    val codeSignIn by lazy {
        CodeSignInStore(
            CoreCodeSignIn(core),
            scope,
            store.codeSignIn,
            onPassword = ::passwordSignInOn,
            onSignedIn = { welcomeState.value = it },
            onRefused = { linkNoticeState.value = it },
        )
    }

    private val startState = MutableStateFlow<StartState>(StartState.Starting)
    private val connectState = MutableStateFlow(savedConnectState(lastServer.orEmpty()))
    private val signInState = MutableStateFlow<SignInState?>(null)
    private val allOpenState = MutableStateFlow(false)
    private val inviteWaitingState = MutableStateFlow(false)
    private val sheetQueryState = MutableStateFlow("")

    val start: StateFlow<StartState> = startState
    val connect: StateFlow<ConnectState> = connectState
    val signIn: StateFlow<SignInState?> = signInState

    /**
     * An opened invite link waits for a sign-in: sign-in and Create an account say so. The public
     * invite lookup names no community, so neither can they.
     */
    val inviteWaiting: StateFlow<Boolean> = inviteWaitingState
    val allOpen: StateFlow<Boolean> = allOpenState
    val sheetQuery: StateFlow<String> = sheetQueryState

    /** The server signed in to, while signed in. */
    @Volatile
    var server: String? = null
        private set

    private var wasSignedIn = false

    /** The Sign out confirm was answered: the session that ends next is the user's own doing. */
    @Volatile
    private var deliberateSignOut = false

    private val settingsBackend: SettingsBackend = CoreSettings(core)

    /** Sign out… and its confirm, from the sheet's foot and the settings list. */
    val signOut = SignOutStore(
        settingsBackend,
        scope,
        onSigningOut = { deliberateSignOut = true },
        onFailed = { deliberateSignOut = false },
        keys = store.e2ee,
        keysLook = ::keysLook,
    )

    private fun keysLook(): () -> Boolean {
        val dir = dataDir
        val url = server
        val user = signedInUser()
        return { dir != null && url != null && user != null && e2eeKeysKept(dir, url, user) }
    }

    /** Guards [wasSignedIn] against [pendingLink], so a tap made while signing in is opened once. */
    private val linkLock = Any()

    /** A notification tapped before the session was signed in: opened once it is. */
    private var pendingLink: PendingTap? = null

    /** A friend request's tap waiting the same way, guarded by [linkLock]. */
    private var pendingFriends: FriendsTap? = null

    /** A tap's link, and the thread's parent when it was a thread reply. */
    private data class PendingTap(val link: MessageLink, val parentMessageId: String?)

    /**
     * An invite link opened while signed out (or before the restore finished): its join sheet
     * opens once signed in. Kept across sign-in and Create an account, never written anywhere.
     */
    private var pendingInvite: String? = null
        set(value) {
            field = value
            inviteWaitingState.value = value != null
        }

    /** A ring's notification (or its Answer) tapped before the session was signed in. */
    private var pendingCall: CallTap? = null

    /**
     * A link into the app (`semaphore://`, #1177) opened while signed out or before the restore
     * finished: it opens once signed in. The newest replaces an older one; a sign-out drops it.
     */
    private var pendingAppLink: AppLink? = null

    /**
     * A sign-in code's link opened while a session was still being restored: core asks about it
     * once that is decided. In memory only (it holds the code's secret), used once.
     */
    private var pendingSignInLink: String? = null

    /**
     * A link signed in to whose community the list hasn't confirmed yet (it hadn't loaded): decided
     * by [onCommunities] once it has, so nothing is opened or remembered for a community this
     * account isn't in.
     */
    private var awaitingList: AppLink? = null

    /**
     * A `semaphore://reset-password` link opened with no server known yet (restoring, or on
     * Connect): Forgot password opens with it once sign-in has a server ([toSignIn]). In memory
     * only, used once, dropped when signed in.
     */
    private var pendingReset: String? = null

    private val linkNoticeState = MutableStateFlow<String?>(null)

    /** Why a link opened nothing ([LINK_NO_ACCESS]) or an Answer joined nothing ([CALL_OVER]): shown once, then [linkNoticeShown]. */
    val linkNotice: StateFlow<String?> = linkNoticeState

    fun linkNoticeShown() {
        linkNoticeState.value = null
    }

    private val answerState = MutableStateFlow<AnswerRequest?>(null)

    /**
     * An Answer to carry out: the screen asks for the microphone if it must and joins
     * ([VoiceStore.pressDmJoin]), then calls [answerHandled].
     */
    val answerRequest: StateFlow<AnswerRequest?> = answerState

    private val networkLock = Any()
    private var networkHandle: AutoCloseable? = null
    private var networkRetry: Job? = null

    private val retryLock = Any()
    private var retryFailures = 0
    private var retryTimer: Job? = null
    private var restoreRunning = false
    private var restoreAttempt = 0L

    /** Leave community's question; before [init], whose collectors already read it. */
    private val communityLeaveState = MutableStateFlow<CommunityLeave?>(null)

    init {
        // While the restore can't reach the server, or found it too old, a returning network or
        // foreground retries it.
        scope.launch {
            startState.collect { watchNetwork() }
        }
        scope.launch { store.session.collect(::onSession) }
        scope.launch { store.communities.collect(::onCommunities) }
        // A community's Overview form lives while its settings are open (a recreation keeps it).
        // On every change (revisions, not the stack: settings opened and closed again before this
        // ran leave an equal stack, which the stack's flow would not send).
        scope.launch {
            navigator.revisions.collect {
                // The stack as it is now, not as emitted: a later push may have made a form already.
                store.keepOverviews { navigator.stack.value.filterIsInstance<Route.CommunitySettings>().mapTo(HashSet()) { it.communityId } }
                // A community's channel settings live while it is on the stack, a draft while its page is.
                store.keepCommunityChannels { navigator.stack.value }
                // Its roles settings while their pages are, a role's draft while its editor is.
                store.keepCommunityRoles { navigator.stack.value }
                // Role assignment while a Manage roles or a role's Members page is.
                store.keepRoleAssign { navigator.stack.value }
                store.keepChannelPages { navigator.stack.value }
                // Settings > Members while its page is; mention groups while theirs or an editor is.
                store.keepMembersPages { navigator.stack.value }
                // Settings > Moderation lives while its page is on the stack.
                store.keepModerationSettings { navigator.stack.value }
                // Settings > Custom emoji and Soundboard while their pages are (a preview stops with its page).
                store.keepAssetPages { navigator.stack.value }
                store.keepEntranceSound(navigator.stack.value)
            }
        }
        // The call's soundboard lives while the call is in its community.
        voice?.let { calls -> scope.launch { calls.room.collect { store.keepCallSoundboard((it as? VoiceRoomRef)?.communityId) } } }
        // Created, joined or opened from the sheet: the place a cold start returns to, as any other.
        store.communityAdd.onOpenCommunity = { id ->
            allOpenState.value = false
            openCommunity(id)
        }
        scope.launch {
            store.notices.collect { notice ->
                if (notice is CoreNotice.CommunityRemoved) {
                    forgetLeave { it != notice.communityId }
                    store.forgetEntranceSound(notice.communityId)
                }
                if (notice is CoreNotice.ChannelRemoved) {
                    lounge.channelRemoved(notice.communityId, notice.channelId)
                    navigator.closeChannel(notice.channelId)
                    navigator.closeChannelSettings(notice.channelId)
                }
                // Its settings go with it.
                if (notice is CoreNotice.CommunityRemoved) navigator.closeCommunitySettings(notice.communityId)
            }
        }
        voice?.let { voice ->
            // A joined (or retried) call opens its screen; a call that ends on its own closes it,
            // and the bar's notice says why on the screen underneath.
            voice.onJoined = ::openVoiceRoom
            voice.onCallOver = { linkNoticeState.value = CALL_OVER }
            scope.launch {
                voice.call.collect { call ->
                    if (call == null) navigator.closeCalls()
                }
            }
        }
        // Each conversation opened, newest first: the share picker's Recent.
        scope.launch {
            navigator.stack.collect { routes ->
                when (val top = routes.lastOrNull()) {
                    is Route.Channel -> recents.opened(ShareTarget.Channel(top.communityId, top.channelId).key)
                    is Route.Dm -> recents.opened(ShareTarget.Dm(top.id).key)
                    else -> Unit
                }
            }
        }
        scope.launch { lounge.run() }
        if (lastServer == null) {
            navigator.reset(Route.Connect)
        } else {
            restore(lastServer)
        }
    }

    // ----- start ---------------------------------------------------------------------------

    /**
     * One attempt at a time. A [retry] only follows an unreachable one: a timer that fires as the
     * user leaves for the sign-in screen does nothing.
     */
    private fun restore(server: String, retry: Boolean = false) {
        // Core's number for this attempt, taken in the same step as ours: after "Sign in again" or a
        // newer sign-in, core starts nothing for it.
        var ticket = 0uL
        val attempt = synchronized(retryLock) {
            if (restoreRunning) return
            val waiting = startState.value is StartState.Unreachable || startState.value is StartState.TooOld
            if (retry && !waiting) return
            restoreRunning = true
            retryTimer?.cancel()
            retryTimer = null
            startState.value = StartState.Restoring(server)
            ticket = core.restoreTicket()
            ++restoreAttempt
        }
        if (!retry) navigator.reset(Route.Start)
        scope.launch {
            // Left for the sign-in screen before this ran: there is nothing to restore any more.
            if (synchronized(retryLock) { restoreAttempt != attempt }) return@launch
            var reread: SessionStorage? = null
            val outcome = try {
                // The last attempt may not have been able to read the session.
                if (retry) reread = core.rereadSession(server)
                core.restoreSessionWith(server, ticket)
            } catch (failure: CoreException) {
                RestoreOutcome.Unreachable(uniffi.semaphore.ErrorView("", "", true, null))
            }
            var unreadable = false
            val current = synchronized(retryLock) {
                if (restoreAttempt != attempt) return@synchronized false
                // A store that couldn't be read is no sign-out. One that answered only after
                // [reread] stopped waiting says it is fine by now, but this attempt had no answer.
                unreadable = outcome == RestoreOutcome.NoSession &&
                    (reread == SessionStorage.UNAVAILABLE || core.sessionStorage() == SessionStorage.UNAVAILABLE)
                restoreRunning = false
                // In the same step as the check: [useAnotherServer] comes wholly before or after.
                if (outcome is RestoreOutcome.Unreachable) {
                    // A refused certificate reads as on the connect screen, in core's words.
                    val tls = if (outcome.error.code == "CLIENT_TLS") serverTroubleWords() else null
                    startState.value = StartState.Unreachable(
                        server,
                        outcome.error.code,
                        tls?.tlsBody ?: viewErrorText(outcome.error),
                        tls?.tlsTitle,
                    )
                    scheduleRetry(outcome.error.retryAfterMs)
                } else if (outcome is RestoreOutcome.TooOld) {
                    // No timer: an update takes a while. "Try again", the app coming back, an
                    // action and the network returning ask again.
                    startState.value = StartState.TooOld(
                        server,
                        serverTooOldTitle(),
                        serverTooOldText(outcome.url, outcome.name),
                    )
                } else if (unreadable) {
                    startState.value = StartState.Unreachable(server, StartState.STORE_UNREADABLE, "")
                    scheduleRetry(null)
                }
                true
            }
            if (!current || unreadable) return@launch
            when (outcome) {
                RestoreOutcome.SignedIn -> {
                    // onSession opens the Lounge; a success starts the failures again.
                    cancelRetryTimer()
                    synchronized(retryLock) { retryFailures = 0 }
                }
                // No session came back: a tap from before it (a notification of the session that
                // ended) is not for the next one, and the sign-in screen is not a place to keep it.
                RestoreOutcome.NoSession -> {
                    stopAutomaticRetry(resetFailures = true)
                    recents.clear()
                    onRestoredSignedOut()
                    dropPendingLink()
                    toConnect(server, notice = null)
                }
                RestoreOutcome.Refused -> {
                    // A session revoked while the app wasn't running: its recent conversations go too.
                    stopAutomaticRetry(resetFailures = true)
                    recents.clear()
                    onRestoredSignedOut()
                    dropPendingLink()
                    refused(server, noticeForLastSignOut())
                }
                is RestoreOutcome.Unreachable -> Unit // Shown above.
                is RestoreOutcome.TooOld -> {
                    stopAutomaticRetry(resetFailures = true)
                }
            }
        }
    }

    /**
     * The session is over: sign in again on the same server, saying why ([notice]; none after a
     * deliberate sign-out).
     */
    private suspend fun refused(server: String, notice: String?) {
        val outcome = runCatching { core.probeServer(server) }.getOrNull()
        val info = (outcome as? ProbeOutcome.Ok)?.info
        if (info == null || info.needsSetup) {
            toConnect(server, notice)
            if (outcome is ProbeOutcome.TooOld) fail(tooOld(outcome))
        } else {
            toSignIn(summaryOf(info), notice)
        }
    }

    /** What core says about the last session's end, in the sign-in screen's words. */
    private fun noticeForLastSignOut(): String? = core.lastSignOut()?.let { signOutNotice(it) }

    private fun cancelRetryTimer() = synchronized(retryLock) {
        retryTimer?.cancel()
        retryTimer = null
    }

    private fun stopAutomaticRetry(resetFailures: Boolean = false) {
        cancelRetryTimer()
        synchronized(networkLock) {
            networkRetry?.cancel()
            networkRetry = null
        }
        if (resetFailures) synchronized(retryLock) { retryFailures = 0 }
    }

    /** Whether a failed restore may retry by itself now: someone is waiting for it. */
    private fun mayRetry() = inForeground() || actionRunning()

    /** The restore ended with the session still stored: another try may resume it. */
    private fun waitingToRestore() = startState.value.let { it is StartState.Unreachable || it is StartState.TooOld }

    /** A notification action started: it needs the session, so a restore that waits tries at once. */
    fun actionBegan() {
        if (waitingToRestore()) retryRestore()
    }

    /** The server couldn't be reached: try again after core's delay, while [mayRetry]. */
    private fun scheduleRetry(retryAfterMs: ULong?) = synchronized(retryLock) {
        val failures = ++retryFailures
        if (!mayRetry()) return@synchronized
        val waitMs = retryDelay(failures.toUInt(), retryAfterMs).toMillis()
        retryTimer?.cancel()
        retryTimer = scope.launch {
            delay(waitMs)
            synchronized(retryLock) { retryTimer = null }
            if (mayRetry()) retryRestore()
        }
    }

    fun retryRestore() {
        val server = lastServer ?: return
        cancelRetryTimer()
        restore(server, retry = true)
    }

    /** The app came on screen: a restore that waits tries again, as a returning network does. */
    fun appForegrounded() {
        if (!inForeground()) return
        codeSignIn.setShown(true)
        if (!waitingToRestore()) return
        synchronized(networkLock) {
            networkRetry?.cancel()
            networkRetry = scope.launch {
                delay(networkDebounceMs)
                if (inForeground() && waitingToRestore()) retryRestore()
            }
        }
    }

    /** The app left the screen: no restore retry runs while it is away, unless an action waits for one. */
    fun appBackgrounded() {
        codeSignIn.setShown(false)
        if (actionRunning()) return
        cancelRetryTimer()
        synchronized(networkLock) {
            networkRetry?.cancel()
            networkRetry = null
        }
    }

    /**
     * One watch from the first unreachable start until the app is in or on the sign-in screen: a
     * new one for each retry would hear of the network again and again. Reads the state as it is
     * now, not as the collector saw it.
     */
    private fun watchNetwork() = synchronized(networkLock) {
        when (startState.value) {
            is StartState.Unreachable, is StartState.TooOld ->
                if (networkHandle == null) networkHandle = networks.watch(::onNetworkAvailable)
            is StartState.Restoring -> Unit
            else -> {
                networkHandle?.close()
                networkHandle = null
                networkRetry?.cancel()
                networkRetry = null
            }
        }
    }

    private fun onNetworkAvailable() = synchronized(networkLock) {
        if (!mayRetry()) return@synchronized
        networkRetry?.cancel()
        networkRetry = scope.launch {
            delay(networkDebounceMs)
            if (mayRetry() && waitingToRestore()) retryRestore()
        }
    }

    fun useAnotherServer() {
        // "Sign in again": a restore still in flight must not write over the sign-in screen. The
        // number moves first, so one that is only starting sees it and asks core for nothing.
        synchronized(retryLock) {
            restoreAttempt++
            restoreRunning = false
            startState.value = StartState.Starting
        }
        core.cancelRestore()
        // The place and the taps that waited were the session's left here.
        dropPendingLink()
        stopAutomaticRetry(resetFailures = true)
        auth.clearBrowserNote()
        toConnect(lastServer.orEmpty(), notice = null)
    }

    private fun toConnect(url: String, notice: String?) {
        stopAutomaticRetry()
        connectState.value = savedConnectState(url, notice)
        signInState.value = null
        auth.clear()
        startState.value = StartState.Starting
        navigator.reset(Route.Connect)
        deliverSignInLink()
    }

    // ----- signing in with a code --------------------------------------------------------------

    /**
     * A sign-in link another app opened this one with (LinkSignInActivity). Core asks before it
     * does anything with it, and says so when there is a session already. Never logged.
     */
    fun openSignInLink(url: String) {
        synchronized(linkLock) {
            pendingSignInLink = url
            linkWaitingState.value = true
        }
        if (wasSignedIn || navigator.top != Route.Start) deliverSignInLink()
    }

    private fun deliverSignInLink() {
        synchronized(linkLock) {
            linkWaitingState.value = false
            pendingSignInLink.also { pendingSignInLink = null }
        }?.let(codeSignIn::openLink)
    }

    /**
     * "Type the code" from the scanner. The letters are for one server: on its sign-in screen the
     * field opens, and before a server is chosen the connect screen says to enter its address.
     */
    fun typeInsteadOfScanning() {
        if (navigator.top == Route.SignIn && signInState.value?.server?.codeLabel != null) {
            codeSignIn.openTyping()
            return
        }
        codeSignIn.cancel()
        if (navigator.top == Route.Connect) {
            connectState.update { it.copy(typeFirst = uniffi.semaphore.codeSignInWords().typeNeedsServer) }
        }
    }

    /** "Use a password" for a code from outside: [server]'s sign-in screen, unless it is showing. */
    private fun passwordSignInOn(server: String) {
        // The server's sign-in stays behind the connect screen after Back and "Use another server".
        if (navigator.top == Route.SignIn && signInState.value?.server?.url?.removePrefix("https://") == server) return
        toConnect("", notice = null)
        onUrlChange(server)
        connect()
    }

    // ----- connect -------------------------------------------------------------------------

    /** The shared parser moves a pasted `http://` or `https://` into the selector. */
    fun onUrlChange(text: String) {
        val selected = connectState.value.scheme
        val split = splitServerInput(text, selected.toCoreScheme())
        connectState.update {
            it.copy(
                scheme = split.scheme.toScreenScheme(),
                url = split.host,
                urlError = null,
                failure = null,
                insecure = null,
            )
        }
    }

    fun onSchemeChange(scheme: ServerScheme) {
        connectState.update {
            it.copy(scheme = scheme, urlError = null, failure = null, insecure = null)
        }
    }

    fun connect() {
        val state = connectState.value
        val input = ServerInput(state.scheme.toCoreScheme(), state.url)
        val url = try {
            canonicalServerUrl(input)
        } catch (error: ServerInputException) {
            connectState.update {
                it.copy(urlError = error.message ?: "Enter a server address", failure = null, insecure = null)
            }
            return
        }
        val asked = state.scheme to state.url
        connectState.update { it.copy(probing = true, urlError = null, failure = null, insecure = null, typeFirst = null) }
        scope.launch {
            val outcome = try {
                core.probeServer(url)
            } catch (failure: CoreException) {
                ProbeOutcome.Failed(uniffi.semaphore.ErrorView("", "", false, null))
            }
            // The address changed while the probe ran: this answer is for another one, and the
            // spinner it started must not outlive it.
            if ((connectState.value.scheme to connectState.value.url) != asked) {
                connectState.update {
                    if ((it.scheme to it.url) != asked) it.copy(probing = false) else it
                }
                return@launch
            }
            when (outcome) {
                is ProbeOutcome.Ok -> {
                    val info = outcome.info
                    val summary = summaryOf(info)
                    when {
                        info.needsSetup -> connectState.update {
                            it.copy(probing = false, failure = ConnectFailure.NeedsSetup(info.url))
                        }
                        summary.insecure -> connectState.update { it.copy(probing = false, insecure = summary) }
                        else -> {
                            connectState.update { it.copy(probing = false) }
                            toSignIn(summary, notice = null)
                        }
                    }
                }
                is ProbeOutcome.Unreachable -> fail(ConnectFailure.Unreachable)
                is ProbeOutcome.TlsRefused -> fail(
                    serverTroubleWords().let { ConnectFailure.TlsRefused(it.tlsTitle, it.tlsBody) },
                )
                ProbeOutcome.NotSemaphore -> fail(
                    serverTroubleWords().let { ConnectFailure.NotSemaphore(it.notSemaphoreTitle, it.notSemaphoreBody) },
                )
                is ProbeOutcome.TooOld -> fail(tooOld(outcome))
                is ProbeOutcome.Failed -> fail(ConnectFailure.Failed(viewErrorText(outcome.error)))
            }
        }
    }

    private fun tooOld(outcome: ProbeOutcome.TooOld): ConnectFailure =
        ConnectFailure.ServerTooOld(serverTooOldTitle(), serverTooOldText(outcome.url, outcome.name))

    private fun fail(failure: ConnectFailure) {
        connectState.update { it.copy(probing = false, failure = failure) }
    }

    /** Continue past the plain-`http://` warning. */
    fun continueInsecure() {
        connectState.value.insecure?.let { toSignIn(it, notice = null) }
    }

    private fun toSignIn(server: ServerSummary, notice: String?) {
        stopAutomaticRetry()
        val previous = signInState.value
        signInState.value = SignInState(
            server = server,
            username = if (previous?.server?.url == server.url) previous.username else "",
            notice = notice,
        )
        navigator.reset(Route.Connect)
        navigator.push(Route.SignIn)
        // A reset link that came before any server was known: Forgot password, with it, now.
        synchronized(linkLock) { pendingReset.also { pendingReset = null } }?.let { auth.openResetFromLink(server, it) }
        deliverSignInLink()
    }

    // ----- sign in -------------------------------------------------------------------------

    fun onUsernameChange(value: String) = signInState.update { it?.copy(username = value, error = null) }

    fun onPasswordChange(value: String) = signInState.update { it?.copy(password = value, error = null) }

    fun signIn() {
        val state = signInState.value ?: return
        if (state.busy || !state.server.passwordSignIn) return
        stopAutomaticRetry()
        signInState.value = state.copy(busy = true, error = null)
        scope.launch {
            val error = try {
                core.signIn(state.server.url, state.username.trim(), state.password)
                (core.session() as? SessionState.SignInFailed)?.error?.let { signInFailureText(it) }
            } catch (_: CoreException) {
                signInProblemText(SignInProblem.SERVER)
            }
            // Success clears the form when the session opens the Lounge (onSession).
            // Core asks the server again when it refuses because passwords are off: draw what there is now.
            val server = if (error != null) core.serverInfo()?.let(::summaryOf) else null
            if (error != null) {
                signInState.update {
                    it?.copy(
                        busy = false,
                        password = "",
                        error = error,
                        server = server?.takeIf { now -> now.url == it.server.url } ?: it.server,
                    )
                }
            }
        }
    }

    /** "Create an account", on the server sign-in is for. */
    fun openRegister() {
        val invite = synchronized(linkLock) { pendingInvite }
        signInState.value?.let { auth.openRegister(it.server, invite.orEmpty()) }
    }

    /** "Forgot your password?": the username typed goes along when it is an email. */
    fun openForgot() {
        signInState.value?.let { auth.openForgot(it.server, it.username) }
    }

    /** The account was made but its sign-in failed: sign-in, with the name, saying so. */
    private fun createdNotSignedIn(username: String) {
        signInState.update { it?.copy(username = username, password = "", busy = false, error = null, notice = ACCOUNT_CREATED) }
    }

    /** Back to sign-in from the account screens, its password field empty. */
    fun backToSignIn() {
        auth.backToSignIn()
        signInState.update { it?.copy(password = "", error = null) }
    }

    fun changeServer() {
        auth.clearBrowserNote()
        if (!navigator.pop()) navigator.reset(Route.Connect)
    }

    // ----- the session ---------------------------------------------------------------------

    private fun onSession(session: SessionState) {
        when (session) {
            is SessionState.SignedIn -> if (!wasSignedIn) {
                stopAutomaticRetry(resetFailures = true)
                signOut.signedIn()
                // A code can sign in to another server than the screen under it is for.
                server = codeSignIn.takeServer() ?: signInState.value?.server?.url ?: lastServer ?: connectState.value.url
                remoteContent?.serverChanged(server)
                store.communityAdd.server = server
                voice?.server = server
                // This sign-in is Create an account's, with the link's code: it joined already.
                val registeredWith = auth.register.value?.takeIf { it.busy }?.inviteCode?.trim()
                signInState.value = null
                auth.clear()
                auth.clearBrowserNote()
                codeSignIn.clear()
                startState.value = StartState.Starting
                // The held invite link is decided before the Lounge shows, so its sheet is there with it.
                synchronized(linkLock) { pendingInvite.also { pendingInvite = null } }
                    ?.takeIf { it != registeredWith }
                    ?.let(store.communityAdd::openInvite)
                account = "$server|${session.me.id}"
                // A killed process's place opens before the communities pick a home: a frame of
                // that home would drop what was saved for the place's page (its pins).
                val restored = synchronized(linkLock) { pendingPlace }
                if (restored == null || !openPlace(restored)) navigator.reset(Route.Community(null))
                onCommunities(store.communities.value)
                // After `server` is set: the push decision needs the origin the subscription
                // belongs to, and the UI's effect may run before this collector.
                server?.let(onSignedIn)
                var call: CallTap? = null
                var place: SavedPlace? = null
                var friendsTap: FriendsTap? = null
                var invite: String? = null
                var appLink: AppLink? = null
                val tapped = synchronized(linkLock) {
                    wasSignedIn = true
                    // One that came during the steps above.
                    place = pendingPlace?.takeIf { it !== restored }
                    pendingPlace = null
                    call = pendingCall
                    pendingCall = null
                    // One that came during the steps above.
                    invite = pendingInvite
                    pendingInvite = null
                    appLink = pendingAppLink
                    pendingAppLink = null
                    pendingReset = null
                    friendsTap = pendingFriends
                    pendingFriends = null
                    pendingLink.also { pendingLink = null }
                }
                // Under anything tapped since: the taps open over it.
                place?.let { openPlace(it) }
                tapped?.let { go(it.link, it.parentMessageId) }
                friendsTap?.let(::goFriendRequests)
                appLink?.let(::goApp)
                // A code opened while the session was being restored: there is one now.
                deliverSignInLink()
                call?.let(::goCall)
                invite?.takeIf { it != registeredWith }?.let(store.communityAdd::openInvite)
                // A ring a push posted with no session to hand it to: core rings it now, if it is
                // still going.
                // The newest that is still going; the others are dropped with it.
                LastPushedRing.takeAll(serverId())
                    .lastOrNull { ringRemainingMs(it.expiresAtMs, System.currentTimeMillis()) > 0 }
                    ?.let { held -> runCatching { core.pushIncomingCall(held.toPushed()) } }
            }
            SessionState.SignedOut -> if (wasSignedIn) {
                // Revoked, expired, or signed out elsewhere: back to sign-in, saying so.
                stopAutomaticRetry()
                synchronized(linkLock) {
                    wasSignedIn = false
                    pendingLink = null
                    pendingFriends = null
                    pendingCall = null
                    pendingPlace = null
                    pendingAppLink = null
                    awaitingList = null
                    pendingReset = null
                }
                answerState.value = null
                recents.clear()
                auth.clearBrowserNote()
                val url = server
                server = null
                store.communityAdd.server = null
                voice?.server = null
                remoteContent?.serverChanged(null)
                onSignedOut()
                allOpenState.value = false
                // Signing out on purpose is not "Your session ended", nor is what the server does
                // to a device that takes itself off the list.
                val reason = if (deliberateSignOut) null else core.lastSignOut()?.takeUnless { signOut.underWay && it in OWN_DOING }
                val notice = listOfNotNull(reason?.let { signOutNotice(it) }, store.e2ee.takeLost()).joinToString("\n").ifEmpty { null }
                signOut.sessionEnded()
                deliberateSignOut = false
                if (url == null) toConnect("", notice) else scope.launch { refused(url, notice) }
            }
            else -> Unit
        }
    }

    /**
     * The Lounge opened before the communities had: pick the one last opened here, else the
     * first. A community that went away goes back to picking.
     */
    private fun onCommunities(communities: Load<List<CommunitySummary>>) {
        val list = (communities as? Load.Ready)?.value ?: return
        forgetLeave { id -> list.any { it.id == id } }
        val remembered = server?.let(lastCommunity::get)
        val pick = list.firstOrNull { it.id == remembered } ?: list.firstOrNull()
        // The check and the reset in one step: this runs on its own thread, beside the session's
        // collector and a kick's notice, and what they push or close in between is neither reset
        // over nor lost (CommunitySettingsNavJvmTest).
        navigator.resetIf(Route.Community(pick?.id)) { top ->
            val shown = Navigator.communityOf(top)
            top is Route.Community && top.id == null || shown != null && list.none { it.id == shown }
        }
        // A link that waited for this list: opened now, or the no-access notice.
        synchronized(linkLock) { awaitingList.also { awaitingList = null } }?.let(::goApp)
    }

    // ----- the Lounge ----------------------------------------------------------------------

    fun openCommunity(id: String) {
        forgetLeave { it == id }
        navigator.openCommunity(id)
        server?.let { lastCommunity.set(it, id) }
    }

    /** A channel pushed over the current screen, as a #mention and a created channel open it. */
    fun openChannel(id: String) {
        val community = navigator.community ?: return
        navigator.push(Route.Channel(community, id))
    }

    /** A channel tapped in the community's list: replaces the detail beside the list at two-pane. */
    fun openChannelFromList(id: String) {
        val community = navigator.community ?: return
        navigator.openChannelFromList(community, id)
    }

    /** The window's width range changed (a rotation, a fold, a resized window). */
    fun setWidthRange(range: WidthRange) {
        widthRangeState.value = range
    }

    /** The Join button of a voice room: its pre-join sheet, read from core. */
    fun openVoicePrejoin(communityId: String, channelId: String, micDenied: Boolean) {
        voice?.openPrejoin(communityId, channelId, micDenied)
    }

    /** The call's screen (a join's, a retry's, or the call bar's tap). */
    fun openVoiceRoom(room: CallRoomRef) {
        val route = when (room) {
            is VoiceRoomRef -> Route.Voice(room.communityId ?: navigator.community ?: return, room.channelId)
            is DmCallRef -> Route.DmCall(room.dmGroupId)
        }
        navigator.openCall(route)
    }

    /**
     * A ring's notification was tapped (or its Answer, or the full-screen ring's): its DM opens,
     * with the ring in the app, or the call is answered. Held until a restoring (or signing-in)
     * session is signed in, as a message tap is.
     */
    fun callTapped(tap: CallTap) {
        val now = synchronized(linkLock) {
            // Restoring, or the session signed in and onSession hasn't marked it yet (the same
            // window openLink keeps its tap through): held, and replayed by onSession.
            val signingIn = sessionOnItsWay()
            if (!wasSignedIn && signingIn) pendingCall = tap
            wasSignedIn
        }
        if (now) goCall(tap)
    }

    private fun goCall(tap: CallTap) {
        val ring = tap.ring
        // Held too long (no network, say): the DM opens, and no call is joined out of the blue.
        if (tap.stale(System.currentTimeMillis())) {
            openDm(ring.dmGroupId)
            return
        }
        // A cancel push said this call was over, before or after the tap.
        val cancelled = tap.answer &&
            CancelledRings.cancelled(ring, heldRing(ring.dmGroupId)?.startedAtMs?.toLong(), System.currentTimeMillis())
        // A ring this core never heard (the app started for it) rings here too; one it has is kept,
        // and one it stopped (cancelled, declined elsewhere) stays stopped.
        if (!cancelled) runCatching { core.pushIncomingCall(ring.toPushed()) }
        openDm(ring.dmGroupId)
        if (!tap.answer) return
        if (cancelled) callOver(ring.dmGroupId) else answerRingingCall(ring, ring.name, false)
    }

    private fun heldRing(dmGroupId: String) =
        runCatching { core.incomingCall() }.getOrNull()?.takeIf { it.dmGroupId == dmGroupId }

    /**
     * Answer for a ring, from a notification, the full-screen ring or the app's own prompt. One that
     * core stopped is over. One that ran out may have been answered in time (the app took a while to
     * start), so it goes on: the join asks the server whether the call is still on.
     */
    fun answerRingingCall(ring: Ring, name: String, video: Boolean) {
        val dmGroupId = ring.dmGroupId
        // A second Answer for the call being joined.
        if (voice?.holdsDm(dmGroupId) == true || answerState.value?.dmGroupId == dmGroupId) return
        // Core first, the clock after: a ring that runs out in between is not one core stopped.
        if (heldRing(dmGroupId) == null && ringRemainingMs(ring.expiresAtMs, System.currentTimeMillis()) > 0) {
            callOver(dmGroupId)
            return
        }
        // First, so Telecom's call is answered before its ring is gone (else it ends as missed).
        answerRing(dmGroupId, name, video)
        // Core holds the ring until the join runs: stop its ringtone now, without declining.
        runCatching { core.stopRingFor(dmGroupId) }
        runCatching { AppLog.d(TAG, "call answered dm=$dmGroupId") }
    }

    /** An answered ring that is over: nothing is joined. A missed-call notice stays. */
    private fun callOver(dmGroupId: String) {
        // Or a ring held from the push would ring once signed in.
        LastPushedRing.clear(dmGroupId, serverId())
        LastPushedRing.clear(dmGroupId)
        runCatching { AppLog.i("SemaphoreRing", "answer for a call that is over") }
        linkNoticeState.value = CALL_OVER
    }

    /** Telecom's controller, when it holds the incoming calls (a session's lifetime); null: no Telecom. */
    @Volatile
    var telecom: TelecomCallController? = null

    private val ringNames = java.util.concurrent.ConcurrentHashMap<String, String>()

    /**
     * Answer pressed here (the in-app prompt, the notification, the full-screen ring): through
     * Telecom's controller when it holds the call, which tells the system and then asks for the join
     * ([requestAnswer]); else the join is asked for directly.
     */
    fun answerRing(dmGroupId: String, name: String, video: Boolean) {
        ringNames[dmGroupId] = name
        val controller = telecom
        if (controller != null) controller.answer(dmGroupId, video) else requestAnswer(dmGroupId, video)
    }

    /** The screen joins the DM's call now (the mic dialog first, if it must). */
    fun requestAnswer(dmGroupId: String, video: Boolean, held: Boolean = false) {
        val name = ringNames.remove(dmGroupId)
            ?: runCatching { core.incomingCall()?.takeIf { it.dmGroupId == dmGroupId }?.groupName }.getOrNull()
            ?: ""
        answerState.value = AnswerRequest(dmGroupId, name, video, held)
    }

    /** The screen took the Answer. */
    fun answerHandled() {
        answerState.value = null
    }

    /** The in-app ring's Decline: core stops the ring and tells the server. */
    fun declineRing() {
        val dm = ringing.value?.dmGroupId
        runCatching { AppLog.d(TAG, "call rejected dm=${dm ?: "none"}") }
        val controller = telecom
        if (controller != null && dm != null) {
            // Telecom's call is rejected with it; the controller declines through core.
            controller.decline(dm)
            return
        }
        scope.launch { runCatching { core.declineIncomingCall() } }
    }

    /** The call bar's tap: the call's own screen, while there is one. */
    fun openCurrentCall() {
        voice?.currentRoom()?.let(::openVoiceRoom)
    }

    /** A text channel's chat: its list, kept for as long as the session. */
    fun chat(channelId: String, communityId: String? = null): ConversationStore =
        store.conversation(Conversation.Channel(channelId), communityId)

    /** A text channel's composer, with its unsent draft. */
    fun composer(communityId: String, channelId: String): ComposerStore = store.composer(communityId, channelId)

    /** The dock's Inbox: the inbox as the place shown (its lists start loading). */
    fun openInbox() {
        store.watchInbox()
        navigator.openInbox()
    }

    fun setInboxTab(tab: InboxTab) = store.inbox.setTab(tab)

    /** The inbox's Friends entry: the Friends screen over the inbox (its lists start loading). */
    fun openFriends() {
        store.watchFriends()
        navigator.openFriends()
    }

    /** A conversation from the inbox: its chat over the inbox. */
    fun openDm(id: String) {
        store.watchInbox()
        if (chatOnScreen() != Route.Dm(id)) navigator.openDm(id)
    }

    /** The page being read: the top, or at Wide the conversation beside a search of it. */
    private fun chatOnScreen(): Route =
        if (widthRange.value == WidthRange.Wide) anchorOf(navigator.stack.value) else navigator.top

    private val people: PeopleDirectory = CorePeople(core)

    /** The conversation [route] is the screen of, if it is one. */
    private fun conversationOf(route: Route): Conversation? = when (route) {
        is Route.Channel -> Conversation.Channel(route.channelId)
        is Route.Dm -> Conversation.DirectMessage(route.id)
        is Route.Thread -> Conversation.Thread(route.parentMessageId)
        else -> null
    }

    /** Whether [conversation] is still in the stack: Back returns to it, or it is on top. */
    fun holds(conversation: Conversation): Boolean = navigator.stack.value.any { conversationOf(it) == conversation }

    /**
     * Routes that left the stack: their conversations are left for good, so choosing one again is a
     * new visit (#1415). A thread also takes the channel (or DM) it opened around its parent,
     * unless that is in the stack itself: otherwise core would keep it on screen, skip its
     * notifications and count nothing in it as unread.
     */
    private fun gone(routes: List<Route>) {
        routes.forEach { route ->
            val context = (route as? Route.Thread)?.let { thread ->
                // Locals: the route lives in the screens module, so its properties don't smart cast here.
                val channelId = thread.channelId
                val dmId = thread.dmId
                when {
                    channelId != null -> Conversation.Channel(channelId)
                    dmId != null -> Conversation.DirectMessage(dmId)
                    else -> null
                }
            }
            listOfNotNull(conversationOf(route), context).forEach { if (!holds(it)) store.leave(it) }
        }
    }

    /** The New message picker, fresh: its search and picks last until [PeoplePickerStore.close]. */
    fun newMessagePicker(): PeoplePickerStore = PeoplePickerStore(people, scope, PickerMode.NewMessage)

    /** Add people to the group [dmId]: the people already in it are left out of the search. */
    fun addPeoplePicker(dmId: String): PeoplePickerStore {
        val members = store.inbox.dms.value[dmId]?.members?.map { it.id }.orEmpty().toSet()
        return PeoplePickerStore(people, scope, PickerMode.AddPeople, dmId = dmId, exclude = members)
    }

    /** Leave community's question and the community it is about; null when none is open. */
    val communityLeave: StateFlow<CommunityLeave?> = communityLeaveState

    /** The question's phase for [communityId]: another community's question is never shown here. */
    fun leavePhase(communityId: String?): LeavePhase =
        communityLeaveState.value?.takeIf { it.communityId == communityId }?.phase ?: LeavePhase.Idle

    /** The community menu's "Leave community" for [communityId]: the question asks. */
    fun askLeaveCommunity(communityId: String) = communityLeaveState.update {
        if (it?.phase is LeavePhase.Working) it else CommunityLeave(communityId, LeavePhase.Confirming)
    }

    /** Cancel: nothing while the request is on its way. */
    fun cancelLeaveCommunity() = communityLeaveState.update { if (it?.phase is LeavePhase.Working) it else null }

    /**
     * [communityId] went away (kicked, deleted, left elsewhere) or another community opened: its
     * question closes, so it can't come back over the next community.
     */
    private fun forgetLeave(keep: (String) -> Boolean) = communityLeaveState.update {
        if (it == null || keep(it.communityId)) it else null
    }

    /**
     * The community menu's "Mark all as read". Core marks it in one request and ignores a second
     * tap while it runs; [onFailed] is given a failure's line, on [scope].
     */
    fun markCommunityRead(communityId: String, onFailed: (String) -> Unit) {
        scope.launch {
            try {
                core.markCommunityRead(communityId)
            } catch (failure: CoreException) {
                onFailed(failureText(failure, LoungeText.MARK_ALL_FAILED))
            }
        }
    }

    /** This user is in a call in [communityId]: leaving ends it, and the question says so. */
    fun inCallIn(communityId: String): Boolean =
        (core.voice().room as? VoiceRoom.Channel)?.communityId == communityId

    /**
     * The question's button. Core drops the community once the server agrees (ending a call
     * there), and the community list moves the app on; the owner's refusal stays in the question
     * in the server's words.
     */
    fun confirmLeaveCommunity(communityId: String) {
        if (communityLeaveState.value?.phase is LeavePhase.Working) return
        communityLeaveState.value = CommunityLeave(communityId, LeavePhase.Working)
        scope.launch {
            val after = try {
                core.leaveCommunity(communityId)
                null
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                CommunityLeave(communityId, LeavePhase.Failed(coreErrorText(error) ?: LEAVE_COMMUNITY_FAILED))
            }
            // Only this community's question: it may have been closed meanwhile.
            communityLeaveState.update { if (it?.communityId == communityId) after else it }
        }
    }

    /** A profile's Message, for one open profile sheet. */
    fun messagePersonStore(): MessagePersonStore = MessagePersonStore(people, scope)

    /** Your own profile's Edit profile: Settings > Profile. */
    fun editProfile() = openSettingsSection(SettingsSection.Profile)

    /** "Leave group" and its confirm, for one open details sheet. */
    fun leaveStore(): LeaveStore = LeaveStore(people, scope)

    /** A conversation's details, from its row in the inbox's read; null while the row is not there. */
    fun details(id: String): DmDetailsModel? {
        val row = store.inbox.dms.value[id] ?: return null
        return dmDetails(row, (store.session.value as? SessionState.SignedIn)?.me)
    }

    /** A conversation was made (or already was): its chat over the inbox, so Back returns to the list. */
    fun createdDm(id: String) = openDm(id)

    /** A group was left: its notification goes, its chat goes, Back's place is the inbox. */
    fun leftDm(id: String) {
        store.withdrawDmNotifications(id)
        navigator.closeDm(id)
    }

    /**
     * A mention row: marked read, then its message over the inbox, so Back returns to the list (as
     * Discord's inbox): the channel, scrolled to the message, or its thread when the mention was a
     * reply in one. A mention with no message to show still opens its channel, at its newest row.
     * A mention that names no channel stays on the inbox.
     */
    fun openMention(id: String) {
        val row = store.inbox.openMention(id) ?: return
        val link = row.link
        val parent = row.parentMessageId ?: (link.conversation as? Conversation.Thread)?.parentMessageId
        when (val conversation = link.conversation) {
            is Conversation.Channel -> {
                val community = link.communityId ?: return
                (parent ?: link.messageId)?.let { chat(conversation.id, community).focus(it) }
                navigator.push(Route.Channel(community, conversation.id))
                if (parent != null) {
                    threadChat(parent, community, conversation.id).focus(link.messageId ?: parent)
                    navigator.push(Route.Thread(parent, community, conversation.id))
                }
            }
            is Conversation.DirectMessage -> {
                store.watchInbox()
                (parent ?: link.messageId)?.let { dmChat(conversation.id).focus(it) }
                openDm(conversation.id)
                if (parent != null) {
                    threadChat(parent).focus(link.messageId ?: parent)
                    navigator.push(Route.Thread(parent, dmId = conversation.id))
                }
            }
            is Conversation.Thread -> {
                threadChat(conversation.parentMessageId, link.communityId).focus(link.messageId ?: conversation.parentMessageId)
                navigator.push(Route.Thread(conversation.parentMessageId, link.communityId))
            }
        }
    }

    /** A thread's list, kept as a conversation's is; [communityId] and [channelId] give it the channel's rights. */
    fun threadChat(parentMessageId: String, communityId: String? = null, channelId: String? = null): ConversationStore =
        store.conversation(Conversation.Thread(parentMessageId), communityId, channelId)

    /** A thread's composer, with its unsent draft; [communityId] gives its mention suggestions, [channelId] its posting gate. */
    fun threadComposer(parentMessageId: String, communityId: String?, channelId: String?, dmId: String? = null): ComposerStore =
        store.threadComposer(parentMessageId, communityId, channelId, dmId)

    /**
     * A jump to a message's thread (a link, a notification, a search result, a pin), over its
     * channel: the channel shows the parent (opened at it when the list doesn't have it), and Back
     * returns there. [messageId] is the tapped reply, for a mention's jump; null opens at the parent.
     */
    fun openThread(
        communityId: String,
        channelId: String,
        parentMessageId: String,
        messageId: String? = null,
        /** Chosen in a search: the thread opens over it, and Back returns to its results. */
        overSearch: Boolean = false,
    ) {
        chat(channelId, communityId).focus(parentMessageId)
        if (messageId != null && messageId != parentMessageId) threadChat(parentMessageId, communityId, channelId).focus(messageId)
        val thread = Route.Thread(parentMessageId, communityId, channelId)
        if (!overSearch && chatOnScreen() != Route.Channel(communityId, channelId)) {
            server?.let { lastCommunity.set(it, communityId) }
            navigator.replace(Route.Community(communityId), Route.Channel(communityId, channelId), thread)
        } else {
            navigator.push(thread)
        }
    }

    /**
     * The thread of a message in [route]'s list (a channel or a DM), opened from that row. The list
     * holds the parent and the reader is at it, so nothing scrolls there and Back finds the place as
     * it was (#1415); [openThread] and [openThreadInDm] are jumps, which move the list to the parent.
     */
    fun openThreadFromRow(route: Route, parentMessageId: String) {
        val thread = when (route) {
            is Route.Channel -> Route.Thread(parentMessageId, route.communityId, route.channelId)
            is Route.Dm -> Route.Thread(parentMessageId, dmId = route.id)
            else -> return
        }
        // Only over that list (or a search beside it, which stays under the thread): a second tap
        // finds the thread already there.
        if (anchorOf(navigator.stack.value) == route) navigator.push(thread)
    }

    /** A message's thread in a DM: its conversation over the inbox, and Back returns there. */
    fun openThreadInDm(dmId: String, parentMessageId: String, messageId: String? = null, overSearch: Boolean = false) {
        store.watchInbox()
        dmChat(dmId).focus(parentMessageId)
        if (!overSearch) openDm(dmId)
        if (messageId != null && messageId != parentMessageId) threadChat(parentMessageId).focus(messageId)
        navigator.push(Route.Thread(parentMessageId, dmId = dmId))
    }

    /** A conversation's chat: its list, kept as a channel's is. */
    fun dmChat(id: String): ConversationStore = store.conversation(Conversation.DirectMessage(id))

    /** A conversation's composer, with its unsent draft. */
    fun dmComposer(id: String): ComposerStore = store.dmComposer(id)

    /**
     * A tapped #channel mention, which core resolved to [communityId]: a text channel of the
     * community on screen opens as a channel tap does; anything else (a voice channel, another
     * community, a DM on screen) goes as a channel link does, which says so when it can't be seen.
     */
    fun openMentionedChannel(communityId: String, channelId: String) {
        if (chatOnScreen() == Route.Channel(communityId, channelId)) return
        if (navigator.community == communityId) {
            val channels = (store.watch(communityId).value as? Load.Ready)?.value
            if (channels != null && channels.text.any { it.id == channelId }) {
                openChannel(channelId)
                return
            }
        }
        openChannelLink(communityId, channelId, null, null)
    }

    /** [channelId] over its community's home, as a notification opens it: Back goes home. */
    private fun openChannelOver(communityId: String, channelId: String) {
        server?.let { lastCommunity.set(it, communityId) }
        navigator.replace(Route.Community(communityId), Route.Channel(communityId, channelId))
    }

    /** Settings from the "All communities" sheet: the list, over the screen it was opened from. */
    fun openSettings() {
        allOpenState.value = false
        navigator.openSettings()
    }

    /** A section over the settings list. */
    fun openSettingsSection(section: SettingsSection) {
        navigator.openSettingsSection(section)
    }

    fun openAll() {
        sheetQueryState.value = ""
        allOpenState.value = true
    }

    fun closeAll() {
        allOpenState.value = false
    }

    fun onSheetQuery(query: String) {
        sheetQueryState.value = query
    }

    /** "Add a community": the dock's "+", the sheet's foot, or the empty state's buttons. */
    fun addCommunity(start: CommunityAddStart) {
        allOpenState.value = false
        store.communityAdd.open(start)
    }

    /**
     * An invite link opened the app (`semaphore://join/CODE`): its join sheet now, or once signed
     * in. Anything else is not this one's to open (#1177).
     */
    fun openInviteLink(link: String) {
        val code = (communityRules.readInvite(link, null) as? InviteLink.Code)?.code ?: return
        if (!link.trim().startsWith("semaphore://", ignoreCase = true)) return
        val now = synchronized(linkLock) {
            if (!wasSignedIn) pendingInvite = code
            wasSignedIn
        }
        if (now) {
            allOpenState.value = false
            store.communityAdd.openInvite(code)
        } else {
            // On Create an account already: the code goes in its field.
            auth.inviteCodeIfEmpty(code)
        }
    }

    /**
     * A link into the app (#1177): a `semaphore://` link from another app, or a link tapped in a
     * message. Says whether it was one: `false` leaves it to the browser (another server's link, or
     * any web link while signed out). Nothing is done by a link alone: it opens a screen or a sheet,
     * never a join, a send or a call. Signed out, it waits for the sign-in.
     */
    fun openAppLink(raw: String): Boolean {
        val link = uniffi.semaphore.parseAppLink(server, raw) ?: return false
        when (link) {
            // #1165's path: the join sheet, now or after the sign-in, the code kept for Create an account.
            is AppLink.Invite -> openInviteLink(raw)
            // The signed-out reset screen, for the server chosen; nothing while signed in.
            is AppLink.ResetPassword -> {
                val server = synchronized(linkLock) {
                    if (wasSignedIn) return true
                    val known = signInState.value?.server
                    if (known == null) pendingReset = raw
                    known
                }
                server?.let { auth.openResetFromLink(it, raw) }
            }
            else -> {
                val now = synchronized(linkLock) {
                    if (!wasSignedIn) pendingAppLink = link
                    wasSignedIn
                }
                if (now) goApp(link)
            }
        }
        return true
    }

    /** Where a link goes, signed in. A place this account can't see says so and stays put. */
    private fun goApp(link: AppLink) {
        // Before the community list has loaded, a link into a community waits for it: whether
        // this account is in it decides between opening it and saying it can't.
        val community = when (link) {
            is AppLink.Community -> link.communityId
            is AppLink.Channel -> link.communityId
            is AppLink.Message -> link.link.communityId
            else -> null
        }
        if (community != null && knownCommunity(community) == null) {
            synchronized(linkLock) { awaitingList = link }
            // The list may have landed in between: its collector found nothing waiting then.
            if (knownCommunity(community) != null) {
                synchronized(linkLock) { awaitingList.also { awaitingList = null } }?.let(::goApp)
            }
            return
        }
        allOpenState.value = false
        when (link) {
            is AppLink.Community -> if (knownCommunity(link.communityId) != false) {
                openCommunity(link.communityId)
            } else {
                linkNoticeState.value = LINK_NO_ACCESS
            }
            is AppLink.Channel -> openChannelLink(link.communityId, link.channelId, null, null)
            AppLink.DmInbox -> openInbox()
            is AppLink.Dm -> go(MessageLink(null, Conversation.DirectMessage(link.dmGroupId), null))
            is AppLink.Message -> {
                val target = link.link
                when (val conversation = target.conversation) {
                    is Conversation.Channel -> {
                        val community = target.communityId ?: return
                        openChannelLink(community, conversation.id, target.messageId, link.threadParentId)
                    }
                    is Conversation.DirectMessage -> {
                        val thread = link.threadParentId
                        when {
                            thread != null -> openThreadInDm(conversation.id, thread, target.messageId)
                            else -> {
                                target.messageId?.let { dmChat(conversation.id).focus(it) }
                                go(target)
                            }
                        }
                    }
                    // The web's links never name a thread as the conversation.
                    is Conversation.Thread -> Unit
                }
            }
            is AppLink.Invite, is AppLink.ResetPassword -> Unit
        }
    }

    // ----- share into the app (#1178) -----------------------------------------------------------

    /**
     * The conversation a direct-share shortcut names (its id is the notification's tag,
     * `dm:<id>` or `channel:<id>`, bare for the server that owns what names none), if this
     * account has it now; else null and the picker opens.
     */
    fun shareTargetOf(shortcutId: String): ShareTarget? {
        // Another server's conversation is not this one's, whatever its id.
        val named = Servers.serverOf(shortcutId)
        if (if (named == null) !legacyServer() else named != serverId()) return null
        val (kind, id) = Servers.untagged(shortcutId).split(':', limit = 2).takeIf { it.size == 2 && it[1].isNotEmpty() } ?: return null
        return when (kind) {
            "dm" -> ShareTarget.Dm(id).takeIf { store.inbox.dms.value.containsKey(id) }
            "channel" -> communityOfChannel(id)?.let { ShareTarget.Channel(it, id) }
            else -> null
        }
    }

    /** The community whose text channel [channelId] is, among those this account has loaded. */
    private fun communityOfChannel(channelId: String): String? {
        val communities = (store.communities.value as? Load.Ready)?.value ?: return null
        return communities.firstOrNull { community ->
            (store.watch(community.id).value as? Load.Ready)?.value?.text?.any { it.id == channelId } == true
        }?.id
    }

    /** Whether [target] is a conversation this account can open now: a DM it has, a text channel of its communities. */
    fun canShareTo(target: ShareTarget): Boolean = when (target) {
        is ShareTarget.Dm -> store.inbox.dms.value.containsKey(target.id)
        is ShareTarget.Channel -> knownCommunity(target.communityId) == true &&
            (store.watch(target.communityId).value as? Load.Ready)?.value?.text?.any { it.id == target.channelId } == true
    }

    /**
     * Opens [target] with what was shared in its composer, unsent: [text] after the draft there and
     * [picks] in its tray (checked against [maxFileBytes], the server's limit at the pick).
     */
    fun openShared(target: ShareTarget, text: String?, picks: List<PickedFile>, maxFileBytes: Long?, problem: String? = null) {
        allOpenState.value = false
        when (target) {
            is ShareTarget.Dm -> {
                dmComposer(target.id).share(text, picks, maxFileBytes, problem)
                if ((navigator.top as? Route.Dm)?.id != target.id) openDm(target.id)
            }
            is ShareTarget.Channel -> {
                composer(target.communityId, target.channelId).share(text, picks, maxFileBytes, problem)
                val top = navigator.top
                if (top !is Route.Channel || top.channelId != target.channelId) openChannelOver(target.communityId, target.channelId)
            }
        }
    }

    /** Whether [id] is one of this account's communities: null while the list hasn't loaded. */
    private fun knownCommunity(id: String): Boolean? =
        (store.communities.value as? Load.Ready)?.value?.any { it.id == id }

    /**
     * A channel link, at [messageId] and in the thread [threadParentId] when it names them. A
     * community or channel this account can't see opens nothing and says so; a voice channel
     * opens its community, where its room is one tap from Join (a link never joins a call).
     * Before the lists have loaded, it opens as asked: the chat reports what can't load.
     */
    private fun openChannelLink(
        communityId: String,
        channelId: String,
        messageId: String?,
        threadParentId: String?,
        overSearch: Boolean = false,
    ) {
        if (knownCommunity(communityId) == false) {
            linkNoticeState.value = LINK_NO_ACCESS
            return
        }
        val channels = (store.watch(communityId).value as? Load.Ready)?.value
        if (channels != null && channels.text.none { it.id == channelId }) {
            if (channels.voice.none { it.id == channelId }) linkNoticeState.value = LINK_NO_ACCESS
            openCommunity(communityId)
            return
        }
        if (threadParentId != null) {
            openThread(communityId, channelId, threadParentId, messageId, overSearch)
            return
        }
        messageId?.let { chat(channelId, communityId).focus(it) }
        // The channel already on screen only scrolls: its stack (and what Back does) stays.
        if (chatOnScreen() == Route.Channel(communityId, channelId)) return
        openChannelOver(communityId, channelId)
    }

    /**
     * A message chosen in a list (a pin, a search result): its conversation scrolled to it, or its
     * thread ([parentMessageId]) over the conversation. A channel goes as a link does
     * ([openChannelLink]: the one on screen only scrolls, another opens over its community's home,
     * one this account can no longer see says so); a DM opens over the inbox.
     */
    fun openMessage(
        communityId: String?,
        conversation: Conversation,
        messageId: String,
        parentMessageId: String? = null,
        /** Chosen in a search beside the chat (the Wide side panel). */
        besideChat: Boolean = false,
        /** Chosen in a search, not in another list (the pins) that may be open over one. */
        fromSearch: Boolean = false,
    ) {
        // Its thread is already on screen (a second tap before the list left): only the reply moves.
        val thread = navigator.top as? Route.Thread
        val here = when (conversation) {
            is Conversation.Channel -> thread?.channelId == conversation.id
            is Conversation.DirectMessage -> thread?.dmId == conversation.id
            is Conversation.Thread -> false
        }
        if (thread != null && here && thread.parentMessageId == parentMessageId) {
            if (messageId != parentMessageId) threadChat(thread.parentMessageId, thread.communityId, thread.channelId).focus(messageId)
            return
        }
        // Its own conversation scrolls beside it, and the search stays.
        val stack = navigator.stack.value
        val under = stack.getOrNull(stack.lastIndex - 1)
        if (besideChat && parentMessageId == null && navigator.top is Route.Search && under != null && conversationOf(under) == conversation) {
            when (conversation) {
                is Conversation.Channel -> communityId?.let { chat(conversation.id, it).focus(messageId) }
                is Conversation.DirectMessage -> dmChat(conversation.id).focus(messageId)
                is Conversation.Thread -> Unit
            }
            return
        }
        // From search: a thread opens over it, so Back returns to the results. Anything else takes
        // the search off the stack first, so a result in the conversation under it only scrolls it.
        val overSearch = fromSearch && parentMessageId != null && navigator.top is Route.Search
        if (!overSearch && navigator.top is Route.Search) navigator.pop()
        when (conversation) {
            is Conversation.Channel -> communityId?.let { openChannelLink(it, conversation.id, messageId, parentMessageId, overSearch) }
            is Conversation.DirectMessage -> if (parentMessageId != null) {
                openThreadInDm(conversation.id, parentMessageId, messageId, overSearch)
            } else {
                dmChat(conversation.id).focus(messageId)
                if ((navigator.top as? Route.Dm)?.id != conversation.id) openDm(conversation.id)
            }
            // Lists name the channel or DM a message is in, never a thread.
            is Conversation.Thread -> Unit
        }
    }

    /** Message search over the conversation on screen: a channel ([communityId] and [channelId]) or a DM ([dmId]). */
    fun openSearch(communityId: String? = null, channelId: String? = null, dmId: String? = null) {
        val route = Route.Search(communityId, channelId, dmId)
        // Opened, not come back to: its field takes the keyboard.
        store.search(route).focusPending = true
        navigator.push(route)
    }

    /** "Copy link" on a message: the web's link to it, or to its thread for [threadParentId]. */
    fun messageLink(conversation: Conversation, communityId: String?, messageId: String, threadParentId: String? = null): String? {
        val server = server ?: return null
        return uniffi.semaphore.messageLinkUrl(server, communityId, conversation, messageId, threadParentId)
    }

    /** "Copy link" on a channel: the web's link to it. */
    fun channelLink(communityId: String, channelId: String): String? {
        val server = server ?: return null
        return uniffi.semaphore.channelLinkUrl(server, communityId, channelId)
    }

    /**
     * Restoring, or about to try again (a tap from while the start waits is kept too), or signed in
     * with the Lounge on its way (onSession hasn't marked it yet, #1052).
     */
    private fun sessionOnItsWay(): Boolean = when (startState.value) {
        is StartState.Restoring, is StartState.Unreachable, is StartState.TooOld -> true
        else -> store.session.value is SessionState.SignedIn
    }

    /**
     * A tapped notification: its channel, over its community's home (Back goes there). A DM opens
     * its conversation over the inbox; a thread reply opens its thread ([parentMessageId]). A tap
     * that started the app waits for the restore it started — and only that one: signed out, or on
     * the sign-in screen, there is no session for it (it is a notification of an ended one).
     */
    fun openLink(link: MessageLink, parentMessageId: String? = null) {
        val now = synchronized(linkLock) {
            // Restoring, or signed in with the Lounge on its way (onSession hasn't marked it yet,
            // #1052): kept, and opened by onSession's hand-over.
            val signingIn = sessionOnItsWay()
            if (!wasSignedIn && signingIn) pendingLink = PendingTap(link, parentMessageId)
            wasSignedIn
        }
        if (now) go(link, parentMessageId)
    }

    private fun dropPendingLink() = synchronized(linkLock) {
        pendingPlace = null
        pendingLink = null
        pendingFriends = null
        pendingCall = null
    }

    /**
     * A tapped friend request: Friends > Pending. Held through a restore like [openLink]'s taps,
     * and dropped for any account but the one it was posted for.
     */
    fun openFriendRequests(tap: FriendsTap) {
        val now = synchronized(linkLock) {
            val signingIn = sessionOnItsWay()
            if (!wasSignedIn && signingIn) pendingFriends = tap
            wasSignedIn
        }
        if (now) goFriendRequests(tap)
    }

    private fun goFriendRequests(tap: FriendsTap) {
        val signedIn = (core.session() as? SessionState.SignedIn)?.me?.id
        if (tap.userId != null && tap.userId != signedIn) return
        // The tab first: the screen must not show another one for a moment.
        store.friends.setTab(FriendsTab.Pending)
        openFriends()
    }

    private fun go(link: MessageLink, parentMessageId: String? = null) {
        val conversation = link.conversation
        if (parentMessageId != null) {
            when (conversation) {
                is Conversation.Channel -> link.communityId?.let { openThread(it, conversation.id, parentMessageId, link.messageId) }
                is Conversation.DirectMessage -> openThreadInDm(conversation.id, parentMessageId, link.messageId)
                is Conversation.Thread -> {
                    navigator.replace(Route.Community(link.communityId), Route.Thread(conversation.parentMessageId, link.communityId))
                }
            }
            return
        }
        if (conversation is Conversation.Thread) {
            navigator.replace(Route.Community(link.communityId), Route.Thread(conversation.parentMessageId, link.communityId))
            return
        }
        (conversation as? Conversation.DirectMessage)?.let { dm ->
            // A conversation the loaded inbox no longer lists was left elsewhere: the tap goes to
            // the inbox, not a chat that cannot load. Before the list has loaded, open it as asked.
            val listed = (store.inbox.state.value.dms as? Load.Ready)?.value
            if (listed != null && listed.none { it.id == dm.id }) openInbox() else openDm(dm.id)
            return
        }
        val channel = conversation as? Conversation.Channel
        val community = link.communityId
        if (channel == null || community == null) {
            if (navigator.top !is Route.Community) navigator.reset(Route.Community(navigator.community))
            return
        }
        server?.let { lastCommunity.set(it, community) }
        navigator.replace(Route.Community(community), Route.Channel(community, channel.id))
    }

    // ----- the place a killed process comes back to ----------------------------------------------

    /** A killed process's place, kept until the session is back. Guarded by [linkLock]. */
    private var pendingPlace: SavedPlace? = null

    /**
     * Whose the screens are: what the activity saved for them (a photo being taken, a file being
     * picked) comes back to this account only. Set before the screens open; kept at a sign-out,
     * whose screens are already going.
     */
    @Volatile
    var account: String = ""
        private set

    /** The screens to save with the activity (ids only), or null when there is nothing to keep. */
    fun savedPlace(): String? {
        val (signedIn, pending) = synchronized(linkLock) { wasSignedIn to pendingPlace }
        // Not back yet (saved again while restoring): the place still waiting is the place.
        if (!signedIn) return pending?.encode()
        val on = server ?: return null
        val userId = signedInUser() ?: return null
        return SavedPlace(on, userId, navigator.stack.value).encode().ifEmpty { null }
    }

    /**
     * A new process's activity has [saved], from the one Android killed: its screens open once the
     * session is back, for the same account on the same server, so what was being picked there (a
     * photo, a file) lands in its conversation. A tap that started the app opens over them.
     */
    fun restorePlace(saved: String?) {
        val place = SavedPlace.decode(saved) ?: return
        val now = synchronized(linkLock) {
            if (!wasSignedIn) pendingPlace = place
            wasSignedIn
        }
        // A process that restored without an activity (a push) still shows its untouched home.
        val stack = navigator.stack.value
        if (now && stack.size == 1 && stack.first() is Route.Community) openPlace(place)
    }

    private fun signedInUser(): String? = (core.session() as? SessionState.SignedIn)?.me?.id

    /** `false` when [place] is another account's or server's, and nothing opened. */
    private fun openPlace(place: SavedPlace): Boolean {
        if (place.server != server || place.userId != signedInUser()) return false
        val routes = place.routes
        if (Route.Inbox in routes) store.watchInbox()
        if (Route.Friends in routes) store.watchFriends()
        // A thread's parent is read from its conversation's list.
        for (thread in routes.filterIsInstance<Route.Thread>()) {
            val community = thread.communityId
            val channel = thread.channelId
            val dm = thread.dmId
            if (dm != null) {
                dmChat(dm).focus(thread.parentMessageId)
            } else if (community != null && channel != null) {
                chat(channel, community).focus(thread.parentMessageId)
            }
        }
        navigator.replace(*routes.toTypedArray())
        routes.forEach(::checkStillThere)
        return true
    }

    /** Whether the account is in [community], once the list says so. */
    private suspend fun inCommunity(community: String): Boolean =
        (store.communities.first { it is Load.Ready } as Load.Ready).value.any { it.id == community }

    /** A restored community or conversation that is gone by now: the normal start instead, once its list says so. */
    private fun checkStillThere(route: Route) {
        val community = Navigator.communityOf(route)
        val channel = when (route) {
            is Route.Channel -> route.communityId to route.channelId
            is Route.Thread -> route.communityId?.let { community -> route.channelId?.let { community to it } }
            else -> null
        }
        val dm = when (route) {
            is Route.Dm -> route.id
            is Route.Thread -> route.dmId
            else -> null
        }
        if (community == null && dm == null) return
        scope.launch {
            val there = if (community != null && !inCommunity(community)) {
                false
            } else if (channel != null) {
                val channels = store.watch(channel.first).first { it is Load.Ready } as Load.Ready
                channels.value.text.any { it.id == channel.second }
            } else if (dm != null) {
                val inbox = store.inbox.state.first { it.dms is Load.Ready }.dms as Load.Ready
                inbox.value.any { it.id == dm }
            } else {
                true
            }
            // Only while it is still where the user is: they may have gone elsewhere meanwhile.
            if (!there && route in navigator.stack.value) {
                navigator.reset(Route.Community(null))
                onCommunities(store.communities.value)
            }
        }
    }

    /** The system Back with no overlay open: one screen back, or `false` for the platform's. A
     * settings section left this way drops its draft; a recreation only hides it. */
    fun back(range: WidthRange = widthRange.value): Boolean {
        val section = (navigator.top as? Route.Settings)?.section
        val popped = navigator.back(backRange(range))
        if (popped && section != null) store.settings.close(section)
        return popped
    }

    /** Back has somewhere to go inside the app at [range] (else the platform takes it). */
    fun canBack(range: WidthRange = widthRange.value): Boolean = navigator.canBack(backRange(range))

    /** Two panes' Back rules apply to the Lounge and to settings; the sign-in screens are one column. */
    private fun backRange(range: WidthRange): WidthRange =
        if (frameOf(navigator.stack.value) is Frame.Single) WidthRange.Phone else range

    companion object {
        fun summaryOf(info: ServerInfo) = ServerSummary(
            url = info.url,
            name = info.name,
            // Registering makes a username and password account.
            canRegister = info.passwordSignIn && info.registration != RegistrationMode.CLOSED,
            passwordReset = info.passwordReset,
            codeLabel = if (info.deviceLinkSignIn) uniffi.semaphore.codeSignInWords().typeTheCode else null,
            browserSignIn = info.appBrowserSignIn,
            passwordSignIn = info.passwordSignIn,
            browserLabel = info.provider?.let { uniffi.semaphore.browserSignInLabel(it.buttonText) }
                ?: BrowserSignInText.BUTTON,
            noWayText = if (!info.passwordSignIn && !info.appBrowserSignIn) uniffi.semaphore.noWayToSignInText() else null,
        )
    }
}

private fun ServerScheme.toCoreScheme(): CoreServerScheme = when (this) {
    ServerScheme.Https -> CoreServerScheme.HTTPS
    ServerScheme.Http -> CoreServerScheme.HTTP
}

private fun CoreServerScheme.toScreenScheme(): ServerScheme = when (this) {
    CoreServerScheme.HTTPS -> ServerScheme.Https
    CoreServerScheme.HTTP -> ServerScheme.Http
}

/** How a session can end by what signing out of this device does to it. */
private val OWN_DOING = setOf(SignOutReason.SIGNED_OUT_ELSEWHERE, SignOutReason.EXPIRED)

/** A saved server as the connect screen holds it: the dropdown takes its scheme, the field its host. */
private fun savedConnectState(url: String, notice: String? = null): ConnectState {
    if (url.isBlank()) return ConnectState(notice = notice)
    val input = serverInputFromSaved(url)
    return ConnectState(scheme = input.scheme.toScreenScheme(), url = input.host, notice = notice)
}

/** A ring's notification tapped: the ring, and whether it was Answer. */
data class CallTap(val ring: Ring, val answer: Boolean) {
    /** When it was tapped: it may wait for the session (the app starting, or no network). */
    internal var tappedAtMs: Long = System.currentTimeMillis()

    /** An Answer nobody expects to join any more: it waited longer than a call rings. */
    fun stale(nowMs: Long): Boolean = answer && nowMs - tappedAtMs > RING_MS
}

/** An Answer the screen carries out: the DM whose call to join, and its name for the call screen. */
data class AnswerRequest(
    val dmGroupId: String,
    val name: String,
    val video: Boolean = false,
    /** The system holds the call already, so the join starts muted. */
    val held: Boolean = false,
)

/** Leave community's question for one community, and where it is. */
data class CommunityLeave(val communityId: String, val phase: LeavePhase)
