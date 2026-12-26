// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.voice.PictureSize
import android.annotation.SuppressLint
import android.content.Context
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.screens.DeviceTestModel
import app.semaphorechat.android.screens.TestProblem
import app.semaphorechat.android.voice.MediaSettings
import app.semaphorechat.android.voice.MicProcessor
import app.semaphorechat.android.voice.MicState
import io.livekit.android.LiveKit
import io.livekit.android.renderer.TextureViewRenderer
import io.livekit.android.room.Room
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.LocalVideoTrackOptions
import io.livekit.android.room.track.VideoPreset169
import java.nio.FloatBuffer
import kotlin.concurrent.thread
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import livekit.org.webrtc.Camera2Enumerator
import livekit.org.webrtc.CameraVideoCapturer
import livekit.org.webrtc.VideoFrame
import livekit.org.webrtc.VideoSink

private const val TAG = "SemaphoreDeviceTest"

/** The microphone for a test: frames in 16-bit sample range, from another thread. */
interface MicSource {
    /**
     * False when it could not be opened; nothing is then held. [onEnd] says the recording stopped by
     * itself (an audio server restart); the mic is still held then, until [stop].
     */
    fun start(onFrame: (FloatArray, Int) -> Unit, onEnd: () -> Unit): Boolean

    /** Returns once the microphone is released. */
    fun stop()
}

/** The camera for a test. */
interface CameraSource {
    /** Whether there is a front and a back camera. */
    fun canFlip(): Boolean

    /**
     * Asks for the camera; how it went comes through [events], from another thread. False when it
     * could not even be asked for; nothing is then held.
     */
    fun start(front: Boolean, events: CameraEvents): Boolean

    /** Releases the camera. */
    fun stop()
}

/** What the camera says after [CameraSource.start]. */
interface CameraEvents {
    /** The first frame: [video] is the preview. */
    fun on(video: VideoSurface)

    /** It would not open, was disconnected or froze. */
    fun failed()

    /** It closed without being asked to. */
    fun stopped()

    /** Who reads the frames' pixels, asked once per start; null for a preview alone. */
    fun frames(): FrameReader? = null
}

/** A reader of a camera's frames, called on the camera's own thread. */
interface FrameReader {
    /** Whether this frame is wanted. Asked for every frame. */
    fun wants(): Boolean

    /** The brightness of a wanted frame; null when it could not be had from the frame. */
    fun read(frame: LumaFrame?)
}

/** A frame's brightness plane: [height] rows of [stride] bytes, the first [width] of each used. */
class LumaFrame(val data: ByteArray, val width: Int, val height: Int, val stride: Int)

/** A copy of [buffer]'s Y plane, or null where it cannot be had; the buffer stays the camera's. */
internal fun luma(buffer: VideoFrame.Buffer): LumaFrame? {
    val planes = runCatching { buffer.toI420() }.getOrNull() ?: return null
    return try {
        runCatching {
            val stride = planes.strideY
            val y = planes.dataY.duplicate()
            // The last row may end at its width rather than its stride.
            val data = ByteArray(stride * planes.height)
            y.get(data, 0, minOf(y.remaining(), data.size))
            LumaFrame(data, planes.width, planes.height, stride)
        }.getOrNull()
    } finally {
        planes.release()
    }
}

/**
 * One thread's worth of work for every test: a camera opens and closes slowly, so never on the main
 * thread, and in order, so one page's release is over before the next page's open.
 */
@OptIn(ExperimentalCoroutinesApi::class)
internal val DEVICE_WORK: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1)

/**
 * Settings > Voice & video's mic and camera test. It runs only while its page is on screen (see
 * [DeviceTestHost]'s effects) and no call does ([busy]); nothing is kept, written or sent. The mic
 * goes through a [MicProcessor] of its own, so the level and the gate are the call meter's scale.
 *
 * Called on the main thread. The devices are opened and released on [work], one after another; each
 * start has a number, and anything that happens for an overtaken one is dropped.
 */
