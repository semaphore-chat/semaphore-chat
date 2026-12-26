// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.screens.ScanProblem
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import io.livekit.android.renderer.TextureViewRenderer
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.random.Random
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

private const val CODE = "https://chat.example.com/#/link?v=1&s=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ"

private const val DARK = 20
private const val LIGHT = 235

/** A grey picture in memory, drawn and read as the camera's brightness plane is. */
private class Picture(val width: Int, val height: Int, val at: (Int, Int) -> Int) {
    fun frame(padding: Int = 0): LumaFrame {
        val stride = width + padding
        val noise = Random(1)
        // The padding holds noise, as a real buffer's does: reading it as pixels breaks the code.
        val data = ByteArray(stride * height) { noise.nextInt().toByte() }
        for (y in 0 until height) for (x in 0 until width) data[y * stride + x] = at(x, y).toByte()
        return LumaFrame(data, width, height, stride)
    }

    /** A quarter turn clockwise. */
    fun turned() = Picture(height, width) { x, y -> at(y, height - 1 - x) }

    fun inverted() = Picture(width, height) { x, y -> 255 - at(x, y) }

    fun blurred(radius: Int) = Picture(width, height) { x, y ->
        var sum = 0
        var count = 0
        for (dy in -radius..radius) for (dx in -radius..radius) {
            val px = (x + dx).coerceIn(0, width - 1)
            val py = (y + dy).coerceIn(0, height - 1)
            sum += at(px, py)
            count++
        }
        sum / count
    }

    /** Turned by [degrees] about the middle and squeezed towards one side, as held askew. */
    fun tilted(degrees: Double, lean: Double) = Picture(width, height) { x, y ->
        val angle = Math.toRadians(degrees)
        val dx = x - width / 2.0
        val dy = y - height / 2.0
        val wide = dx * (1 + lean * dy / height)
        val sx = (cos(angle) * wide + sin(angle) * dy + width / 2.0).roundToInt()
        val sy = (-sin(angle) * wide + cos(angle) * dy + height / 2.0).roundToInt()
        if (sx in 0 until width && sy in 0 until height) at(sx, sy) else LIGHT
    }
}

/** A code of [side] pixels in the middle of a light [width] by [height] picture. */
private fun picture(text: String = CODE, side: Int = 400, width: Int = 1280, height: Int = 720): Picture {
    val code = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, side, side)
    val left = (width - side) / 2
    val top = (height - side) / 2
    return Picture(width, height) { x, y ->
        val inside = x - left in 0 until side && y - top in 0 until side
        if (inside && code[x - left, y - top]) DARK else LIGHT
    }
}

private fun read(picture: Picture, padding: Int = 0, harder: Boolean = false) = readQr(picture.frame(padding), harder)

class CodeScannerTest {
    @Test
    fun readsACodeAtEveryTurn() {
        var turned = picture()
        repeat(4) {
            assertEquals("after $it turns", CODE, read(turned))
            turned = turned.turned()
        }
    }

    @Test
    fun readsAnInvertedCode() = assertEquals(CODE, read(picture().inverted()))

    @Test
    fun readsATiltedCode() {
        assertEquals(CODE, read(picture().tilted(17.0, 0.0), harder = true))
        assertEquals(CODE, read(picture().tilted(-8.0, 0.12), harder = true))
    }

    @Test
    fun readsABlurredCode() = assertEquals(CODE, read(picture().blurred(2)))

    @Test
    fun readsASmallCode() = assertEquals(CODE, read(picture(side = 110), harder = true))

    @Test
    fun readsAFrameWhoseRowsAreLongerThanItsWidth() {
        assertEquals(CODE, read(picture(), padding = 64))
        assertEquals(CODE, read(picture().turned(), padding = 48))
    }

    @Test
    fun readsSomeoneElsesCodeAsItsText() = assertEquals("WIFI:S:cafe;;", read(picture("WIFI:S:cafe;;")))

    @Test
    fun findsNothingWhereThereIsNoCode() {
        val noise = Random(7)
        assertNull(read(Picture(640, 480) { _, _ -> LIGHT }, harder = true))
        assertNull(read(Picture(640, 480) { _, _ -> noise.nextInt(256) }, harder = true))
    }

    // ----- the scanner over a fake camera ------------------------------------------------------

    private class FakeCamera(var opens: Boolean = true) : CameraSource {
        var held = false
        var opened = 0
        var released = 0
        var events: CameraEvents? = null
        var reader: FrameReader? = null

        override fun canFlip() = true

        override fun start(front: Boolean, events: CameraEvents): Boolean {
            check(!held) { "opened twice" }
            check(!front) { "the front camera" }
            if (!opens) return false
            held = true
            opened++
            this.events = events
            reader = events.frames()
            return true
        }

        override fun stop() {
            if (held) released++
            held = false
        }

        /** A frame arrives: whether it was taken. */
        fun frame(picture: LumaFrame? = LumaFrame(ByteArray(4), 2, 2, 2)): Boolean {
            val reader = reader ?: return false
            if (!reader.wants()) return false
            reader.read(picture)
            return true
        }
    }

