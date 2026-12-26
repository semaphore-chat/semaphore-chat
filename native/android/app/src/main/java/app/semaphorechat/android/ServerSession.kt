// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.net.ConnectivityManager
import app.semaphorechat.android.telecom.TelecomSession
import app.semaphorechat.android.voice.LiveKitRoomGateway
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancel
import uniffi.semaphore_mobile.MobileHost

/** A started core and what the app keeps over it. */
class ServerSession(
    val host: MobileHost,
    val model: AppModel,
    val scope: CoroutineScope,
    private val events: EventPipe,
    private val network: ConnectivityManager.NetworkCallback?,
    private val connectivity: ConnectivityManager?,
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
    private val gateway: LiveKitRoomGateway,
    /** The DM call ringing, and where it shows (the in-app prompt or the call notification). */
    val incoming: IncomingCalls,
    /** The image viewer's pictures at screen size, through core's `file`. */
    val viewerPictures: ViewerPictureLoader,
    /** The call's sound cues (#1183). */
    private val cues: CallCues,
    /** Telecom for DM rings, or null where it is off. */
    private val telecom: TelecomSession? = null,
    /** What is still sending, and what that keeps running (#1622). */
    val uploads: UploadWatch,
    /** Sign-ins on other devices and a session that won't be kept, collected from the start. */
    val accountNotices: AccountNoticeStore? = null,
) {
    /**
     * How many remote audio tracks of [identity] the room has subscribed (the engine's own
     * view: the device test asserts a call hears the other participant).
     */
    fun subscribedAudioTracks(identity: String): Int =
        gateway.snapshot().participants.firstOrNull { it.identity == identity }?.audioTracks?.size ?: 0

    /**
     * How many of [identity]'s video tracks the engine asks the server for (the SDK's
     * `isDesired`). Stop watching sets it false and tells the server at once; the SDK keeps
     * the track object on the publication until the server renegotiates, so
     * [subscribedVideoTracks] can lag behind it.
     */
    fun desiredVideoTracks(identity: String): Int =
        gateway.snapshot().participants.firstOrNull { it.identity == identity }
            ?.publications?.count { it.video && it.desired } ?: 0

    /**
     * How many of [identity]'s video tracks are subscribed (the device test asserts a tile on
     * screen made the engine subscribe the demo's camera).
     */
    fun subscribedVideoTracks(identity: String): Int =
        gateway.snapshot().participants.firstOrNull { it.identity == identity }
            ?.videoTracks?.count { it.subscribed } ?: 0

    /**
     * Closes the LiveKit room at once, under core and the engine, as a hang-up that lands
     * mid-negotiation does inside the SDK (DeviceCallTeardownTest, #1258).
     */
    internal fun disconnectRoomForTest() = gateway.disconnect()

    /** Makes the room reconnect from scratch (DeviceVoiceTest, #1426). */
    internal fun forceFullReconnectForTest() = gateway.forceFullReconnectForTest()

    /** Whether the gateway's LiveKit room was released (for the device tests). */
    internal val gatewayReleased: Boolean get() = gateway.released

    /**
     * Only the device tests close a session ([shutdownForTest]); in the app one session lasts
     * the process, and signing out keeps it. Releases the gateway's room after the disconnect.
     */
    internal fun close() {
        network?.let { runCatching { connectivity?.unregisterNetworkCallback(it) } }
        runCatching { gateway.disconnect() }
        uploads.close()
        telecom?.close()
        gateway.release()
        cues.close()
        events.close()
        scope.cancel()
        host.shutdown()
    }
}
