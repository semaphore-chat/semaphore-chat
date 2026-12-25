// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import android.graphics.Bitmap
import android.media.ExifInterface
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.GraphicsMode

/** A picked picture is decoded small; a broken or missing one falls back to the paperclip. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class FilePicturesRobolectricTest {
    @Test
    fun picturesDecodeSmallAndBrokenOnesFail() {
        val picture = File.createTempFile("picked", ".png")
        picture.outputStream().use { Bitmap.createBitmap(1600, 800, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
        val load = decodePreview(picture)
        assertTrue("decoded: $load", load is ImageLoad.Ready)
        val image = (load as ImageLoad.Ready).image
        assertTrue("small: ${image.width}x${image.height}", image.width in 192..383 && image.height in 96..191)

        val broken = File.createTempFile("broken", ".png").apply { writeText("not a picture") }
        assertEquals(ImageLoad.Failed, decodePreview(broken))
        assertEquals(ImageLoad.Failed, decodePreview(File(broken.path + ".gone")))
        picture.delete()
        broken.delete()
    }

    @Test
    fun aPhotoIsTurnedBelowAndroid9() {
        val photo = File.createTempFile("photo", ".jpg")
        photo.outputStream().use { Bitmap.createBitmap(1600, 800, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.JPEG, 90, it) }
        assertTrue("landscape as stored", decodeBeforeP(photo)!!.let { it.width > it.height })
        ExifInterface(photo.path).apply {
            setAttribute(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_ROTATE_90.toString())
            saveAttributes()
        }
        val turned = decodeBeforeP(photo)!!
        assertTrue("portrait: ${turned.width}x${turned.height}", turned.height > turned.width)
        photo.delete()
    }
}
