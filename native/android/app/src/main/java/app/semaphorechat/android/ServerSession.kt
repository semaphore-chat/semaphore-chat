// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.NotificationManager
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.provider.Settings
import android.widget.Toast
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import uniffi.semaphore_mobile.ServerRef
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.telecom.TelecomFeed
import app.semaphorechat.android.telecom.TelecomRuntime
import app.semaphorechat.android.telecom.TelecomSession
import app.semaphorechat.android.telecom.TelecomSwitch
import app.semaphorechat.android.voice.LiveKitRoomGateway
import uniffi.semaphore.NetworkState
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SessionState
import uniffi.semaphore.SessionStorage
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.start

private const val TAG = "SemaphoreHost"

/**
 * One server: its core over the real transports (semaphore-mobile), the [AppModel] over it, its
 * stores, its pictures and its opened files. What the phone has once (the engine, the call slot,
 * the settings, the network) is [AppHost]'s. Built by [open] and, in the app, kept for the life of
 * the process: a recreated activity finds the same one, and signing out keeps it.
 */
class ServerSession private constructor(
    private val device: AppHost,
    val host: MobileHost,
    val model: AppModel,
    val scope: CoroutineScope,
    private val events: EventPipe,
    private val mainScope: CoroutineScope,
    /** Its hooks into the app's: the network, the soundboard volume, the settings' preview. */
    private val hooks: List<AutoCloseable>,
    /** The chat's pictures, through core's `file`. */
    val images: AttachmentLoader,
    /** Avatars and community icons, through core's `file`, in caches of their own by drawn size. */
    val avatars: AvatarLoaders,
    /** Opens sent files in other apps. */
    val files: FileOpener,
    /** Saves to the device: they outlive the chat they were started in. */
    val saves: MediaSaves,
    /** The call's state and controls, and the LiveKit room behind them. */
    val voice: VoiceStore,
    /** The DM call ringing, and where it shows (the in-app prompt or the call notification). */
    val incoming: IncomingCalls,
    /** The image viewer's pictures at screen size, through core's `file`. */
    val viewerPictures: ViewerPictureLoader,
    /** The call's sound cues (#1183). */
    private val cues: CallCues,
    /** Telecom for DM rings, or null where it is off. */
    private val telecom: TelecomSession? = null,
    /** Which listed server this is. */
    private val identity: ServerIdentity,
    /** What is still sending, and what that keeps running (#1622). */
    val uploads: UploadWatch,
    /** Sign-ins on other devices and a session that won't be kept, collected from the start. */
    val accountNotices: AccountNoticeStore? = null,
) {
    /** This server's id on this phone ([Servers]); null before it has signed in anywhere. */
    val serverId: String?
        get() = identity.ref()?.id

    /** This server's UnifiedPush registration; null: not known which, so none is to be touched. */
    val pushInstance: String?
        get() = identity.pushInstance()

    /**
     * How many remote audio tracks of [identity] the room has subscribed (the engine's own
     * view: the device test asserts a call hears the other participant).
     */
    fun subscribedAudioTracks(identity: String): Int =
        device.gateway.snapshot().participants.firstOrNull { it.identity == identity }?.audioTracks?.size ?: 0

    /**
     * How many of [identity]'s video tracks the engine asks the server for (the SDK's
     * `isDesired`). Stop watching sets it false and tells the server at once; the SDK keeps
     * the track object on the publication until the server renegotiates, so
     * [subscribedVideoTracks] can lag behind it.
     */
    fun desiredVideoTracks(identity: String): Int =
        device.gateway.snapshot().participants.firstOrNull { it.identity == identity }
            ?.publications?.count { it.video && it.desired } ?: 0

    /**
     * How many of [identity]'s video tracks are subscribed (the device test asserts a tile on
     * screen made the engine subscribe the demo's camera).
     */
    fun subscribedVideoTracks(identity: String): Int =
        device.gateway.snapshot().participants.firstOrNull { it.identity == identity }
            ?.videoTracks?.count { it.subscribed } ?: 0

    /**
     * Closes the LiveKit room at once, under core and the engine, as a hang-up that lands
     * mid-negotiation does inside the SDK (DeviceCallTeardownTest, #1258).
     */
    internal fun disconnectRoomForTest() = device.gateway.disconnect()

    /** Makes the room reconnect from scratch (DeviceVoiceTest, #1426). */
    internal fun forceFullReconnectForTest() = checkNotNull(liveKit).forceFullReconnectForTest()

    /** Whether the gateway's LiveKit room was released (for the device tests). */
    internal val gatewayReleased: Boolean get() = checkNotNull(liveKit).released

    private val liveKit get() = device.gateway as? LiveKitRoomGateway

    /**
     * The session is published: what is still sending may now keep the app connected, and the ring
     * learns whether the app can show it.
     */
    internal fun published() {
        mainScope.launch {
            // As the app is now: it may have left or come back during the start.
            if (SemaphoreHost.inForeground) uploads.returned() else uploads.left()
            events.outgoing.collect { uploads.changed() }
        }
        scope.launch { onEachConnect(model.store.connection) { PushController.reconnected(device.app, this@ServerSession) } }
    }

    /**
     * Ends this server's part of the app; [AppHost]'s engine stays usable. In the app one session
     * lasts the process (only the device tests close one, through [AppHost.close]). [appClosing]:
     * the app goes with it, so the gateway's room is released after the disconnect. A call of this
     * server's is left by the engine before its core shuts down; another server's goes on.
     */
    internal fun close(appClosing: Boolean = false) {
        hooks.forEach { it.close() }
        uploads.close()
        telecom?.close()
        cues.close()
        events.close()
        scope.cancel()
        // Waits for the engine to leave this server's call, so before the room and the engine go.
        host.shutdown()
        if (appClosing) {
            device.releaseDevice()
            device.stopEngine()
        }
        device.remove(this)
    }

    companion object {
        /**
         * Starts a server's session over [files], on [device]'s engine and settings. Not yet one of
         * [AppHost.sessions]: the caller publishes it ([AppHost.add]), then calls [published].
         *
         * Call it off the main thread (see [SemaphoreHost.get]). A start that fails leaves nothing
         * behind: what it attached is undone, its core shut down, and the failure rethrown.
         */
        internal suspend fun open(device: AppHost, serverFiles: ServerFiles): ServerSession {
            val undo = mutableListOf<() -> Unit>()
            try {
                return assemble(device, serverFiles, undo)
            } catch (failed: Throwable) {
                undo.asReversed().forEach { step -> runCatching(step) }
                throw failed
            }
        }

        /** [open], adding to [undo] how to take back each thing as it is attached. */
        private suspend fun assemble(device: AppHost, serverFiles: ServerFiles, undo: MutableList<() -> Unit>): ServerSession {
            val app = device.app
            val engine = device.engine
            val gateway = device.gateway
            val liveKit = gateway as? LiveKitRoomGateway
            val audioOwnership = device.audioOwnership
            val voiceSettings = device.voiceSettings
            val callSounds = device.callSounds
            val connectivity = device.connectivity
            val modelScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
            val events = EventPipe()
            val started = start(
                MobileConfig(
                    dataDir = serverFiles.core.path,
                    userAgent = SemaphoreHost.userAgent(app),
                    deviceName = deviceName(app),
                    appVersion = SemaphoreHost.versionName(app),
                ),
                device.secrets,
                SystemClock,
                events,
                device.callSlot,
            )
            undo += { started.shutdown() }
            undo += { modelScope.cancel() }
            undo += { events.close() }
            val core = unfocusedCore(started)
            // The server's address: the model's once there is one (it is made below).
            var address: () -> String? = { started.lastServer() }
            val identity = ServerIdentity(app, core) { address() }
            val serverId = { identity.ref()?.id }
            val instance = { identity.pushInstance() }
            val soundboard = device.bindSoundboard { core.setSoundboardVolume(it.toUInt()) }
            undo += { soundboard.close() }
            val entrances = device.bindEntranceSounds { core.setEntranceSoundsOn(it) }
            undo += { entrances.close() }
            // Core turns this on when a call starts connecting and off when it ends; idle otherwise.
            core.setKeepAwake(KeepAwake(app))
            // This app shows the replay notice, so token requests say so (before any join).
            core.setShowsReplayNotice(true)
            val online = MutableStateFlow(connectivity == null || connectivity.activeNetwork != null)
            val files = FileOpener(app, core, online)
            // What an earlier process left: opened files, saves it cut off, progress notices. Not
            // while another server is running: its downloads are under way.
            if (device.sessions.isEmpty()) {
                runCatching { files.sweep() }
                runCatching { SaveTargets(app).deleteLeftovers() }
                runCatching { DownloadNotification.clear(app) }
            }
            val images = AttachmentLoader({ fileId, thumbnail -> core.file(fileId, thumbnail) }, modelScope, maxSide = { imageSide(app) })
            val viewerPictures = ViewerPictureLoader({ fileId -> core.file(fileId, false) }, modelScope, maxSide = { screenSide(app) })
            val saves = MediaSaves(
                modelScope,
                DownloadNotification.notices(app),
                inForeground = { SemaphoreHost.inForeground },
                startService = { UploadService.start(app) },
            ) { Toast.makeText(app, it, Toast.LENGTH_SHORT).show() }
            val fetchAvatar: suspend (String, Boolean) -> ByteArray = { fileId, thumbnail -> core.file(fileId, thumbnail) }
            val avatars = AvatarLoaders(
                small = AttachmentLoader(fetchAvatar, modelScope, maxSide = { avatarSide(app, Tokens.Avatar.Md) }, budgetBytes = smallAvatarCacheBytes(), cover = true),
                large = AttachmentLoader(fetchAvatar, modelScope, maxSide = { avatarSide(app, Tokens.Avatar.Xl) }, budgetBytes = largeAvatarCacheBytes(), cover = true),
            )
            // On the main thread, as the other lifecycle changes are, so none overtakes another.
            val mainScope = CoroutineScope(modelScope.coroutineContext + Dispatchers.Main.immediate)
            val uploads = UploadWatch(
                AndroidUploadHost(app, core, mainScope, serverId),
                mainScope,
                online = connectivity?.activeNetwork != null,
                away = !SemaphoreHost.inForeground,
                size = UploadNotification.size(app),
            )
            // The network back: pictures that failed while it was gone, and still on screen, try again.
            val network = device.watchNetwork { up ->
                core.networkChanged(if (up) NetworkState.AVAILABLE else NetworkState.UNAVAILABLE)
                online.value = up
                mainScope.launch { uploads.network(up) }
                if (up) {
                    images.retryFailed()
                    avatars.retryFailed()
                }
            }
            undo += { network?.close() }
            undo += { uploads.close() }
            // Pictures from other sites: only ever through the library's gate, off until core's rule
            // says otherwise for the account signed in (RemoteContent).
            val pictures = RemotePictureLoader({ url, kind -> started.thirdPartyImage(url, kind.ffi()) }, modelScope, maxSide = { imageSide(app) })
            val remoteContent = RemoteContent(
                core = CoreRemoteContent(core),
                switch = HostThirdPartySwitch(started, core),
                prefs = PrefsRemoteContent(app.getSharedPreferences(PrefsRemoteContent.FILE, Context.MODE_PRIVATE)),
                scope = modelScope,
                session = { core.session() },
                onOff = pictures::clear,
            )
            val voice = VoiceStore(
                core = AndroidVoiceCore(core),
                events = events.observed,
                scope = modelScope,
                platform = AndroidCallPlatform(app),
                outputs = VoiceOutputs.of(liveKit?.audioOutputs, audioOwnership, modelScope),
                audioOwnership = audioOwnership,
                voiceHost = VoiceHost(modelScope) { core.refreshVoicePresence() },
                inForeground = { SemaphoreHost.inForeground },
                watchLog = { AppLog.i("SemaphoreWatch", it) },
                mediaSettings = voiceSettings.settings,
                engineControls = engine,
                cameraAllowed = {
                    app.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
                },
                videoSurface = { sid ->
                    val snapshot = gateway.snapshot()
                    snapshot.localCamera?.takeIf { it.sid == sid }?.surface()
                        ?: snapshot.participants.firstNotNullOfOrNull { participant ->
                            participant.videoTracks.firstOrNull { it.sid == sid }?.surface()
                        }
                },
            )
            // The call's sound cues (#1183), as this phone's Call sounds setting allows.
            val cues = CallCues(
                events = events.observed,
                calling = calling(voice.call),
                scope = modelScope,
                settings = { callSounds.settings.value },
                player = SoundPoolCuePlayer(app),
                joined = { joined(voice.call.value) },
            )
            undo += { cues.close() }
            val preview = device.bindPreview(cues::preview)
            undo += { preview.close() }
            // DM rings through the phone's call system (#1008), when it registered; null keeps every ring
            // on the notification path it had before.
            val telecom = TelecomRuntime.platform?.takeIf { TelecomRuntime.registered }?.let { platform ->
                TelecomSession(platform, app, core, voice, modelScope, audioOwnership, serverId) {
                    app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
                }
            }
            undo += { telecom?.close() }
            val telecomFeed = telecom?.let {
                TelecomFeed(
                    send = { inputs ->
                        it.controller.update(inputs)
                        it.answering.refresh()
                    },
                    // Read live: Settings' switch counts from the next ring or call; one in Telecom goes on.
                    enabled = TelecomSwitch.feedEnabled(app),
                    answerable = it::answerable,
                    room = { voice.room.value },
                    // Of the room above: while a join moves us, the call model is still the last call's.
                    connected = { voice.call.value?.status == CallStatus.Connected && voice.currentRoom() == voice.room.value },
                    others = voice::othersInPublishedRoom,
                    dmName = voice::currentRoomName,
                    dmVideo = voice::currentRoomVideo,
                )
            }
            val incoming = IncomingCalls(
                read = { core.incomingCall() },
                events = events.observed,
                calls = voice.call,
                callRoom = { voice.currentRoom() },
                scope = modelScope,
                outputs = AndroidRingOutputs(app),
                expire = { core.expireIncomingCall() },
                foreground = SemaphoreHost.readable,
                telecom = telecomFeed,
                rooms = voice.room.takeIf { telecom != null },
                answered = { ring -> telecom?.answering?.answered(ring) == true },
                phoneOff = { PrefsPushStore(app).phoneOff },
                server = serverId,
            )
            telecom?.incomingCalls(incoming)
            // Cleared when a session really ends, not on the signed-out read a cold start makes.
            val notifications = SessionNotifications(
                AndroidNotifier(app, server = serverId),
                PrefsNotificationOwner(app, serverId),
            )
            val recentEmoji = RecentEmoji(PrefsRecentEmoji(app)) { (core.session() as? SessionState.SignedIn)?.me?.id }
            val store = CoreStore(core, modelScope, events.events, notifier = notifications.forStore,
                onPlaySound = { on -> instance()?.let { PrefsPushStore(app, it).playSound = on } }, onRefreshed = remoteContent::refresh, recentEmoji = recentEmoji,
                phoneNotifications = { !PrefsPushStore(app).phoneOff },
                // In the small window a friend request can only be a notification.
                inForeground = { SemaphoreHost.readable },
                assets = AssetPlatform(previewer = { AndroidSoundPreviewer(app) }, decode = ::decodeEmojiPicture, durationMs = ::audioDurationMs,
                    entrancePreviewer = { AndroidSoundPreviewer(app, volume = { device.voiceSettings.settings.value.soundboardVolume / 100f }) }),
                sends = { count ->
                    val over = uploads.composing(count)
                    // Ends off the main thread; the watch is told on it, as for everything else.
                    return@CoreStore { failed -> mainScope.launch { over(failed) } }
                },
                intake = contentIntake(app),
            ) {
                mainScope.launch { uploads.sessionEnded() }
                remoteContent.sessionEnded()
                pictures.clear()
                images.clear()
                viewerPictures.clear()
                saves.cancelAll()
                avatars.clear()
                // This also runs for the signed-out read before a restore: partial files stay
                // until a real sign-out (below).
                runCatching { files.clearOpened() }
                // Signed out: there is nothing to stay connected for. A tap is not dropped here: this
                // runs once for the signed-out read every start makes before its restore, which is
                // when the tap that started the app is still pending. AppModel.openLink decides (a tap
                // belongs to a restore, and a restore that comes back signed out drops it).
                instance()?.let { ConnectionDemand.release(app, it) }
                voice.sessionEnded()
                telecom?.signOut()
                // The engine outlives the account: its per-user volumes were this account's.
                engine.sessionEnded()
            }
            val model = AppModel(
                core = core,
                store = store,
                scope = modelScope,
                lastCommunity = device.lastCommunity,
                lastServer = started.lastServer(),
                dataDir = serverFiles.core.path,
                networks = connectivity?.let(::connectivityWatch) ?: NetworkWatch.None,
                onSignedIn = { server ->
                    // While the session can say which server it is on: its sign-out asks too.
                    identity.ref()
                    // First: another account's notifications go before this one's are posted.
                    val another = (core.session() as? uniffi.semaphore.SessionState.SignedIn)?.let { notifications.signedIn(server, it.me.id) }
                    // A photo the other account was taking when its process ended.
                    if (another == true) {
                        ShareCopier.sweep(captureDir(app))
                        runCatching { files.clear() }
                        DownloadNotification.forget(app)
                    }
                    PushController.refresh(app)
                },
                onSignedOut = {
                    instance()?.let { PushController.sessionEnded(app, it) }
                    notifications.sessionEnded()
                    runCatching { files.clear() }
                    DownloadNotification.forget(app)
                    // A share waiting for its conversation, every shared copy and camera capture, was this account's.
                    ShareStore.get(app).dropAll()
                    // The instance admin pages, their forms and the settings base were this account's.
                    store.instanceAdmin.reset()
                },
                onRestoredSignedOut = restoredSignedOut(
                    endPush = { instance()?.let { PushController.sessionEnded(app, it) } },
                    withdrawRing = { IncomingCallNotification.withdraw(app, it, serverId()) },
                    notifications,
                    server = serverId,
                    // A killed process's camera capture was that session's.
                    dropCaptures = { ShareCopier.sweep(captureDir(app)) },
                ),
                voice = voice,
                voiceSettings = voiceSettings,
                callSounds = callSounds,
                ringing = incoming.ring,
                remoteContent = remoteContent,
                pictures = pictures,
                recents = FileRecentConversations(serverFiles.recentConversations),
                inForeground = { SemaphoreHost.inForeground },
                actionRunning = { SemaphoreHost.actionRunning },
                serverId = serverId,
                legacyServer = { Servers.isLegacy(app, serverId()) },
            )
            address = { model.server ?: started.lastServer() }

            val accountNotices = AccountNoticeStore(store.notices, store.session, modelScope) {
                core.sessionStorage() == SessionStorage.UNAVAILABLE
            }
            val session = ServerSession(device, started, model, modelScope, events, mainScope, listOfNotNull(network, soundboard, entrances, preview), images, avatars, files, saves, voice, incoming, viewerPictures, cues, telecom, identity, uploads, accountNotices)
            telecom?.started(model)
            return session
        }

        /** Pixels on the longer side of the largest image box (320 dp) on this screen. */
        private fun imageSide(app: Context): Int = (320 * app.resources.displayMetrics.density).toInt().coerceAtLeast(320)

        /** The screen's longer side in pixels: the viewer decodes a picture no bigger. */
        private fun screenSide(app: Context): Int =
            app.resources.displayMetrics.let { maxOf(it.widthPixels, it.heightPixels) }.coerceAtLeast(320)

        /** An avatar bucket's largest size, [side], in pixels on this screen: its avatars are decoded no bigger. */
        private fun avatarSide(app: Context, side: androidx.compose.ui.unit.Dp): Int =
            (side.value * app.resources.displayMetrics.density).toInt().coerceAtLeast(side.value.toInt())

        private object SystemClock : WallClock {
            override fun nowMs(): ULong = System.currentTimeMillis().toULong()
        }

        /** [NetworkWatch] over the system's default-network callback: all the platform the model needs. */
        private fun connectivityWatch(connectivity: ConnectivityManager) = NetworkWatch { onAvailable ->
            val networks = NewNetworks(connectivity.activeNetwork)
            val callback = object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    if (!networks.cameUp(network)) return
                    AppLog.d(TAG, "network available")
                    onAvailable()
                }

                override fun onLost(network: Network) {
                    AppLog.d(TAG, "network lost")
                }
            }
            connectivity.registerDefaultNetworkCallback(callback)
            AutoCloseable { runCatching { connectivity.unregisterNetworkCallback(callback) } }
        }

        /** The name the user gave the device, else its model. semaphore-mobile makes it header-safe. */
        private fun deviceName(app: Context): String =
            Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME)
                ?.takeIf { it.isNotBlank() }
                ?: Build.MODEL
    }
}

