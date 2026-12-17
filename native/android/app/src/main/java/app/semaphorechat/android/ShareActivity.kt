// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import androidx.annotation.VisibleForTesting
import androidx.core.content.IntentCompat

/**
 * The share sheet's target (#1178): `SEND` and `SEND_MULTIPLE` from other apps land here, and
 * direct-share shortcuts too. It shows nothing. The share is read and checked ([readShare]), then
 * handed to [MainActivity] in the app's own task with the files' read grant passed on (a grant
 * ends with the activity it was given to, so the one that copies the files must hold it), and it
 * finishes. A chooser starts its target in the sending app's task; [MainActivity] is not started
 * there, so there is never a second copy of the app's screens.
 */
class ShareActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        AppLog.d(TAG, "activity created action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
        // Recreated (it never is: it finishes at once) or replayed from recents: nothing new.
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
            AppLog.d(TAG, "share received action=${intent.action ?: "none"} mime=${intent.type ?: "none"} items=${shareItemCount(intent)}")
            val request = readShare(intent, packageName, ::providerOwner)?.let { keepReadable(it, ::canRead) }
            if (request == null) {
                AppLog.w(TAG, "share refused: nothing usable")
            } else {
                try {
                    startActivity(forward(this, request))
                } catch (_: SecurityException) {
                    // A grant the system still won't pass on: the share is dropped, the app stays up.
                    AppLog.w(TAG, "share refused: no grant to pass on")
                } catch (_: ActivityNotFoundException) {
                    AppLog.w(TAG, "share refused: no app screen")
                }
            }
        }
        finish()
    }

    override fun onStart() {
        super.onStart()
        AppLog.d(TAG, "activity started action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
    }

    override fun onStop() {
        super.onStop()
        AppLog.d(TAG, "activity stopped action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
    }

    override fun onDestroy() {
        super.onDestroy()
        AppLog.d(TAG, "activity destroyed action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
    }

    /**
     * Whether this app may read [uri] now (a grant from the sender, or a provider open to all).
     * Passing on a grant it doesn't hold makes [startActivity] throw, so those are refused.
     */
    private fun canRead(uri: Uri): Boolean = runCatching {
        uriAccessForTests?.invoke(uri)
            ?: (checkCallingOrSelfUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) == PackageManager.PERMISSION_GRANTED)
    }.getOrDefault(false)

    private fun providerOwner(authority: String): String? =
        runCatching { packageManager.resolveContentProvider(authority, 0)?.packageName }.getOrNull()

    companion object {
        private const val TAG = "SemaphoreShare"

        /** Robolectric grants every URI: a test says which this app may read. Null in the app. */
        @VisibleForTesting
        internal var uriAccessForTests: ((Uri) -> Boolean)? = null

        /**
         * [MainActivity]'s intent for [request]: the checked text and files, the files' URIs in the
         * ClipData with the read grant passed on, in the app's own task.
         */
        fun forward(context: Context, request: ShareRequest): Intent {
            val intent = Intent(context, MainActivity::class.java)
                .setAction(ACTION_SHARE)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            request.text?.let { intent.putExtra(Intent.EXTRA_TEXT, it) }
            request.shortcutId?.let { intent.putExtra(Intent.EXTRA_SHORTCUT_ID, it) }
            request.typeHint?.let { intent.putExtra(EXTRA_TYPE_HINT, it) }
            intent.putExtra(EXTRA_TOO_MANY, request.tooMany)
            intent.putExtra(EXTRA_REFUSED, request.refused)
            if (request.streams.isNotEmpty()) {
                intent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList<Uri>(request.streams))
                val clip = ClipData.newRawUri(null, request.streams.first())
                request.streams.drop(1).forEach { clip.addItem(ClipData.Item(it)) }
                intent.clipData = clip
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            return intent
        }

        /** The share's type as the sender gave it: a hint for files whose provider names none. */
        const val EXTRA_TYPE_HINT = "app.semaphorechat.android.extra.TYPE_HINT"
        const val EXTRA_TOO_MANY = "app.semaphorechat.android.extra.TOO_MANY"
        const val EXTRA_REFUSED = "app.semaphorechat.android.extra.REFUSED"
    }
}

/**
 * [request] with only the files this app can read ([canRead]); the others are counted as refused,
 * so the picker says so. Null when nothing is left to show.
 */
private fun shareItemCount(intent: Intent): Int {
    val extra = if (intent.action == Intent.ACTION_SEND) {
        if (IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java) != null) 1 else 0
    } else {
        IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)?.size ?: 0
    }
    return if (extra > 0) extra else intent.clipData?.itemCount ?: 0
}

fun keepReadable(request: ShareRequest, canRead: (Uri) -> Boolean): ShareRequest? {
    val readable = request.streams.filter(canRead)
    val unreadable = request.streams.size - readable.size
    if (unreadable == 0) return request
    if (request.text == null && readable.isEmpty() && !request.tooMany && request.refused + unreadable == 0) return null
    return request.copy(streams = readable, refused = request.refused + unreadable)
}

/**
 * The forwarded share [MainActivity] received, checked again (the activity is exported, so any
 * app can name it): what [ShareActivity.forward] put in, with the forwarder's counts kept.
 */
fun readForwardedShare(intent: Intent, ownPackage: String, providerOwner: (String) -> String?): ShareRequest? {
    if (intent.action != ACTION_SHARE) return null
    val request = readShare(intent, ownPackage, providerOwner)
    val tooMany = runCatching { intent.getBooleanExtra(ShareActivity.EXTRA_TOO_MANY, false) }.getOrDefault(false)
    val refused = runCatching { intent.getIntExtra(ShareActivity.EXTRA_REFUSED, 0) }.getOrDefault(0).coerceIn(0, 1000)
    val hint = runCatching { intent.getStringExtra(ShareActivity.EXTRA_TYPE_HINT) }.getOrNull()
    if (request == null) {
        // Files all refused upstream and no text: the picker still says why.
        if (!tooMany && refused == 0) return null
        return ShareRequest(null, emptyList(), hint, null, tooMany = tooMany, refused = refused)
    }
    return request.copy(typeHint = hint, tooMany = request.tooMany || tooMany, refused = request.refused + refused)
}