class DeviceTest(
    private val mic: MicSource,
    private val camera: CameraSource,
    private val settings: () -> MediaSettings,
    private val busy: () -> Boolean,
    work: CoroutineDispatcher = DEVICE_WORK,
) {
    private val processor = MicProcessor()
    private val model = MutableStateFlow(DeviceTestModel())
    private val scope = CoroutineScope(SupervisorJob() + work)
    private val lock = Any()
    private var micRun = 0
    private var cameraRun = 0

    val state: StateFlow<DeviceTestModel> = model

    /** The mic's level and gate while its test runs, else null. */
    fun level(): MicState? = if (model.value.micOn) processor.state() else null

    fun startMic(): Unit = synchronized(lock) {
        if (model.value.micOn) return
        if (busy()) {
            model.update { it.copy(micProblem = TestProblem.Busy) }
            return
        }
        val run = ++micRun
        model.update { it.copy(micOn = true, micProblem = null) }
        scope.launch {
            if (synchronized(lock) { run != micRun }) return@launch
            processor.newCall()
            applySettings()
            val started = runCatching {
                mic.start(
                    { frame, count -> processor.process(FloatBuffer.wrap(frame), count) },
                    { micFailed(run) },
                )
            }.onFailure { AppLog.w(TAG, "mic test: ${it.javaClass.simpleName}") }.getOrDefault(false)
            if (!started) micFailed(run)
        }
    }

    private fun micFailed(run: Int): Unit = synchronized(lock) {
        if (run != micRun) return
        micRun++
        model.update { it.copy(micOn = false, micProblem = TestProblem.Failed) }
        releaseMic()
    }

    /** The sliders apply to a running test at once. */
    fun applySettings() {
        val now = settings()
        processor.update(now.inputVolume, now.sensitivity)
    }

    fun stopMic(): Unit = synchronized(lock) {
        if (!model.value.micOn) return
        micRun++
        model.update { it.copy(micOn = false) }
        releaseMic()
    }

    private fun releaseMic() {
        scope.launch {
            runCatching { mic.stop() }.onFailure { AppLog.w(TAG, "mic test stop: ${it.javaClass.simpleName}") }
        }
    }

    fun startCamera(): Unit = synchronized(lock) {
        if (model.value.cameraOn) return
        if (busy()) {
            model.update { it.copy(cameraProblem = TestProblem.Busy) }
            return
        }
        val run = ++cameraRun
        val front = model.value.front
        model.update { it.copy(cameraOn = true, video = null, canFlip = false, cameraProblem = null) }
        scope.launch {
            if (synchronized(lock) { run != cameraRun }) return@launch
            val asked = runCatching { camera.start(front, events(run)) }
                .onFailure { AppLog.w(TAG, "camera test: ${it.javaClass.simpleName}") }
                .getOrDefault(false)
            if (!asked) {
                cameraEnded(run, TestProblem.Failed)
                return@launch
            }
            val canFlip = runCatching { camera.canFlip() }.getOrDefault(false)
            synchronized(lock) { if (run == cameraRun) model.update { it.copy(canFlip = canFlip) } }
        }
    }

    private fun events(run: Int) = object : CameraEvents {
        override fun on(video: VideoSurface): Unit = synchronized(lock) {
            if (run == cameraRun) model.update { it.copy(video = video) }
        }

        override fun failed() = cameraEnded(run, TestProblem.Failed)

        override fun stopped() = cameraEnded(run, null)
    }

    private fun cameraEnded(run: Int, problem: TestProblem?): Unit = synchronized(lock) {
        if (run != cameraRun) return
        cameraRun++
        model.update { it.copy(cameraOn = false, video = null, cameraProblem = problem) }
        releaseCamera()
    }

    fun stopCamera(): Unit = synchronized(lock) {
        if (!model.value.cameraOn) return
        cameraRun++
        model.update { it.copy(cameraOn = false, video = null) }
        releaseCamera()
    }

    private fun releaseCamera() {
        scope.launch {
            runCatching { camera.stop() }.onFailure { AppLog.w(TAG, "camera test stop: ${it.javaClass.simpleName}") }
        }
    }

    /** The other camera: the one open is released first. */
    fun flip() {
        if (!model.value.cameraOn) return
        stopCamera()
        model.update { it.copy(front = !it.front) }
        startCamera()
    }

    fun micDenied() = model.update { it.copy(micProblem = TestProblem.Denied) }

    fun cameraDenied() = model.update { it.copy(cameraProblem = TestProblem.Denied) }

    /** Releases both. */
    fun stop() {
        stopMic()
        stopCamera()
    }
}

/** [MicSource] over [AudioRecord], with a call's source so the phone treats it the same way. */
class AndroidMicSource : MicSource {
    private var record: AudioRecord? = null
    private var reader: Thread? = null

    @Volatile
    private var running = false

    /** The permission was asked before; without it the recorder does not initialise. */
    @SuppressLint("MissingPermission")
    override fun start(onFrame: (FloatArray, Int) -> Unit, onEnd: () -> Unit): Boolean {
        val min = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        if (min <= 0) return false
        val opened = AudioRecord(
            MediaRecorder.AudioSource.VOICE_COMMUNICATION,
            RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
            maxOf(min, FRAME * 4),
        )
        if (opened.state != AudioRecord.STATE_INITIALIZED) {
            opened.release()
            return false
        }
        opened.startRecording()
        if (opened.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
            opened.release()
            return false
        }
        record = opened
        running = true
        reader = thread(name = "mic-test") {
            val samples = ShortArray(FRAME)
            val frame = FloatArray(FRAME)
            while (running) {
                val count = opened.read(samples, 0, FRAME)
                if (count <= 0) {
                    // Not our own stop: the recorder died under us.
                    if (running) onEnd()
                    break
                }
                for (i in 0 until count) frame[i] = samples[i].toFloat()
                onFrame(frame, count)
            }
        }
        return true
    }

