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
    val secrets: SecretStore = KeystoreSecretStore(File(app.noBackupFilesDir, "secrets")),
    val audioOwnership: CallAudioOwnership = CallAudioOwnership(),
    /** The room behind every call: LiveKit's, or a test's. */
    val gateway: RoomGateway = LiveKitRoomGateway(app, audioOwnership),
    /** Gives the room up, for good. */
    val releaseDevice: () -> Unit = { (gateway as? LiveKitRoomGateway)?.release() },
) {
    /** The engine's scope: it outlives the sessions. */
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val mediaCore = PendingMediaCore()

    val engine = LiveKitMediaEngine(gateway, mediaCore, scope)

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

    /** Each session's slot, in the order attached. */
    private val slots = mutableListOf<SemaphoreCallSlot>()

    private val soundboards = mutableListOf<(Int) -> Unit>()

    private val previews = mutableListOf<(CallSoundRow) -> Boolean>()

    private val networkListeners = java.util.concurrent.CopyOnWriteArrayList<(Boolean) -> Unit>()

    private var networkCallback: ConnectivityManager.NetworkCallback? = null

    /** What the system last said of the network, for a session that joins later. */
    @Volatile
    private var networkUp: Boolean? = null

    init {
        voiceSettings.bindSoundboard { percent -> synchronized(soundboards) { soundboards.toList() }.forEach { it(percent) } }
    }

    fun add(session: ServerSession) = synchronized(this) { sessions = sessions + session }

    fun remove(session: ServerSession, slot: SemaphoreCallSlot?) {
        synchronized(this) { sessions = sessions - session }
        detachSlot(slot)
    }

    /**
     * The engine reports to one call slot and asks it for tokens. `start` builds a slot per core,
     * so the first one attached is used until its session closes. A second server's calls need
     * `start` to take the app's slot.
     */
    fun attachSlot(slot: SemaphoreCallSlot?) = synchronized(slots) {
        if (slot != null) slots += slot
        mediaCore.slot = slots.firstOrNull()
    }

    private fun detachSlot(slot: SemaphoreCallSlot?) = synchronized(slots) {
        slots.remove(slot)
        mediaCore.slot = slots.firstOrNull()
    }

    /** [apply] gets the soundboard volume now and after every change, until closed. */
    fun bindSoundboard(apply: (Int) -> Unit): AutoCloseable {
        synchronized(soundboards) { soundboards += apply }
        apply(voiceSettings.settings.value.soundboardVolume)
        return AutoCloseable { synchronized(soundboards) { soundboards -= apply } }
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
            networkCallback = register(connectivity)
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

/**
 * The call slot's media hooks for [LiveKitMediaEngine] until `start` has returned the slot: the
 * engine is built first, since core takes it at start.
 */
private class PendingMediaCore : MediaEngineCore {
    @Volatile
    var slot: SemaphoreCallSlot? = null

    override fun ingestMediaReport(call: ULong, report: MediaReport) {
        slot?.ingestMediaReport(call, report)
    }

    override suspend fun voiceToken(call: ULong): String =
        checkNotNull(slot) { "core is starting" }.voiceToken(call)

    override fun roomCloseEndsCall(call: ULong): Boolean = slot?.roomCloseEndsCall(call) == true
}