    private val camera = FakeCamera()
    private val texts = mutableListOf<String>()
    private val harder = mutableListOf<Boolean>()
    private var seen: String? = null
    private var hint: String? = null
    private var busy = false
    private var now = 1_000L
    private val logged = mutableListOf<String>()
    private val scanner = CodeScanner(
        camera,
        onText = {
            texts += it
            hint
        },
        busy = { busy },
        clock = { now },
        work = Dispatchers.Unconfined,
        decoding = Dispatchers.Unconfined,
        decode = { _, hard ->
            harder += hard
            seen
        },
        log = { logged += it },
    )

    private fun show() = scanner.update(onScreen = true, granted = true, inCall = false)

    private fun later() {
        now += SCAN_INTERVAL_MS
    }

    @Test
    fun triesAtMostFiveTimesASecondAndHarderEveryThirdTime() {
        show()
        var taken = 0
        repeat(30) {
            if (camera.frame()) taken++
            now += 33
        }
        // 990 ms of frames at 30 a second.
        assertEquals(5, taken)
        assertEquals(listOf(false, false, true, false, false), harder)
    }

    @Test
    fun aHitIsSentOnceAndReleasesTheCamera() {
        show()
        seen = CODE
        camera.frame()
        later()
        camera.frame()
        assertEquals(listOf(CODE), texts)
        assertEquals(1, camera.released)
        // Done: coming back to the screen opens nothing.
        show()
        assertEquals(1, camera.opened)
    }

    @Test
    fun aHintKeepsTheCameraOpen() {
        show()
        hint = "Not a code."
        seen = "a menu"
        camera.frame()
        assertEquals("Not a code.", scanner.state.value.hint)
        later()
        camera.frame()
        assertEquals(2, texts.size)
        assertEquals(0, camera.released)
    }

    @Test
    fun theHintGoesOnceNoForeignCodeIsReadForAWhile() {
        show()
        hint = "Not a code."
        seen = "a menu"
        camera.frame()
        seen = null
        now += SCAN_HINT_MS - 1
        camera.frame()
        assertEquals("Not a code.", scanner.state.value.hint)
        now += 1
        camera.frame()
        assertNull(scanner.state.value.hint)
    }

    @Test
    fun framesThatCannotBeReadCountAsAFailedCamera() {
        show()
        repeat(UNREADABLE_LIMIT - 1) {
            camera.frame(null)
            later()
        }
        // One that reads starts the count again.
        camera.frame()
        later()
        repeat(UNREADABLE_LIMIT - 1) {
            camera.frame(null)
            later()
        }
        assertNull(scanner.state.value.problem)
        camera.frame(null)
        assertEquals(ScanProblem.Failed, scanner.state.value.problem)
        assertEquals(1, camera.released)
        assertEquals(1, logged.size)
        // The next try starts from nothing.
        show()
        later()
        camera.frame(null)
        assertNull(scanner.state.value.problem)
    }

    @Test
    fun releasedOffScreenAndOpenedAgainOnReturn() {
        show()
        scanner.update(onScreen = false, granted = true, inCall = false)
        assertEquals(1, camera.released)
        show()
        assertEquals(2, camera.opened)
        scanner.stop()
        assertEquals(2, camera.released)
    }

    @Test
    fun aFrameFromBeforeAReleaseIsDropped() {
        show()
        val old = camera.reader!!
        scanner.stop()
        seen = CODE
        later()
        assertEquals(false, old.wants())
        old.read(LumaFrame(ByteArray(4), 2, 2, 2))
        assertEquals(emptyList<String>(), texts)
    }

    @Test
    fun aCallTakesTheCameraAndGivesItBack() {
        show()
        scanner.update(onScreen = true, granted = true, inCall = true)
        assertEquals(1, camera.released)
        assertEquals(ScanProblem.Busy, scanner.state.value.problem)
        show()
        assertNull(scanner.state.value.problem)
        assertEquals(2, camera.opened)
    }

    @Test
    fun aCallAlreadyUnderWayRefuses() {
        busy = true
        show()
        assertEquals(ScanProblem.Busy, scanner.state.value.problem)
        assertEquals(0, camera.opened)
    }

    @Test
    fun refusedPermissionOpensNothingUntilItIsGiven() {
        scanner.update(onScreen = true, granted = false, inCall = false)
        assertEquals(ScanProblem.Denied, scanner.state.value.problem)
        assertEquals(0, camera.opened)
        show()
        assertNull(scanner.state.value.problem)
        assertEquals(1, camera.opened)
    }

    @Test
    fun aCameraThatFailsIsReleasedAndSaidSo() {
        show()
        camera.events!!.failed()
        assertEquals(ScanProblem.Failed, scanner.state.value.problem)
        assertEquals(1, camera.released)
    }

    @Test
    fun aCameraThatWillNotOpenIsSaidSo() {
        camera.opens = false
        show()
        assertEquals(ScanProblem.Failed, scanner.state.value.problem)
    }

    @Test
    fun thePreviewShowsWhileTheCameraRuns() {
        val surface = object : VideoSurface {
            override val size: PictureSize? get() = null
            override fun sized(size: PictureSize) = Unit
            override fun attach(renderer: TextureViewRenderer) = Unit
            override fun detach(renderer: TextureViewRenderer) = Unit
        }
        show()
        camera.events!!.on(surface)
        assertEquals(surface, scanner.state.value.video)
        scanner.stop()
        assertNull(scanner.state.value.video)
    }
}
