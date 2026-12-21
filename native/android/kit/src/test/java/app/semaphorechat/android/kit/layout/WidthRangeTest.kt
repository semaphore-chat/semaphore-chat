// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.layout

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Test

/** Overrides the window's range in the layout tests. */
@Composable
internal fun ProvideWidthRange(range: WidthRange, content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalWidthRange provides range, content = content)
}

class WidthRangeTest {
    private fun of(width: Int, height: Int) = widthRangeOf(width.dp, height.dp)

    @Test
    fun widthsSplitAtTheBreakpointTokens() {
        assertEquals(WidthRange.Phone, of(599, 800))
        assertEquals(WidthRange.Compact, of(600, 800))
        assertEquals(WidthRange.Compact, of(1199, 800))
        assertEquals(WidthRange.Wide, of(1200, 800))
        assertEquals(WidthRange.Phone, of(0, 800))
        assertEquals(WidthRange.Wide, of(100_000, 800))
    }

    @Test
    fun heightsSplitAtThePhoneHeightToken() {
        assertEquals(WidthRange.Phone, of(600, 479))
        assertEquals(WidthRange.Compact, of(600, 480))
        assertEquals(WidthRange.Phone, of(1200, 479))
        assertEquals(WidthRange.Wide, of(1200, 480))
    }

    @Test
    fun aShortWindowIsAPhoneWhateverItsWidth() {
        assertEquals(WidthRange.Phone, of(800, 360))
        assertEquals(WidthRange.Phone, of(1280, 360))
        assertEquals(WidthRange.Phone, of(1280, 479))
    }

    @Test
    fun typicalDevices() {
        assertEquals(WidthRange.Phone, of(360, 800))
        assertEquals(WidthRange.Phone, of(412, 915))
        assertEquals(WidthRange.Compact, of(673, 841))
        assertEquals(WidthRange.Compact, of(800, 1280))
        assertEquals(WidthRange.Wide, of(1280, 800))
    }

    @Test
    fun aNonNumberSizeCountsAsAPhone() {
        assertEquals(WidthRange.Phone, widthRangeOf(Float.NaN.dp, 800.dp))
        assertEquals(WidthRange.Phone, widthRangeOf(800.dp, Float.NaN.dp))
    }
}