/**
 * Which listed server a session is: the one core's session is on, and after a sign-out still the
 * one it was on. Before any session, the one at [remembered] (a tap that started the process asks
 * before the restore has run).
 */
internal class ServerIdentity(
    private val app: Context,
    private val core: SemaphoreCore,
    private val remembered: () -> String?,
) {
    @Volatile
    private var signedIn: ServerRef? = null

    fun ref(): ServerRef? {
        // Only the session's own address is ever listed: a remembered or typed one is only looked up.
        if (core.session() is SessionState.SignedIn) {
            core.serverInfo()?.url?.let { url ->
                (Servers.find(app, url) ?: Servers.signedInAt(app, url))?.let { signedIn = it; return it }
            }
        }
        return signedIn ?: remembered()?.let { Servers.find(app, it) }
    }

    /** The default registration only when the phone lists no server at all. */
    fun pushInstance(): String? = ref()?.instance ?: INSTANCE_DEFAULT.takeIf { Servers.all(app).isEmpty() }
}

/** [UploadWatch]'s way to the app. */
private class AndroidUploadHost(
    private val app: Context,
    private val core: SemaphoreCore,
    private val scope: CoroutineScope,
    private val server: () -> String?,
) : UploadHost {
    override fun outgoing() = core.outgoing()

    override fun sending(on: Boolean) = SemaphoreHost.sending(this, on)

    override fun startService() = UploadService.start(app)

    override fun alert(notice: UploadNotice?) {
        val manager = app.getSystemService(NotificationManager::class.java)
        val id = server()
        // The legacy server's has no tag, as before; another's is its own.
        val tag = id.takeUnless { Servers.isLegacy(app, id) }
        if (notice == null) {
            manager.cancel(tag, UploadNotification.ALERT_ID)
        } else {
            AndroidNotifier.createChannels(app)
            val named = notice.copy(tap = notice.tap?.copy(server = id))
            manager.notify(tag, UploadNotification.ALERT_ID, UploadNotification.build(app, named))
        }
    }

    override fun cancelUploads(uploadIds: List<ULong>) {
        scope.launch {
            runCatching { core.cancelUploads(uploadIds) }
                .onFailure { AppLog.w(TAG, "cancel failed: ${it.javaClass.simpleName}") }
        }
    }
}
