// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.os.SystemClock
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.screens.ScanProblem
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

private const val TAG = "SemaphoreScanner"

/** At most five tries a second. */
internal const val SCAN_INTERVAL_MS = 200L

/** Every third try looks harder. */
private const val HARDER_EVERY = 3

/** How long the word on someone else's code stays once no such code is read. */
internal const val SCAN_HINT_MS = 3_000L

/** Frames in a row that could not be read before the camera counts as failed: two seconds' worth. */
internal const val UNREADABLE_LIMIT = 10

/** What the scanner's screen shows of the camera. */
data class ScanView(val video: VideoSurface? = null, val hint: String? = null, val problem: ScanProblem? = null)

/**
 * The QR code in [frame], or null. Dark on light and light on dark are both tried. A code read at
 * any turn needs no rotation here: the finder patterns say which way up it is.
 */
internal fun readQr(frame: LumaFrame, harder: Boolean): String? {
    val upright = PlanarYUVLuminanceSource(
        frame.data, frame.stride, frame.height, 0, 0, frame.width, frame.height, false,
    )
    val hints = if (harder) mapOf(DecodeHintType.TRY_HARDER to true) else emptyMap()
    for (source in listOf(upright, upright.invert())) {
        try {
            return QRCodeReader().decode(BinaryBitmap(HybridBinarizer(source)), hints).text
        } catch (_: ReaderException) {
            // No code this way round.
        }
    }
    return null
}

@OptIn(ExperimentalCoroutinesApi::class)
private val DECODE_WORK: CoroutineDispatcher = Dispatchers.Default.limitedParallelism(1)

/**
 * The back camera looking for a QR code, while its screen is up: [update] says whether it should
 * run. One frame is read at a time, and no frame or text is kept or logged. The camera is opened
 * and released on [work], as the camera test's is. A camera whose frames cannot be read has failed.
 *
 * [onText] gets what a code says (on [decoding]'s thread) and answers with the hint to show while
 * scanning goes on, or null when there is nothing more to scan: the camera is then released, and
 * this scanner is done.
 */
class CodeScanner(
    private val camera: CameraSource,
    private val onText: (String) -> String?,
    private val busy: () -> Boolean,
    private val clock: () -> Long = SystemClock::elapsedRealtime,
    work: CoroutineDispatcher = DEVICE_WORK,
    decoding: CoroutineDispatcher = DECODE_WORK,
    private val decode: (LumaFrame, Boolean) -> String? = ::readQr,
    private val log: (String) -> Unit = { AppLog.w(TAG, it) },
) {
    private val model = MutableStateFlow(ScanView())
    private val devices = CoroutineScope(SupervisorJob() + work)
    private val decoder = CoroutineScope(SupervisorJob() + decoding)
    private val lock = Any()
    private var run = 0
    private var running = false
    private var done = false
    private var reading = false
    private var lastRead: Long? = null
    private var tries = 0
    private var unreadable = 0
    private var hintedAt = 0L

    val state: StateFlow<ScanView> = model

    /**
     * Runs the camera when the screen is [onScreen], the permission [granted] and no call has it;
     * releases it otherwise. After a camera that failed, the next call tries again.
     */
    fun update(onScreen: Boolean, granted: Boolean, inCall: Boolean): Unit = synchronized(lock) {
        if (done) return
        val problem = when {
            !granted -> ScanProblem.Denied
            inCall || busy() -> ScanProblem.Busy
            else -> null
        }
        if (problem != null) {
            release()
            model.value = ScanView(problem = problem)
        } else if (!onScreen) {
            release()
        } else {
            start()
        }
    }

    fun stop(): Unit = synchronized(lock) { release() }

    private fun start() {
        if (running) return
        running = true
        val current = ++run
        unreadable = 0
        model.update { it.copy(video = null, hint = null, problem = null) }
        devices.launch {
            if (synchronized(lock) { current != run }) return@launch
            val asked = runCatching { camera.start(false, events(current)) }
                .onFailure { AppLog.w(TAG, "scanner: ${it.javaClass.simpleName}") }
                .getOrDefault(false)
            if (!asked) failed(current)
        }
    }

    private fun release() {
        if (!running) return
        running = false
        run++
        model.update { it.copy(video = null) }
        devices.launch {
            runCatching { camera.stop() }.onFailure { AppLog.w(TAG, "scanner stop: ${it.javaClass.simpleName}") }
        }
    }

    private fun failed(current: Int): Unit = synchronized(lock) {
        if (current != run) return
        release()
        model.value = ScanView(problem = ScanProblem.Failed)
    }

    private fun events(current: Int) = object : CameraEvents {
        override fun on(video: VideoSurface): Unit = synchronized(lock) {
            if (current == run) model.update { it.copy(video = video) }
        }

        override fun failed() = failed(current)

        override fun stopped() = failed(current)

        override fun frames() = object : FrameReader {
            override fun wants(): Boolean = synchronized(lock) {
                if (model.value.hint != null && clock() - hintedAt >= SCAN_HINT_MS) model.update { it.copy(hint = null) }
                val last = lastRead
                current == run && !reading && (last == null || clock() - last >= SCAN_INTERVAL_MS)
            }

            override fun read(frame: LumaFrame?) = take(current, frame)
        }
    }

    private fun take(current: Int, read: LumaFrame?) {
        val harder = synchronized(lock) {
            if (current != run || reading) return
            lastRead = clock()
            if (read == null) {
                if (++unreadable >= UNREADABLE_LIMIT) {
                    log("scanner: the camera's frames cannot be read")
                    failed(current)
                }
                return
            }
            unreadable = 0
            reading = true
            ++tries % HARDER_EVERY == 0
        }
        val frame = read ?: return
        decoder.launch {
            try {
                val text = runCatching { decode(frame, harder) }
                    .onFailure { AppLog.w(TAG, "scanner decode: ${it.javaClass.simpleName}") }
                    .getOrNull()
                if (text != null) submit(current, text)
            } finally {
                synchronized(lock) { reading = false }
            }
        }
    }

    private fun submit(current: Int, text: String) {
        if (synchronized(lock) { current != run }) return
        // Outside the lock: it calls into core.
        val hint = onText(text)
        synchronized(lock) {
            if (hint == null) {
                done = true
                release()
            } else if (current == run) {
                hintedAt = clock()
                model.update { it.copy(hint = hint) }
            }
        }
    }
}