    override fun stop() {
        running = false
        val open = record ?: return
        record = null
        // Stopping ends a read that is waiting, so the thread is gone before the release.
        runCatching { open.stop() }
        reader?.join(JOIN_MS)
        reader = null
        open.release()
    }

    private companion object {
        const val RATE = 48_000

        /** 10 ms, as WebRTC hands the call's processor. */
        const val FRAME = RATE / 100
        const val JOIN_MS = 500L
    }
}

/** [CameraSource] over a LiveKit track of a room that is never connected, as a call's camera is. */
class AndroidCameraSource(context: Context) : CameraSource {
    private val app = context.applicationContext
    private var room: Room? = null
    private var track: LocalVideoTrack? = null
    private var preview: Preview? = null
    private var sink: VideoSink? = null

    override fun canFlip(): Boolean {
        val manager = app.getSystemService(CameraManager::class.java) ?: return false
        val facing = manager.cameraIdList.mapNotNull {
            manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING)
        }
        return CameraCharacteristics.LENS_FACING_FRONT in facing && CameraCharacteristics.LENS_FACING_BACK in facing
    }

    override fun start(front: Boolean, events: CameraEvents): Boolean {
        stop()
        return try {
            val cameras = Camera2Enumerator(app)
            val name = cameras.deviceNames.firstOrNull { if (front) cameras.isFrontFacing(it) else cameras.isBackFacing(it) }
                ?: cameras.deviceNames.firstOrNull()
                ?: return false
            val opened = LiveKit.create(app).also { room = it }
            var shown: Preview? = null
            val capturer = cameras.createCapturer(
                name,
                object : CameraVideoCapturer.CameraEventsHandler {
                    override fun onCameraOpening(camera: String) = Unit
                    override fun onFirstFrameAvailable() {
                        shown?.let(events::on)
                    }
                    override fun onCameraError(error: String) {
                        AppLog.w(TAG, "camera test: camera error")
                        events.failed()
                    }
                    override fun onCameraDisconnected() = events.failed()
                    override fun onCameraFreezed(error: String) = events.failed()
                    override fun onCameraClosed() = events.stopped()
                },
            )
            val created = opened.localParticipant.createVideoTrack(
                name = "camera-test",
                capturer = capturer,
                options = LocalVideoTrackOptions(captureParams = VideoPreset169.H720.capture),
            )
            track = created
            events.frames()?.let { reader ->
                sink = VideoSink { frame -> if (reader.wants()) reader.read(luma(frame.buffer)) }
                    .also(created::addRenderer)
            }
            shown = Preview(opened, created).also { preview = it }
            created.startCapture()
            true
        } catch (failed: Exception) {
            AppLog.w(TAG, "camera test: ${failed.javaClass.simpleName}")
            stop()
            false
        }
    }

    override fun stop() {
        preview?.close()
        preview = null
        track?.let {
            sink?.let { reading -> runCatching { it.removeRenderer(reading) } }
            runCatching { it.stopCapture() }
            runCatching { it.dispose() }
        }
        track = null
        sink = null
        room?.let { runCatching { it.release() } }
        room = null
    }

    /** Lets go of its renderers before the track goes: a disposed track takes no calls. */
    private class Preview(private val room: Room, private val track: LocalVideoTrack) : VideoSurface {
        private val renderers = mutableSetOf<TextureViewRenderer>()
        private var closed = false

        override val size: PictureSize? get() = null

        override fun sized(size: PictureSize) = Unit

        @Synchronized
        override fun attach(renderer: TextureViewRenderer) {
            if (closed) return
            room.initVideoRenderer(renderer)
            track.addRenderer(renderer)
            renderers += renderer
        }

        @Synchronized
        override fun detach(renderer: TextureViewRenderer) {
            if (!renderers.remove(renderer)) return
            track.removeRenderer(renderer)
            renderer.release()
        }

        @Synchronized
        fun close() {
            renderers.toList().forEach(::detach)
            closed = true
        }
    }
}

/** Whether the phone's audio is in a call of any kind (a cellular one too). */
fun phoneInCall(context: Context): Boolean =
    context.getSystemService(AudioManager::class.java)?.mode.let { it != null && it != AudioManager.MODE_NORMAL }
