// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithText
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.stories.StoryPalettes
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Link cards and GIF embeds ask for pictures only while pictures from other sites are provided. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34])
class RemotePicturesRobolectricTest {
    @get:Rule
    val compose = createComposeRule()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private class Recording(private val answer: RemotePicture) : RemotePictures {
        val asked = mutableListOf<Pair<String, RemoteKind>>()
        override fun picture(url: String, kind: RemoteKind) = MutableStateFlow(answer).also { asked += url to kind }
    }

    private fun show(pictures: RemotePictures?) {
        compose.setContent {
            SemaphoreTheme(palette) {
                CompositionLocalProvider(LocalRemotePictures provides pictures) {
                    Column {
                        LinkCard("Example", "A title", "A summary", "https://img.example/a.png", onOpen = {})
                        GifEmbed("https://media.example/a.gif", onOpen = {}) { Text("the link") }
                    }
                }
            }
        }
    }

    private fun tagged(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().size

    @Test
    fun offTheCardKeepsItsWordsTheGifIsItsLinkAndNothingIsAskedFor() {
        show(null)
        compose.onNodeWithText("A title", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("the link").assertExists()
        assertEquals(0, tagged(RemoteTags.CARD_IMAGE))
        assertEquals(0, tagged(RemoteTags.GIF))
    }

    @Test
    fun onBothPicturesAreAskedForUnderTheirKinds() {
        val pictures = Recording(RemotePicture.Still(ImageBitmap(40, 20)))
        show(pictures)
        compose.waitForIdle()
        assertEquals(1, tagged(RemoteTags.CARD_IMAGE))
        assertEquals(1, tagged(RemoteTags.GIF))
        assertEquals(
            setOf("https://img.example/a.png" to RemoteKind.LinkImage, "https://media.example/a.gif" to RemoteKind.Gif),
            pictures.asked.toSet(),
        )
    }

    /** The animated decoder's sample size: a GIF is decoded no bigger than its box needs. */
    @Test
    fun aGifIsDecodedNoBiggerThanItsBoxNeeds() {
        // The box is 300 dp wide; at density 3 that is 900 px.
        fun decoded(width: Int, height: Int, maxSide: Int): Pair<Int, Int> =
            sampleSize(width, height, maxSide).let { width / it to height / it }
        assertEquals(480 to 270, decoded(480, 270, 900))
        assertEquals(1000 to 750, decoded(2000, 1500, 900))
        assertEquals(1000 to 25, decoded(4000, 100, 600))
        assertEquals(1, sampleSize(900, 900, 900))
        assertEquals(4, sampleSize(3600, 10, 900))
    }

    @Test
    fun aPictureThatFailsLeavesTheCardsWordsAndTheGifsLink() {
        show(Recording(RemotePicture.Failed))
        compose.waitForIdle()
        assertEquals(0, tagged(RemoteTags.CARD_IMAGE))
        assertEquals(0, tagged(RemoteTags.GIF))
        compose.onNodeWithText("the link").assertExists()
    }
}
