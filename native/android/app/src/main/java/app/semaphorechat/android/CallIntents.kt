// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.PendingIntent
import android.content.Context
import android.content.Intent

/**
 * The call's controls as [PendingIntent]s to [CallService], which runs for the whole call: the
 * call notification's buttons and the small window's are the same ones.
 */
object CallIntents {
    private const val REQUEST_LEAVE = 1
    private const val REQUEST_MUTE = 2
    private const val REQUEST_CAMERA_OFF = 3
    private const val REQUEST_RESUME = 5

    fun leave(context: Context): PendingIntent = service(context, REQUEST_LEAVE, CallService.ACTION_LEAVE)

    fun toggleMute(context: Context): PendingIntent = service(context, REQUEST_MUTE, CallService.ACTION_TOGGLE_MUTE)

    fun cameraOff(context: Context): PendingIntent = service(context, REQUEST_CAMERA_OFF, CallService.ACTION_CAMERA_OFF)

    fun resume(context: Context): PendingIntent = service(context, REQUEST_RESUME, CallService.ACTION_RESUME)

    private fun service(context: Context, request: Int, action: String): PendingIntent = PendingIntent.getService(
        context,
        request,
        Intent(context, CallService::class.java).setAction(action),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
}
