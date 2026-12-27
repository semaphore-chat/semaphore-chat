// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import app.semaphorechat.android.screens.CallSoundRow
import app.semaphorechat.android.voice.CallAudioOwnership
import app.semaphorechat.android.voice.LiveKitMediaEngine
import app.semaphorechat.android.voice.LiveKitRoomGateway
import app.semaphorechat.android.voice.MediaEngineCore
import app.semaphorechat.android.voice.RoomGateway
import app.semaphorechat.android.voice.SlotMediaCore
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import uniffi.semaphore.MediaReport
import uniffi.semaphore.SemaphoreCallSlot
import uniffi.semaphore_mobile.SecretStore

private const val TAG = "SemaphoreHost"

/** Where one server's session keeps what is its own. */
internal class ServerFiles(
    /** semaphore-mobile's data directory: the remembered server and the server list. */
    val core: File,
    /** The share picker's Recent. */
    val recentConversations: File,
)

/**
 * What the phone has once, whatever the server: the media engine and its room, the call slot's
 * reports, the settings of the phone, the network, and the sessions on top of them. It outlives
 * every [ServerSession]. The app's lifecycle and what waits for a session are [SemaphoreHost]'s,
 * which makes one of these for the process.
 */
internal class AppHost(
    val app: Context,
    /** By server address, so one store serves every session. */
    val secrets: SecretStore = appSecrets(app),
    val audioOwnership: CallAudioOwnership = CallAudioOwnership(),
    /** The room behind every call: LiveKit's, or a test's. */
    val gateway: RoomGateway = LiveKitRoomGateway(app, audioOwnership),
    /** Gives the room up, for good. */
    val releaseDevice: () -> Unit = { (gateway as? LiveKitRoomGateway)?.release() },
) {
    /** The engine's scope: it outlives the sessions. */
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val mediaCore = LateMediaCore()

    val engine = LiveKitMediaEngine(gateway, mediaCore, scope)

    /**
     * The app's one call, over the engine: every session's core is started on it, so the engine
     * reports to one place and its call numbers go on rising from one session to the next.
     */
    val callSlot = SemaphoreCallSlot(engine).also { mediaCore.slot = SlotMediaCore(it) }

    private val liveKit = gateway as? LiveKitRoomGateway

    /** A device preference: read before a core starts, so its first call already has it. */
    val voiceSettings = VoiceSettingsStore(PrefsVoiceSettingsStorage(app), engine::setMediaSettings, { liveKit?.micState() })

    /** This phone's Call sounds setting. */
    val callSounds = CallSoundsStore(PrefsCallSoundsStorage(app))

    val connectivity: ConnectivityManager? = app.getSystemService(ConnectivityManager::class.java)

    /** One file with a line per server, so one writer. */
    val lastCommunity: LastCommunity = FileLastCommunity(File(app.noBackupFilesDir, "last-community"))

    /** The files of the server this install has always had. */
    // noBackupFilesDir: neither the remembered server nor the sealed secrets go into backups.
    val firstServerFiles: ServerFiles
        get() = ServerFiles(File(app.noBackupFilesDir, "core"), File(app.filesDir, "recent-conversations"))

    /** The servers running, the one on screen first. */
    @Volatile
    var sessions: List<ServerSession> = emptyList()
        private set

    private val soundboards = mutableListOf<(Int) -> Unit>()

    private val entrances = mutableListOf<(Boolean) -> Unit>()

    private val previews = mutableListOf<(CallSoundRow) -> Boolean>()

    private val networkListeners = java.util.concurrent.CopyOnWriteArrayList<(Boolean) -> Unit>()

    private var networkCallback: ConnectivityManager.NetworkCallback? = null

    /** What the system last said of the network, for a session that joins later. */
    @Volatile
    private var networkUp: Boolean? = null

    init {
        voiceSettings.bindSoundboard { percent -> synchronized(soundboards) { soundboards.toList() }.forEach { it(percent) } }
        voiceSettings.bindEntranceSounds { on -> synchronized(entrances) { entrances.toList() }.forEach { it(on) } }
    }

    fun add(session: ServerSession) = synchronized(this) { sessions = sessions + session }

    fun remove(session: ServerSession) = synchronized(this) { sessions = sessions - session }

    /** [apply] gets the soundboard volume now and after every change, until closed. */
    fun bindSoundboard(apply: (Int) -> Unit): AutoCloseable {
        synchronized(soundboards) { soundboards += apply }
        apply(voiceSettings.settings.value.soundboardVolume)
        return AutoCloseable { synchronized(soundboards) { soundboards -= apply } }
    }

    /** [apply] gets "Play entrance sounds" now and after every change, until closed. */
    fun bindEntranceSounds(apply: (Boolean) -> Unit): AutoCloseable {
        synchronized(entrances) { entrances += apply }
        apply(voiceSettings.settings.value.entranceSounds)
        return AutoCloseable { synchronized(entrances) { entrances -= apply } }
    }

    /** [preview] plays the Call sounds settings' rows until closed; the newest one does. */
    fun bindPreview(preview: (CallSoundRow) -> Boolean): AutoCloseable = synchronized(previews) {
        previews += preview
        callSounds.preview = preview
        AutoCloseable {
            synchronized(previews) {
                previews -= preview
                callSounds.preview = previews.lastOrNull() ?: { true }
            }
        }
    }

    /**
     * [listener] hears the default network coming and going, until closed. The system is asked
     * while anyone listens.
     */
    fun watchNetwork(listener: (up: Boolean) -> Unit): AutoCloseable? = synchronized(networkListeners) {
        val connectivity = connectivity ?: return null
        networkListeners += listener
        if (networkCallback == null) {
            // Added first, so it hears what the system says at once; a refusal leaves nothing.
            networkCallback = try {
                register(connectivity)
            } catch (refused: Exception) {
                networkListeners -= listener
                throw refused
            }
        } else {
            networkUp?.let(listener)
        }
        AutoCloseable {
            synchronized(networkListeners) {
                networkListeners -= listener
                if (networkListeners.isEmpty()) {
                    networkCallback?.let { runCatching { connectivity.unregisterNetworkCallback(it) } }
                    networkCallback = null
                    networkUp = null
                }
            }
        }
    }

    private fun register(connectivity: ConnectivityManager): ConnectivityManager.NetworkCallback {
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                AppLog.d(TAG, "network available")
                networkUp = true
                networkListeners.forEach { it(true) }
            }

            override fun onLost(network: Network) {
                AppLog.d(TAG, "network lost")
                networkUp = false
                networkListeners.forEach { it(false) }
            }
        }
        connectivity.registerDefaultNetworkCallback(callback)
        return callback
    }

    /** The engine's work ends: only with the app ([close]). */
    fun stopEngine() = scope.cancel()

    /**
     * Closes every session and the engine under them. Only the device tests do: in the app this
     * lasts the process.
     */
    fun close() {
        val running = sessions
        running.forEachIndexed { index, session -> session.close(appClosing = index == running.lastIndex) }
        if (running.isEmpty()) {
            releaseDevice()
            stopEngine()
        }
    }
}

/** The app's secret stores: `e2ee:` entries under `e2ee-secrets`, every other entry under `secrets`. */
internal fun appSecrets(
    context: Context,
    key: SealingKey = AndroidSealingKey,
    files: SecretFiles = AndroidSecretFiles,
): SecretStore = RoutedSecretStore(
    StrictSecretStore(File(context.noBackupFilesDir, "e2ee-secrets"), key, files),
    KeystoreSecretStore(File(context.noBackupFilesDir, "secrets"), key, files),
)

/**
 * The call slot's media hooks for [LiveKitMediaEngine]: the slot is made over the engine, so the
 * engine can only get them afterwards.
 */
private class LateMediaCore : MediaEngineCore {
    @Volatile
    var slot: MediaEngineCore? = null

    override fun ingestMediaReport(call: ULong, report: MediaReport) {
        slot?.ingestMediaReport(call, report)
    }

    override suspend fun voiceToken(call: ULong): String =
        checkNotNull(slot) { "the app is starting" }.voiceToken(call)

    override fun roomCloseEndsCall(call: ULong): Boolean = slot?.roomCloseEndsCall(call) == true
}
