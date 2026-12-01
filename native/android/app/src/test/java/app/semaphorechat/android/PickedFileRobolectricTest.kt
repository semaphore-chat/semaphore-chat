// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.net.Uri
import app.semaphorechat.android.screens.ComposerCaps
import app.semaphorechat.android.screens.PictureRules
import java.io.ByteArrayInputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * [pickedFile]'s read limit against Android's own ContentResolver (Robolectric's shadow): a
 * content URI is read no further than the limit its picker gave it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class PickedFileRobolectricTest {
    private val resolver = RuntimeEnvironment.getApplication().contentResolver
    private val uri = Uri.parse("content://app.semaphorechat.test/picked")

    /** A content URI that offers [bytes], as the pickers offer theirs. */
    private fun picking(bytes: ByteArray, limit: Long): PickedFile {
        shadowOf(resolver).registerInputStream(uri, ByteArrayInputStream(bytes))
        return pickedFile(resolver, uri, limit)
    }

    @Test
    fun theReadStopsAtTheLimitThePickerWasGiven() {
        assertArrayEquals(byteArrayOf(1, 2, 3), picking(byteArrayOf(1, 2, 3), limit = 3).read())
        val refused = assertThrows(UnreadableFile::class.java) { picking(byteArrayOf(1, 2, 3, 4), limit = 3).read() }
        assertEquals("picked", refused.name)
        // The message never carries the name or the contents (it may be logged).
        assertFalse(refused.message!!.contains("picked"))
    }

    @Test
    fun aProfilePictureUsesThePictureLimit() {
        val bytes = ByteArray(4096) { it.toByte() }
        assertEquals(bytes.size, picking(bytes, PictureRules.MAX_BYTES).read().size)
        // An attachment keeps its own cap, which is what the composer passes.
        assertEquals(bytes.size, picking(bytes, ComposerCaps.MAX_FILE_BYTES).read().size)
    }
}
