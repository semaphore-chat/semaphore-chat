// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.layout

import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.unit.Dp
import app.semaphorechat.android.design.Tokens

/**
 * The width range a layout is in, as the web's `breakpoints.ts` and the native kit's
 * `width.rs`:
 * - [Phone]: below `breakpoint.phone` wide, or below `breakpoint.phoneHeight` high (a phone on
 *   its side keeps the phone layout whatever its width).
 * - [Compact]: from `breakpoint.phone` up to, not including, `breakpoint.docked`, and at least
 *   `breakpoint.phoneHeight` high.
 * - [Wide]: `breakpoint.docked` and above, and at least `breakpoint.phoneHeight` high.
 */
enum class WidthRange { Phone, Compact, Wide }

/** The range a window's content size is in. A NaN width or height counts as a phone's. */
fun widthRangeOf(width: Dp, height: Dp): WidthRange = when {
    width.value.isNaN() || height.value.isNaN() -> WidthRange.Phone
    height < Tokens.Breakpoint.PhoneHeight || width < Tokens.Breakpoint.Phone -> WidthRange.Phone
    width >= Tokens.Breakpoint.Docked -> WidthRange.Wide
    else -> WidthRange.Compact
}

/**
 * The current window's width range, provided by [app.semaphorechat.android.kit.KitRoot] from
 * its constraints. Outside a [KitRoot] it is [WidthRange.Phone].
 */
val LocalWidthRange = staticCompositionLocalOf { WidthRange.Phone }
