// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.kit.chat.RemotePictures
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

/**
 * What MainActivity hands the chat screens as [app.semaphorechat.android.kit.chat.LocalRemotePictures]
 * ([gatedRemotePictures], #1245 review): the loader only while the Privacy setting allows pictures
 * from other sites, so the GIF picker's previews, link cards and GIFs in messages ask for nothing
 * while it is off, and nothing at all in a session with no Privacy gate.
 */
class GatedRemotePicturesTest {
    private val loader = RemotePictures { _, _ -> MutableStateFlow(RemotePicture.Loading) }

    @Test
    fun theLoaderOnlyWhileAllowed() {
        val allowed = MutableStateFlow(true)
        val switch = remotePicturesSwitch(allowed)
        assertSame(loader, picturesWhen(loader, switch.value))
        allowed.value = false
        assertNull(picturesWhen(loader, switch.value))
        allowed.value = true
        assertSame(loader, picturesWhen(loader, switch.value))
    }

    @Test
    fun noGateMeansNoPictures() {
        assertFalse(remotePicturesSwitch(null).value)
        assertNull(picturesWhen(loader, remotePicturesSwitch(null).value))
    }
}
