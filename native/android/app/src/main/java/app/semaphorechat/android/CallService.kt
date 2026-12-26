// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Notification
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.ServiceCompat
import app.semaphorechat.android.telecom.TelecomRuntime
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.semaphore.LocalShare
import uniffi.semaphore.SemaphoreCore

/**
 * What the call's controls ask core to do: leave the room, or turn the mic off and on. Core in the
 * app, a fake in [CallServiceRobolectricTest].
 */
interface CallControls {
    suspend fun leave()

    /**
     * Toggles core's mute and returns the state core holds afterwards, or null when there is no
     * core to ask. Core is the truth: a server refusal (an unmute that keeps the mic muted) or a
     * mute made in the app shows in its answer, not in a local guess.
     */
    suspend fun toggleMute(): Boolean?

    /**
     * Sets the camera and returns whether core has it on afterwards, or null when there is no
     * core to ask. The notification's "Turn off camera", and the service's answer to a system
     * that refused the camera foreground type.
     */
    suspend fun setCamera(on: Boolean): Boolean?

    /** Resumes the held DM call (the notification's Resume, or Mute while held). */
    suspend fun resumeHeld()
}

/** [CallControls] over the generated [SemaphoreCore]; [resume] over the session's voice store. */
class CoreCallControls(
    private val core: () -> SemaphoreCore?,
    private val resume: () -> Unit = {},
    /** The session's store leaves, giving up a join on its way; false when there is none. */
    private val leaveStore: suspend () -> Boolean = { false },
) : CallControls {
    override suspend fun leave() {
        if (leaveStore()) return
        core()?.let { runCatching { it.leaveVoice() } }
    }

    override suspend fun toggleMute(): Boolean? {
        val core = core() ?: return null
        val muted = runCatching { core.voice().muted }.getOrNull() ?: return null
        // The notification's button is a person's press.
        runCatching { core.pressMute(!muted) }
        return runCatching { core.voice().muted }.getOrNull()
    }

    override suspend fun setCamera(on: Boolean): Boolean? {
        val core = core() ?: return null
        runCatching { core.setCamera(on) }
        return runCatching { core.voice().local.camera == LocalShare.On }.getOrNull()
    }

    override suspend fun resumeHeld() {
        resume()
    }
}

/**
 * Keeps a call alive while the app is not on screen: a foreground service of its own, with a
 * different lifetime and start rule from [ConnectionService]. Started for a call with the room's
 * name and whether the mic is allowed; the microphone foreground type is used only then, so a
 * listen-only join (or a denied `RECORD_AUDIO`) is `mediaPlayback` alone.
 *
 * Its notification's Leave action leaves the call and stops it; its Mute/Unmute action toggles
 * core's mute, and "Turn off camera" (while the camera is on) turns the camera off. The app stops it with [ACTION_STOP] when the call is over elsewhere. While it
 * runs, [SemaphoreHost.inCall] leaves core connected when the app goes to the background.
 *
 * A foreground service may run without `POST_NOTIFICATIONS` (its notification is not shown, but
 * the service exists), so this never refuses to start for the permission, unlike
 * [ConnectionService]. `START_NOT_STICKY`: a process the system ends stays ended.
 */
