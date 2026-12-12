// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log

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
        // Recreated (it never is: it finishes at once) or replayed from recents: nothing new.
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
            val request = readShare(intent, packageName, ::providerOwner)
            if (request == null) {
                Log.w(TAG, "share refused: nothing usable")
            } else {
                startActivity(forward(this, request))
            }
        }
        finish()
    }

    private fun providerOwner(authority: String): String? =
        runCatching { packageManager.resolveContentProvider(authority, 0)?.packageName }.getOrNull()

    companion object {
        private const val TAG = "SemaphoreShare"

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
