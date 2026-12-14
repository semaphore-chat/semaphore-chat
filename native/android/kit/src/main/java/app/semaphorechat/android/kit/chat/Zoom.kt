// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * How a picture in the viewer is zoomed: [scale] times its fitted size (1 is fitted), moved by
 * [x], [y] pixels from the centre. The picture is scaled about the centre of its box, then moved.
 */
data class Zoom(val scale: Float = 1f, val x: Float = 0f, val y: Float = 0f) {
    /** Zoomed in past the fitted size (a drag pans it, the pager stays). */
    val zoomed: Boolean get() = scale > 1f + EPSILON

    companion object {
        internal const val EPSILON = 0.01f
    }
}

/**
 * The viewer's zoom rules, as plain arithmetic over pixel sizes (tested on the JVM). [content] is
 * the picture's size fitted in the box (its size at scale 1), [view] the box's.
 */
object ZoomRules {
    /** The most a picture is enlarged past its fitted size. */
    const val MAX_SCALE = 4f

    /** What a double tap zooms a fitted picture to. */
    const val DOUBLE_TAP_SCALE = 2.5f

    /** The share of the box's height a downward (or upward) drag must pass to close the viewer. */
    const val DISMISS_FRACTION = 0.2f

    /** A fling at least this fast, in pixels a second, closes the viewer whatever the distance. */
    const val DISMISS_VELOCITY = 2_000f

    /** [content] fitted inside [view], keeping its shape: never larger than the box on either side. */
    fun fit(contentWidth: Float, contentHeight: Float, viewWidth: Float, viewHeight: Float): Pair<Float, Float> {
        if (contentWidth <= 0f || contentHeight <= 0f || viewWidth <= 0f || viewHeight <= 0f) return 0f to 0f
        val scale = min(viewWidth / contentWidth, viewHeight / contentHeight)
        return contentWidth * scale to contentHeight * scale
    }

    /** How far the picture may move from the centre on each side at [scale]: its overhang, or none. */
    fun maxPan(scale: Float, contentWidth: Float, contentHeight: Float, viewWidth: Float, viewHeight: Float): Pair<Float, Float> =
        max(0f, (contentWidth * scale - viewWidth) / 2f) to max(0f, (contentHeight * scale - viewHeight) / 2f)

    /** [zoom] with its scale in 1..[MAX_SCALE] and its offset within the picture's overhang. */
    fun clamp(zoom: Zoom, contentWidth: Float, contentHeight: Float, viewWidth: Float, viewHeight: Float): Zoom {
        val scale = zoom.scale.coerceIn(1f, MAX_SCALE)
        val (panX, panY) = maxPan(scale, contentWidth, contentHeight, viewWidth, viewHeight)
        // + 0f: a clamp to -0 reads as 0.
        return Zoom(scale, zoom.x.coerceIn(-panX, panX) + 0f, zoom.y.coerceIn(-panY, panY) + 0f)
    }

    /**
     * One step of a pinch or a drag: scaled by [factor] about [centroidX], [centroidY] (from the
     * box's centre), so the point under the fingers stays under them, then moved by [panX], [panY].
     */
    fun transform(
        zoom: Zoom,
        centroidX: Float,
        centroidY: Float,
        panX: Float,
        panY: Float,
        factor: Float,
        contentWidth: Float,
        contentHeight: Float,
        viewWidth: Float,
        viewHeight: Float,
    ): Zoom {
        val scale = (zoom.scale * factor).coerceIn(1f, MAX_SCALE)
        val applied = scale / zoom.scale
        val x = centroidX - (centroidX - zoom.x) * applied + panX
        val y = centroidY - (centroidY - zoom.y) * applied + panY
        return clamp(Zoom(scale, x, y), contentWidth, contentHeight, viewWidth, viewHeight)
    }

    /**
     * A double tap at [tapX], [tapY] (from the box's centre): a zoomed picture goes back to fitted;
     * a fitted one zooms to [DOUBLE_TAP_SCALE] with the tapped point kept where it was.
     */
    fun doubleTap(
        zoom: Zoom,
        tapX: Float,
        tapY: Float,
        contentWidth: Float,
        contentHeight: Float,
        viewWidth: Float,
        viewHeight: Float,
    ): Zoom {
        if (zoom.zoomed) return Zoom()
        return transform(Zoom(), tapX, tapY, 0f, 0f, DOUBLE_TAP_SCALE, contentWidth, contentHeight, viewWidth, viewHeight)
    }

    /** How far a dismiss drag of [dragY] has gone, 0 to 1 at [DISMISS_FRACTION] of the box's height. */
    fun dismissProgress(dragY: Float, viewHeight: Float): Float {
        if (viewHeight <= 0f) return 0f
        return (abs(dragY) / (viewHeight * DISMISS_FRACTION)).coerceIn(0f, 1f)
    }

    /** Whether a dismiss drag let go at [dragY] with [velocityY] closes the viewer. */
    fun dismisses(dragY: Float, velocityY: Float, viewHeight: Float): Boolean =
        dismissProgress(dragY, viewHeight) >= 1f ||
            (abs(velocityY) >= DISMISS_VELOCITY && (dragY == 0f || velocityY * dragY > 0f))
}

/**
 * The power-of-two step for the viewer: the smallest one that brings a [width]×[height] picture
 * within [maxSide] on its longer side (the tiles' [sampleSize] stops short of it, leaving a
 * picture up to twice the side, which a full-screen decode can't afford).
 */
fun viewerSampleSize(width: Int, height: Int, maxSide: Int): Int {
    if (maxSide <= 0) return 1
    var sample = 1
    while (max(width, height) / sample > maxSide) sample *= 2
    return sample
}
