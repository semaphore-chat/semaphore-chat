// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Activity
import android.app.PendingIntent
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Rect
import android.graphics.drawable.Icon
import android.os.Build
import android.util.Rational
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.IntRect
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.screens.CallControlsModel
import app.semaphorechat.android.screens.CallPage
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.screens.VoiceCallText
import app.semaphorechat.android.screens.WindowButton
import app.semaphorechat.android.screens.ratioChanged
import app.semaphorechat.android.screens.sourceRect
import app.semaphorechat.android.screens.windowAllowed
import app.semaphorechat.android.screens.windowButtons
import app.semaphorechat.android.screens.windowPicture
import app.semaphorechat.android.screens.windowRatio
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

private const val TAG = "SemaphoreWindow"

/** The Android calls, so a JVM test can stand in for the activity. */
interface PipHost {
    /** The phone has picture-in-picture at all. */
    val supported: Boolean
    fun setParams(params: PictureInPictureParams)
    fun enter(params: PictureInPictureParams): Boolean
    fun close()
}

class ActivityPipHost(private val activity: Activity) : PipHost {
    override val supported: Boolean
        get() = activity.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)
    override fun setParams(params: PictureInPictureParams) = activity.setPictureInPictureParams(params)
    override fun enter(params: PictureInPictureParams): Boolean = activity.enterPictureInPictureMode(params)
    override fun close() = activity.finish()
}

/** One button under the window, with the call page's words. [reason] is why it can't be used. */
private data class ButtonSpec(val button: WindowButton, val label: String, val reason: String?)

/** What Android was last told. */
private data class Spec(val allowed: Boolean, val ratio: PictureSize, val source: IntRect?, val buttons: List<ButtonSpec>)

/**
 * The call's picture-in-picture window as Android is told of it: whether leaving the app opens it,
 * its shape, the part of the page it grows out of and its buttons. Android 12+ enters by itself
 * from the parameters; 8 to 11 from [leaving]. Main thread only.
 */
class CallWindow(private val host: PipHost, private val context: Context) {
    private val activeState = MutableStateFlow(false)

    /** The app is the window now. */
    val active: StateFlow<Boolean> = activeState.asStateFlow()

    /** What the call page shows, for the window's picture; null off that page. Compose state. */
    var page: CallPage? by mutableStateOf(null)
        private set
    private var model: VoiceCallModel? = null
    private var speaker: String? = null
    private var shape = windowRatio(null)

    /** A permission dialog is about to open: leaving for it opens no window. */
    private var held = false
    private var sent: Spec? = null

    fun page(page: CallPage?) {
        this.page = page
        update()
    }

    fun call(model: VoiceCallModel?) {
        this.model = model
        update()
    }

    /** Who spoke last (someone else): their camera is the one preferred. */
    fun lastSpeaker(id: String?) {
        speaker = id
        update()
    }

    /** The shape of the picture now, once it has held. A change under 2 % is not passed on. */
    fun shape(size: PictureSize?) {
        val next = windowRatio(size)
        if (!ratioChanged(shape, next)) return
        shape = next
        update()
    }

    fun holdOff() {
        held = true
        update()
    }

    fun resumed() {
        if (!held) return
        held = false
        update()
    }

    /** `onUserLeaveHint`: enters on Android 8 to 11; later versions enter by themselves. */
    fun leaving() {
        val spec = sent ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S || !spec.allowed) return
        val entered = runCatching { host.enter(build(spec)) }
            .onFailure { AppLog.w(TAG, "window refused: ${it.javaClass.simpleName}") }
            .getOrNull() ?: return
        if (!entered) AppLog.w(TAG, "window refused")
    }

    fun modeChanged(active: Boolean) {
        if (activeState.value == active) return
        activeState.value = active
        if (active) {
            val kind = when (val tile = picture()) {
                is CallTile.Screen -> "share"
                is CallTile.Person -> if (tile.person.self) "own camera" else "camera"
                null -> "none"
            }
            AppLog.i(TAG, "entered picture=$kind")
        } else {
            AppLog.i(TAG, "left")
        }
    }

    fun close() {
        // Expanded meanwhile: finishing now would close the app in the user's hand.
        if (!activeState.value) return
        AppLog.i(TAG, "closed: the call is over")
        host.close()
    }

    private fun picture(): CallTile? = model?.let { windowPicture(it.participants, page?.large, speaker) }

    private fun update() {
        if (!host.supported) return
        val call = model
        val spec = Spec(
            allowed = !held && windowAllowed(call, page, picture() != null),
            ratio = shape,
            source = page?.bounds?.let { sourceRect(it, shape) },
            buttons = call?.let { buttons(it.controls, it.cameraOn) }.orEmpty(),
        )
        // Nothing to say until there was once something: nothing to take back either.
        if (sent == null && !spec.allowed) return
        if (spec == sent) return
        sent = spec
        AppLog.d(TAG, "window allowed=${spec.allowed} shape=${spec.ratio.width}x${spec.ratio.height} buttons=${spec.buttons.size}")
        runCatching { host.setParams(build(spec)) }
            .onFailure { AppLog.w(TAG, "window parameters refused: ${it.javaClass.simpleName}") }
    }

    private fun buttons(controls: CallControlsModel, cameraOn: Boolean): List<ButtonSpec> =
        windowButtons(controls, cameraOn).map { button ->
            when (button) {
                WindowButton.Resume, WindowButton.Mute, WindowButton.Unmute ->
                    ButtonSpec(button, controls.mic.label, null)
                WindowButton.MicBlocked -> ButtonSpec(button, controls.mic.label, controls.mic.reason)
                WindowButton.CameraOff -> ButtonSpec(button, controls.camera.label, null)
                WindowButton.Leave -> ButtonSpec(button, VoiceCallText.LEAVE_CALL, null)
            }
        }

    /**
     * The parameters. Android combines new ones with the earlier ones, so every field is always
     * set: an empty rectangle and an empty list replace an older one.
     */
    private fun build(spec: Spec): PictureInPictureParams {
        val source = spec.source?.let { Rect(it.left, it.top, it.right, it.bottom) } ?: Rect()
        val builder = PictureInPictureParams.Builder()
            .setAspectRatio(Rational(spec.ratio.width, spec.ratio.height))
            .setSourceRectHint(source)
            .setActions(spec.buttons.map(::action))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) builder.setAutoEnterEnabled(spec.allowed)
        return builder.build()
    }

    private fun action(spec: ButtonSpec): RemoteAction {
        val (icon, intent) = when (spec.button) {
            WindowButton.Resume -> R.drawable.ic_call_resume to CallIntents.resume(context)
            WindowButton.Mute -> R.drawable.ic_call_mic to CallIntents.toggleMute(context)
            WindowButton.Unmute -> R.drawable.ic_call_mic_off to CallIntents.toggleMute(context)
            // Disabled below, so the intent never fires.
            WindowButton.MicBlocked -> R.drawable.ic_call_mic_off to CallIntents.toggleMute(context)
            WindowButton.CameraOff -> R.drawable.ic_call_video_off to CallIntents.cameraOff(context)
            WindowButton.Leave -> R.drawable.ic_call_leave to CallIntents.leave(context)
        }
        return remoteAction(icon, spec, intent).apply { isEnabled = spec.button != WindowButton.MicBlocked }
    }

    private fun remoteAction(icon: Int, spec: ButtonSpec, intent: PendingIntent) =
        RemoteAction(Icon.createWithResource(context, icon), spec.label, spec.reason ?: spec.label, intent)
}
