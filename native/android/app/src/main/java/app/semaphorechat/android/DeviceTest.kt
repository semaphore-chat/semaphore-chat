// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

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
import io.livekit.android.room.track.CameraPosition
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.LocalVideoTrackOptions
import java.nio.FloatBuffer
import kotlin.concurrent.thread
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update

private const val TAG = "SemaphoreDeviceTest"

/** The microphone for a test: frames in 16-bit sample range, from another thread. */
interface MicSource {
    /** False when it could not be opened; nothing is then held. */
    fun start(onFrame: (FloatArray, Int) -> Unit): Boolean

    /** Returns once the microphone is released. */
    fun stop()
}

/** The camera for a test. */
interface CameraSource {
    /** Whether there is a front and a back camera. */
    fun canFlip(): Boolean

    /** The preview, or null when it could not be opened; nothing is then held. */
    fun start(front: Boolean): VideoSurface?

    /** Releases the camera. */
    fun stop()
}

/**
 * Settings > Voice & video's mic and camera test. It runs only while its page is on screen (see
 * [DeviceTestHost]'s effects) and no call does ([busy]); nothing is kept, written or sent. The mic
 * goes through a [MicProcessor] of its own, so the level and the gate are the call meter's scale.
 * Main thread only, except the mic's frames.
 */
class DeviceTest(
    private val mic: MicSource,
    private val camera: CameraSource,
    private val settings: () -> MediaSettings,
    private val busy: () -> Boolean,
) {
    private val processor = MicProcessor()
    private val model = MutableStateFlow(DeviceTestModel())

    val state: StateFlow<DeviceTestModel> = model

    /** The mic's level and gate while its test runs, else null. */
    fun level(): MicState? = if (model.value.micOn) processor.state() else null

    fun startMic() {
        if (model.value.micOn || busy()) return
        processor.newCall()
        applySettings()
        val started = runCatching {
            mic.start { frame, count -> processor.process(FloatBuffer.wrap(frame), count) }
        }.onFailure { AppLog.w(TAG, "mic test: ${it.javaClass.simpleName}") }.getOrDefault(false)
        model.update { it.copy(micOn = started, micProblem = if (started) null else TestProblem.Failed) }
    }

    /** The sliders apply to a running test at once. */
    fun applySettings() {
        val now = settings()
        processor.update(now.inputVolume, now.sensitivity)
    }

    fun stopMic() {
        if (!model.value.micOn) return
        runCatching { mic.stop() }.onFailure { AppLog.w(TAG, "mic test stop: ${it.javaClass.simpleName}") }
        model.update { it.copy(micOn = false) }
    }

    fun startCamera() {
        if (model.value.cameraOn || busy()) return
        val front = model.value.front
        val surface = runCatching { camera.start(front) }
            .onFailure { AppLog.w(TAG, "camera test: ${it.javaClass.simpleName}") }
            .getOrNull()
        val canFlip = surface != null && runCatching { camera.canFlip() }.getOrDefault(false)
        model.update {
            it.copy(
                cameraOn = surface != null,
                video = surface,
                canFlip = canFlip,
                cameraProblem = if (surface != null) null else TestProblem.Failed,
            )
        }
    }

    fun stopCamera() {
        if (!model.value.cameraOn) return
        runCatching { camera.stop() }.onFailure { AppLog.w(TAG, "camera test stop: ${it.javaClass.simpleName}") }
        model.update { it.copy(cameraOn = false, video = null) }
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
    override fun start(onFrame: (FloatArray, Int) -> Unit): Boolean {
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
                if (count <= 0) break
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

    override fun canFlip(): Boolean {
        val manager = app.getSystemService(CameraManager::class.java) ?: return false
        val facing = manager.cameraIdList.mapNotNull {
            manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING)
        }
        return CameraCharacteristics.LENS_FACING_FRONT in facing && CameraCharacteristics.LENS_FACING_BACK in facing
    }

    override fun start(front: Boolean): VideoSurface? {
        stop()
        return try {
            val opened = LiveKit.create(app).also { room = it }
            val created = opened.localParticipant.createVideoTrack(
                name = "camera-test",
                options = LocalVideoTrackOptions(position = if (front) CameraPosition.FRONT else CameraPosition.BACK),
            )
            track = created
            created.startCapture()
            Preview(opened, created).also { preview = it }
        } catch (failed: Exception) {
            AppLog.w(TAG, "camera test: ${failed.javaClass.simpleName}")
            stop()
            null
        }
    }

    override fun stop() {
        preview?.close()
        preview = null
        track?.let {
            runCatching { it.stopCapture() }
            runCatching { it.dispose() }
        }
        track = null
        room?.let { runCatching { it.release() } }
        room = null
    }

    /** Lets go of its renderers before the track goes: a disposed track takes no calls. */
    private class Preview(private val room: Room, private val track: LocalVideoTrack) : VideoSurface {
        private val renderers = mutableSetOf<TextureViewRenderer>()
        private var closed = false

        override fun attach(renderer: TextureViewRenderer) {
            if (closed) return
            room.initVideoRenderer(renderer)
            track.addRenderer(renderer)
            renderers += renderer
        }

        override fun detach(renderer: TextureViewRenderer) {
            if (!renderers.remove(renderer)) return
            track.removeRenderer(renderer)
            renderer.release()
        }

        fun close() {
            renderers.toList().forEach(::detach)
            closed = true
        }
    }
}

/** Whether the phone's audio is in a call of any kind (a cellular one too). */
fun phoneInCall(context: Context): Boolean =
    context.getSystemService(AudioManager::class.java)?.mode.let { it != null && it != AudioManager.MODE_NORMAL }
