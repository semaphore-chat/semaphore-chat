// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** design/guide: a Sheet is a bottom sheet on a phone and a centred panel, `layout.dialogMd` at most, above it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SheetPanelTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private fun sheetBounds() {
        compose.setContent { SemaphoreTheme(palette) { KitRoot { Sheet(open = true, onClose = {}, title = "Panel") { Text("Body") } } } }
        compose.waitForIdle()
    }

    private fun panel() = compose.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, "Panel")).getUnclippedBoundsInRoot()

    @Test
    @Config(qualifiers = "w1280dp-h800dp-xhdpi")
    fun aWideWindowShowsACentredPanelAtMostDialogMdWide() {
        sheetBounds()
        val root = compose.onRoot().getUnclippedBoundsInRoot()
        val bounds = panel()
        assertEquals(Tokens.Layout.DialogMd, bounds.right - bounds.left)
        assertTrue("centred", kotlin.math.abs((bounds.left - 0.dp).value - (root.right - bounds.right).value) < 1f)
        assertTrue("clear of the bottom edge", bounds.bottom < root.bottom)
        assertTrue("clear of the top edge", bounds.top > root.top)
    }

    @Test
    @Config(qualifiers = "w360dp-h800dp-xhdpi")
    fun aPhoneKeepsTheFullWidthBottomSheet() {
        sheetBounds()
        val root = compose.onRoot().getUnclippedBoundsInRoot()
        val bounds = panel()
        assertEquals(root.right - root.left, bounds.right - bounds.left)
        assertEquals(root.bottom, bounds.bottom)
    }

    @Test
    @Config(qualifiers = "w620dp-h900dp-xhdpi")
    fun justAbovePhoneWidthTheSheetIsStillAPanel() {
        sheetBounds()
        val bounds = panel()
        assertEquals(Tokens.Layout.DialogMd, bounds.right - bounds.left)
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-xhdpi")
    fun aPhoneOnItsSideKeepsTheBottomSheet() {
        sheetBounds()
        val root = compose.onRoot().getUnclippedBoundsInRoot()
        val bounds = panel()
        assertEquals(root.right - root.left, bounds.right - bounds.left)
        assertEquals(root.bottom, bounds.bottom)
    }
}
