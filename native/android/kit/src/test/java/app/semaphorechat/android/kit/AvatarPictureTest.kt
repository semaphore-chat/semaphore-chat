// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import android.graphics.BitmapFactory
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.kit.stories.StoryPalettes
import com.github.takahirom.roborazzi.captureRoboImage
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * An avatar with a picture draws it once its loader says it is ready, cropped to the shape; while it
 * loads, when it fails, and with no picture at all, the initials stand. Checked on the rendered
 * pixels: the picture is a solid colour no palette role uses.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class AvatarPictureTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")
    private val magenta = Color(0xFFFF00FF)

    private fun solid(colour: Color): ImageBitmap = ImageBitmap(64, 64).also {
        Canvas(it).drawRect(Rect(0f, 0f, 64f, 64f), Paint().apply { color = colour })
    }

    private class Recording(val answer: MutableStateFlow<ImageLoad>) : AvatarImages {
        val asked = mutableListOf<String>()
        val sizes = mutableListOf<AvatarSize>()
        override fun avatar(fileId: String, size: AvatarSize) = answer.also { asked += fileId; sizes += size }
    }

    private fun show(images: AvatarImages, picture: String?, shape: AvatarShape = AvatarShape.Circle, bitmap: ImageBitmap? = null) {
        rule.setContent {
            SemaphoreTheme(palette) {
                CompositionLocalProvider(LocalAvatarImages provides images) {
                    Box(Modifier.testTag(TAG)) {
                        Avatar("Priya Raman", colour = personColour("u-priya"), size = AvatarSize.Xl, shape = shape, picture = picture, bitmap = bitmap)
                    }
                }
            }
        }
        rule.waitForIdle()
    }

    /** The share of the avatar's pixels that are the picture's colour. */
    private fun pictureShare(name: String): Double {
        val file = File("build/outputs/avatar-picture/$name.png").apply { parentFile?.mkdirs() }
        rule.onNodeWithTag(TAG).captureRoboImage(file.path)
        val image = BitmapFactory.decodeFile(file.path)
        var hits = 0
        for (x in 0 until image.width) for (y in 0 until image.height) {
            val c = Color(image.getPixel(x, y))
            if (c.red > 0.95f && c.green < 0.05f && c.blue > 0.95f) hits++
        }
        return hits.toDouble() / (image.width * image.height)
    }

    @Test
    fun aReadyPictureIsDrawnInPlaceOfTheInitialsCroppedToTheCircle() {
        val images = Recording(MutableStateFlow(ImageLoad.Ready(solid(magenta))))
        show(images, "f-avatar")
        assertEquals(listOf("f-avatar"), images.asked)
        assertEquals("asked at the size it is drawn", listOf(AvatarSize.Xl), images.sizes)
        val share = pictureShare("ready-circle")
        // A circle covers pi/4 of its square: the corners stay clear.
        assertTrue("the picture fills the circle ($share)", share > 0.70 && share < 0.82)
    }

    @Test
    fun aCommunityIconFillsItsRoundedSquare() {
        show(Recording(MutableStateFlow(ImageLoad.Ready(solid(magenta)))), "f-icon", AvatarShape.Rounded)
        val share = pictureShare("ready-rounded")
        assertTrue("the picture fills the rounded square ($share)", share > 0.85)
    }

    @Test
    fun theInitialsStandWhileThePictureLoadsThenThePictureReplacesThem() {
        val answer = MutableStateFlow<ImageLoad>(ImageLoad.Loading)
        show(Recording(answer), "f-avatar")
        assertEquals(0.0, pictureShare("loading"), 0.0)
        answer.value = ImageLoad.Ready(solid(magenta))
        rule.waitForIdle()
        assertTrue(pictureShare("loaded") > 0.70)
    }

    @Test
    fun aPictureThatFailsLeavesTheInitials() {
        show(Recording(MutableStateFlow(ImageLoad.Failed)), "f-broken")
        assertEquals(0.0, pictureShare("failed"), 0.0)
    }

    @Test
    fun noPictureAsksForNothing() {
        val images = Recording(MutableStateFlow(ImageLoad.Ready(solid(magenta))))
        show(images, null)
        assertFalse(images.asked.isNotEmpty())
        assertEquals(0.0, pictureShare("none"), 0.0)
    }

    @Test
    fun aPictureAtHandIsDrawnWithoutAskingTheLoader() {
        // The profile editor's just-picked picture: decoded already, not on the server yet.
        val images = Recording(MutableStateFlow(ImageLoad.Failed))
        show(images, null, bitmap = solid(magenta))
        assertTrue(images.asked.isEmpty())
        assertTrue(pictureShare("at-hand") > 0.70)
    }

    private companion object {
        const val TAG = "avatar"
    }
}