open class CallService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private lateinit var controls: CallControls
    private var room = ""
    private var micAllowed = true
    private var muted = false
    private var cameraOn = false

    /** The foreground type the service holds now has the camera in it. */
    private var cameraTypeHeld = false

    /** Telecom tracks the call now (the controller's tracked set is non-empty). */
    private var tracked = false

    /** The `phoneCall` foreground type was taken: only while Telecom tracks the call. */
    private var phoneCall = false

    private var telecomWatch: Job? = null

    /** Telecom holds the call on hold: the notification says "On hold" with Resume. */
    private var onHold = false

    /** The command delivered last, for [end]. */
    private var lastStartId = 0

    /** Stopped, but a later command was on its way (see [end]). */
    private var ending = false

    /** How many calls this service was started for, so a slow Leave ends only its own. */
    private var calls = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        controls = controlsForTest ?: CoreCallControls(
            core = { SemaphoreHost.callServer()?.host?.core() },
            resume = { SemaphoreHost.callServer()?.voice?.resumeHeld() },
            leaveStore = { SemaphoreHost.callServer()?.voice?.let { it.leaveAndWait(); true } ?: false },
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        if (ending && intent?.action != null) {
            // For the call that is over: nothing to do but end.
            end()
            return START_NOT_STICKY
        }
        // A late tap on a notification of a service that has stopped: nothing left to act on, and
        // this instance, made for the tap, must not stay.
        if (!running && intent?.action in TAP_ACTIONS) {
            end()
            return START_NOT_STICKY
        }
        when (intent?.action) {
            ACTION_LEAVE -> {
                AppLog.i(TAG, "leave asked")
                AppLog.d(TAG, "call service stop reason=leave")
                // The service stays foreground until core has left, at most [LEAVE_TIMEOUT_MS]:
                // leaving may take a moment, and the process must outlive the call for it.
                val call = calls
                scope.launch {
                    withTimeoutOrNull(LEAVE_TIMEOUT_MS) { controls.leave() }
                    // Another call may have started meanwhile: the service is that call's now.
                    if (call == calls) stop()
                }
                return START_NOT_STICKY
            }
            ACTION_TOGGLE_MUTE -> {
                if (onHold) {
                    // A held call's Mute is Resume too: never toggle the mic out from under a hold.
                    scope.launch { controls.resumeHeld() }
                } else if (micAllowed) {
                    scope.launch {
                        controls.toggleMute()?.let { state ->
                            muted = state
                            refreshNotification()
                        }
                    }
                }
                return START_NOT_STICKY
            }
            ACTION_RESUME -> {
                scope.launch { controls.resumeHeld() }
                return START_NOT_STICKY
            }
            ACTION_CAMERA_OFF -> {
                if (cameraOn) {
                    scope.launch {
                        // Core is the truth: the service follows what it holds, not a local guess.
                        controls.setCamera(false)?.let { state ->
                            if (state != cameraOn) {
                                cameraOn = state
                                if (running) refreshForeground() else refreshNotification()
                            }
                        }
                    }
                }
                return START_NOT_STICKY
            }
            ACTION_UPDATE -> {
                muted = intent?.getBooleanExtra(EXTRA_MUTED, muted) ?: muted
                cameraOn = intent?.getBooleanExtra(EXTRA_CAMERA, cameraOn) ?: cameraOn
                onHold = intent?.getBooleanExtra(EXTRA_ON_HOLD, onHold) ?: onHold
                // Changing the camera type is another startForeground with the same notification.
                if (running) refreshForeground() else refreshNotification()
                return START_NOT_STICKY
            }
            ACTION_STOP -> {
                AppLog.i(TAG, "stop asked")
                AppLog.d(TAG, "call service stop reason=stop")
                stop()
                return START_NOT_STICKY
            }
        }
        ending = false
        calls++
        room = intent?.getStringExtra(EXTRA_ROOM).orEmpty()
        micAllowed = intent?.getBooleanExtra(EXTRA_MIC_ALLOWED, true) ?: true
        muted = intent?.getBooleanExtra(EXTRA_MUTED, false) ?: false
        cameraOn = intent?.getBooleanExtra(EXTRA_CAMERA, false) ?: false
        onHold = intent?.getBooleanExtra(EXTRA_ON_HOLD, false) ?: false
        tracked = TelecomRuntime.tracksCall()
        phoneCall = tracked
        val askedForMic = micAllowed
        AndroidNotifier.createChannels(this)
        val entered = enterForeground()
        // Set once, with the answer: no moment reads "given" before Android has said so.
        downgraded.value = askedForMic && !micAllowed
        answers.value += 1
        if (!entered) {
            AppLog.d(TAG, "call service stop reason=foreground_refused")
            startAnswered()
            end()
            refusals.value += 1
            return START_NOT_STICKY
        }
        running = true
        startAnswered()
        SemaphoreHost.inCall(true)
        watchTelecom()
        AppLog.i(TAG, "running (mic ${if (micAllowed) "on" else "listen-only"})")
        AppLog.d(TAG, "call service started mic=$micAllowed camera=$cameraOn")
        return START_NOT_STICKY
    }

    /**
     * Enters the foreground with the type the call has. The system doesn't say which type it
     * refused, so with the camera on, each is tried without the other: without the camera (see
     * [dropCamera]), then without the mic, which keeps the camera. If it still refuses, the call
     * falls back to media playback alone and records the downgrade. False only when even that
     * fails: no foreground.
     */
    private fun enterForeground(): Boolean {
        val failed = refusal() ?: return true
        if (phoneCall) {
            // Telecom no longer tracks the call (or the system refuses the type): the types it had before.
            phoneCall = false
            AppLog.w(TAG, "phoneCall foreground type refused (${failed.javaClass.simpleName}); without it")
            return enterForeground()
        }
        if (cameraOn) {
            if (tryTypes(mic = micAllowed, camera = false)) {
                dropCamera(failed)
                return true
            }
            if (micAllowed && tryTypes(mic = false, camera = true)) {
                AppLog.w(TAG, "mic foreground type refused (${failed.javaClass.simpleName}); listen-only")
                return true
            }
            dropCamera(failed)
        }
        return enterListenOnly(failed)
    }

    /** Asks for the foreground with the types as they are: what refused it, or null. */
    private fun refusal(): RuntimeException? = try {
        startForegroundCompat(NOTIFICATION_ID, notification(), foregroundType(micAllowed, cameraOn, phoneCall = phoneCall))
        cameraTypeHeld = cameraOn
        null
    } catch (failed: RuntimeException) {
        failed
    }

    /** [refusal] with [mic] and [camera], which stay only if the system took them. */
    private fun tryTypes(mic: Boolean, camera: Boolean): Boolean {
        val hadMic = micAllowed
        val hadCamera = cameraOn
        micAllowed = mic
        cameraOn = camera
        if (refusal() == null) return true
        micAllowed = hadMic
        cameraOn = hadCamera
        return false
    }

    private fun enterListenOnly(failed: RuntimeException): Boolean {
        if (!micAllowed) {
            AppLog.w(TAG, "not starting: ${failed.javaClass.simpleName}")
            return false
        }
        micAllowed = false
        AppLog.w(TAG, "mic foreground type refused (${failed.javaClass.simpleName}); listen-only")
        // The camera and the phoneCall type are gone by now: media playback alone.
        val failedAgain = refusal() ?: return true
        AppLog.w(TAG, "not starting: ${failedAgain.javaClass.simpleName}")
        return false
    }

    /**
     * The system refused the camera type: the call is not allowed to hold the camera. Turns the
     * camera off through core, so the camera, the button and the service agree, instead of
     * leaving a camera that publishes under a service that may not use it.
     */
    private fun dropCamera(failed: RuntimeException) {
        cameraOn = false
        AppLog.w(TAG, "camera foreground type refused (${failed.javaClass.simpleName}); turning the camera off")
        scope.launch { controls.setCamera(false) }
    }

    /**
     * Re-enters the foreground with the type the call has now, after the camera changed. A refused
     * camera type turns the camera off and keeps the call up with the type it had; Android only
     * lets the type change through another `startForeground`. A camera the service already holds
     * stays on when the call is refused without it too: the camera isn't what was refused.
     */
    private fun refreshForeground() {
        val failed = refusal() ?: return
        if (phoneCall) {
            // Telecom stopped tracking the call (or the system refuses the type): the types it had before.
            phoneCall = false
            AppLog.w(TAG, "phoneCall foreground type refused (${failed.javaClass.simpleName}); without it")
            refreshForeground()
            return
        }
        if (cameraOn && (tryTypes(mic = micAllowed, camera = false) || !cameraTypeHeld)) {
            dropCamera(failed)
        } else {
            AppLog.w(TAG, "foreground type not changed: ${failed.javaClass.simpleName}")
            // Its words and buttons still follow the call.
            refreshNotification()
        }
    }

    /** Follows the controller's tracked calls: add or drop the `phoneCall` type as Telecom starts or stops tracking. */
    private fun watchTelecom() {
        // Another start while running (a move to another room) follows on from here.
        telecomWatch?.cancel()
        val controller = TelecomRuntime.controller ?: return
        telecomWatch = scope.launch {
            controller.tracked.collect { dms ->
                val next = dms.isNotEmpty()
                if (next == tracked) return@collect
                tracked = next
                phoneCall = next
                if (running) refreshForeground()
            }
        }
    }

    /** `ServiceCompat.startForeground`, overridable so a test can refuse the first (mic) call. */
    internal open fun startForegroundCompat(id: Int, notification: Notification, type: Int) {
        ServiceCompat.startForeground(this, id, notification, type)
        AppLog.d(TAG, "call foreground type set type=$type")
        AppLog.d(TAG, "notification posted channel=${NotifyChannels.CALLS} id=$id")
    }

    private fun notification() = CallNotification.build(
        this,
        room,
        micAllowed,
        muted,
        cameraOn,
        onHold = onHold,
        replayNote = replayNote,
    )

    private fun refreshNotification() {
        runCatching {
            getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification())
        }
    }

    private fun stop() {
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        AppLog.d(TAG, "notification cancelled channel=${NotifyChannels.CALLS} id=$NOTIFICATION_ID")
        running = false
        cameraTypeHeld = false
        downgraded.value = false
        end()
    }

    /**
     * Ends the service, unless a later command is on its way: that may be a start, which would go
     * down with it. The start then takes over, and any other command ends the service in its turn.
     */
    private fun end() {
        ending = !stopSelfLatest(lastStartId)
    }

    /** `stopSelfResult`, overridable so a test can have a later command on its way. */
    internal open fun stopSelfLatest(startId: Int): Boolean = stopSelfResult(startId)

    override fun onDestroy() {
        running = false
        downgraded.value = false
        scope.cancel()
        SemaphoreHost.inCall(false)
        AppLog.i(TAG, "stopped")
        AppLog.d(TAG, "call service stopped")
        super.onDestroy()
    }

    companion object {
        private const val TAG = "SemaphoreCall"
        const val NOTIFICATION_ID = 0x5e3b

        /** How long Leave waits for core before the service stops anyway. */
        private const val LEAVE_TIMEOUT_MS = 3_000L

        const val ACTION_LEAVE = "app.semaphorechat.android.action.CALL_LEAVE"
        const val ACTION_TOGGLE_MUTE = "app.semaphorechat.android.action.CALL_TOGGLE_MUTE"
        const val ACTION_CAMERA_OFF = "app.semaphorechat.android.action.CALL_CAMERA_OFF"
        const val ACTION_UPDATE = "app.semaphorechat.android.action.CALL_UPDATE"
        const val ACTION_STOP = "app.semaphorechat.android.action.CALL_STOP"
        const val ACTION_RESUME = "app.semaphorechat.android.action.CALL_RESUME"

        /** The notification buttons that act on a running call. */
        private val TAP_ACTIONS = setOf(ACTION_TOGGLE_MUTE, ACTION_RESUME, ACTION_CAMERA_OFF)

        const val EXTRA_ROOM = "room"
        const val EXTRA_MIC_ALLOWED = "mic_allowed"
        const val EXTRA_MUTED = "muted"
        const val EXTRA_CAMERA = "camera"
        const val EXTRA_ON_HOLD = "on_hold"

        /**
         * Whether the mic foreground type was refused and the call fell back to listen-only:
         * PR 4b reads it to tell the user the mic is off.
         */
        private val downgraded = MutableStateFlow(false)
        val micDowngraded: StateFlow<Boolean> = downgraded.asStateFlow()

        /** Counts the starts answered: [micDowngraded] then says what that start got. */
        private val answers = MutableStateFlow(0)
        val startsAnswered: StateFlow<Int> = answers.asStateFlow()

        /** Counts the starts the system refused outright: the service did not take the call. */
        private val refusals = MutableStateFlow(0)
        val startsRefused: StateFlow<Int> = refusals.asStateFlow()

        /**
         * The replay sentence while a notice is open. Kept here, not in an instance: a restart
         * or a start still on its way must say it too.
         */
        @Volatile
        private var replayNote: String? = null

        /** Whether the service is started (read by the tests). */
        @Volatile
        var running = false
            private set

        /**
         * Starts asked for whose `startForeground` has not run yet (read by [stop]). A count, and
         * only [startAnswered] takes from it: a stop or an old instance's `onDestroy` can run
         * after the next start was asked for, and must not forget that one.
         */
        private val startsOwed = AtomicInteger()

        /** Held while a command is sent: a stop must not decide on a count another thread's start is changing. */
        private val commands = Any()

        private fun startAnswered() {
            startsOwed.updateAndGet { owed -> maxOf(0, owed - 1) }
        }

        /** A test's core instead of the app's (set before the service is built). */
        @Volatile
        internal var controlsForTest: CallControls? = null

        /** For tests: forget a start or run a previous test left (Robolectric keeps statics). */
        internal fun resetForTest() {
            running = false
            startsOwed.set(0)
            controlsForTest = null
            downgraded.value = false
            replayNote = null
        }

        /**
         * The foreground type: microphone and media playback for a call with the mic, media
         * playback alone for a listen-only join or a denied `RECORD_AUDIO`, and the camera type
         * added while the camera is published, and `phoneCall` for a call Telecom holds.
         */
        fun foregroundType(
            micAllowed: Boolean,
            cameraOn: Boolean = false,
            sdk: Int = Build.VERSION.SDK_INT,
            phoneCall: Boolean = false,
        ): Int = when {
            sdk < 29 -> 0
            else -> {
                val mic = if (micAllowed) {
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                } else {
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                }
                val withCamera = if (cameraOn) mic or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA else mic
                if (phoneCall) withCamera or ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL else withCamera
            }
        }

        /**
         * Starts it for [room] and returns whether a start was issued. [cameraOn] is the camera
         * as it is now: a restart (the mic permission came in) must keep the camera type. Call
         * only while the app is visible (Android refuses a foreground service started from the
         * background). No notification-permission check: the service
         * runs either way; the notification is what the permission hides.
         */
        fun start(
            context: Context,
            room: String,
            micAllowed: Boolean,
            muted: Boolean = false,
            cameraOn: Boolean = false,
            onHold: Boolean = false,
        ): Boolean = synchronized(commands) {
            startsOwed.incrementAndGet()
            try {
                val started = context.startForegroundService(
                    Intent(context, CallService::class.java)
                        .putExtra(EXTRA_ROOM, room)
                        .putExtra(EXTRA_MIC_ALLOWED, micAllowed)
                        .putExtra(EXTRA_MUTED, muted)
                        .putExtra(EXTRA_CAMERA, cameraOn)
                        .putExtra(EXTRA_ON_HOLD, onHold),
                )
                // Null: the system dropped the start without a word, so none is owed.
                if (started == null) {
                    startAnswered()
                    AppLog.w(TAG, "not starting: the system dropped the start")
                }
                return started != null
            } catch (refused: IllegalStateException) {
                startAnswered()
                AppLog.w(TAG, "not starting: ${refused.javaClass.simpleName}")
                return false
            }
        }

        /**
         * Pushes a mute made in the app (PR 4b) into the notification, so it says what core
         * holds. Nothing to update while no call runs.
         */
        fun update(context: Context, muted: Boolean) {
            update(context, Intent().putExtra(EXTRA_MUTED, muted), "mute")
        }

        /** The camera went on or off: the service's foreground type follows it. */
        fun updateCamera(context: Context, cameraOn: Boolean) {
            update(context, Intent().putExtra(EXTRA_CAMERA, cameraOn), "camera")
        }

        /** The notification says [note] while it isn't null, silently. */
        fun updateReplayNote(context: Context, note: String?) {
            replayNote = note
            update(context, Intent(), "replay note")
        }

        /** The call went on or off hold: the notification says "On hold" with Resume. */
        fun updateOnHold(context: Context, onHold: Boolean) {
            update(context, Intent().putExtra(EXTRA_ON_HOLD, onHold), "hold")
        }

        private fun update(context: Context, extras: Intent, what: String) {
            if (!running && startsOwed.get() == 0) return
            try {
                context.startService(
                    Intent(context, CallService::class.java).setAction(ACTION_UPDATE).apply {
                        putExtras(extras)
                    },
                )
            } catch (refused: IllegalStateException) {
                AppLog.w(TAG, "$what update not sent: ${refused.javaClass.simpleName}")
            }
        }

        /**
         * Stops it (the call ended elsewhere). While a start is still on its way the stop goes as
         * a command that runs after it: stopping before `startForeground` is what Android kills
         * the app for.
         */
        fun stop(context: Context): Unit = synchronized(commands) {
            val intent = Intent(context, CallService::class.java).setAction(ACTION_STOP)
            if (running || startsOwed.get() > 0) {
                try {
                    context.startService(intent)
                    return
                } catch (refused: IllegalStateException) {
                    AppLog.w(TAG, "stop not sent as a command: ${refused.javaClass.simpleName}")
                }
            }
            context.stopService(intent)
        }
    }
}
