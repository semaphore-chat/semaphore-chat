// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.IntentCompat
import app.semaphorechat.android.screens.ComposerCaps

/**
 * What another app shared (#1178), read from its `SEND` / `SEND_MULTIPLE` intent and checked:
 * [text] for the draft, [streams] the files to copy in (only `content:` URIs of another app's
 * provider), and [shortcutId] when the user picked a conversation in the share sheet itself
 * (direct share). [tooMany]: more files than a message carries, so none are taken. [refused]:
 * files dropped for their address (a `file:` path, this app's own provider).
 */
data class ShareRequest(
    val text: String?,
    val streams: List<Uri>,
    val typeHint: String?,
    val shortcutId: String?,
    val tooMany: Boolean = false,
    val refused: Int = 0,
)

/** The forwarded share: [ShareActivity] hands the intent to [MainActivity] with this action. */
const val ACTION_SHARE = "app.semaphorechat.android.action.SHARE"

/** Shared text past this many characters is cut: a guard for memory, the server's limit is core's to say. */
const val SHARED_TEXT_MAX = 20_000

/**
 * The share [intent] carries, or null when it carries nothing usable (another action, no text and
 * no file, a malformed extra). [ownPackage]'s providers are refused whatever their URI says: a
 * hostile app could otherwise make the app attach its own private files. [providerOwner] says which
 * package serves an authority (the package manager's answer), null when none does.
 */
fun readShare(intent: Intent, ownPackage: String, providerOwner: (String) -> String?): ShareRequest? = try {
    readShareOrThrow(intent, ownPackage, providerOwner)
} catch (_: RuntimeException) {
    // A parcel another app built badly (BadParcelableException, ClassCastException): nothing opens.
    null
}

private fun readShareOrThrow(intent: Intent, ownPackage: String, providerOwner: (String) -> String?): ShareRequest? {
    val action = intent.action
    if (action != Intent.ACTION_SEND && action != Intent.ACTION_SEND_MULTIPLE && action != ACTION_SHARE) return null
    val uris = LinkedHashSet<Uri>()
    if (action == Intent.ACTION_SEND) {
        IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)?.let(uris::add)
    } else {
        IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)?.filterNotNull()?.let(uris::addAll)
    }
    // Android copies EXTRA_STREAM into the ClipData (and grants it there); some senders set only that.
    if (uris.isEmpty()) {
        intent.clipData?.let { clip -> (0 until clip.itemCount).mapNotNullTo(uris) { clip.getItemAt(it)?.uri } }
    }
    val text = sharedText(
        intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString(),
        intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT)?.toString(),
    )
    val shortcut = intent.getStringExtra(Intent.EXTRA_SHORTCUT_ID)?.takeIf { it.length in 1..SHORTCUT_ID_MAX }
    // Too many is refused whole before any is looked up (one package-manager call each otherwise).
    if (uris.size > ComposerCaps.MAX_FILES) return ShareRequest(text, emptyList(), intent.type, shortcut, tooMany = true)
    val accepted = uris.filter { shareableUri(it, ownPackage, providerOwner) }
    val refused = uris.size - accepted.size
    if (text == null && accepted.isEmpty() && refused == 0) return null
    return ShareRequest(text = text, streams = accepted, typeHint = intent.type, shortcutId = shortcut, refused = refused)
}

private const val SHORTCUT_ID_MAX = 200

/**
 * Whether [uri] may be read for a share: a `content:` URI with an authority that is not one of
 * this app's own providers. A `file:` path is never read (it could name this app's private files).
 */
fun shareableUri(uri: Uri, ownPackage: String, providerOwner: (String) -> String?): Boolean {
    if (uri.scheme?.lowercase() != ContentResolver.SCHEME_CONTENT) return false
    val authority = uri.authority?.takeIf { it.isNotBlank() } ?: return false
    // `content://0@<authority>/…`: the resolver drops the user id and reaches that provider, but
    // the package manager doesn't know the name with it. No sender needs one: refused.
    if ('@' in authority) return false
    // Ours by name even if the package manager can't say (an authority list is `a;b`).
    if (authority.split(';').any { it == "$ownPackage.files" || it.startsWith("$ownPackage.") || it == ownPackage }) return false
    return providerOwner(authority) != ownPackage
}

/**
 * The sources of the files the system's picker returned. Another app can answer the picker, so an
 * address a share would refuse ([shareableUri]: this app's own files, a `file:` path) is never
 * queried or opened; it reads as unreadable.
 */
fun pickSources(
    uris: List<Uri>,
    ownPackage: String,
    providerOwner: (String) -> String?,
    resolve: (Uri, String?) -> ShareSource,
): List<() -> ShareSource> = uris.map { uri ->
    if (shareableUri(uri, ownPackage, providerOwner)) {
        { resolve(uri, null) }
    } else {
        { ShareSource("file", null, "application/octet-stream") { null } }
    }
}

/** The composer's pasted and keyboard pictures, read and refused as the system picker's files are. */
fun contentIntake(context: Context): ContentIntake = ContentIntake(outgoingDir(context)) { uris ->
    val owner = { authority: String ->
        runCatching { context.packageManager.resolveContentProvider(authority, 0)?.packageName }.getOrNull()
    }
    val accepted = uris.filter { shareableUri(it, context.packageName, owner) }
    pickSources(accepted, context.packageName, owner, contentSource(context.contentResolver)) to uris.size - accepted.size
}

/** The draft's text: [text], or [subject] when there is no text; trimmed, capped, null when empty. */
fun sharedText(text: String?, subject: String?): String? {
    val body = text?.trim()?.takeIf { it.isNotEmpty() } ?: subject?.trim()?.takeIf { it.isNotEmpty() } ?: return null
    return if (body.length > SHARED_TEXT_MAX) body.take(SHARED_TEXT_MAX) else body
}

private val MIME = Regex("^[a-z0-9!#$&^_.+-]+/[a-z0-9!#$&^_.+-]+$")

/**
 * A file's type from what the provider says, then the share's type, then the name's extension
 * ([byExtension]): the first that is a well-formed concrete `type/subtype`, lowercased (no
 * parameters, no wildcard), else `application/octet-stream`. Another app's word is not trusted.
 */
fun safeMimeType(provider: String?, hint: String?, name: String?, byExtension: (String) -> String?): String {
    fun clean(raw: String?): String? {
        val value = raw?.substringBefore(';')?.trim()?.lowercase() ?: return null
        if (value.length > 100 || '*' in value || !MIME.matches(value)) return null
        return value
    }
    clean(provider)?.let { return it }
    clean(hint)?.let { return it }
    val extension = name?.substringAfterLast('.', "")?.lowercase()?.takeIf { it.isNotEmpty() && it.length <= 10 }
    extension?.let { clean(byExtension(it)) }?.let { return it }
    return "application/octet-stream"
}

/** Bidi controls and marks a name may use to disguise its extension (`invoice‮fdp.exe`). */
private fun isBidiControl(c: Char): Boolean =
    c in '‪'..'‮' || c in '⁦'..'⁩' || c == '‎' || c == '‏' || c == '؜'

/** The longest file name kept, in UTF-8 bytes (most file systems' limit). */
const val SHARED_NAME_MAX_BYTES = 255

/**
 * A shared file's name, fit to show and to send: no path (anything up to the last `/` or `\`), no
 * control or bidi characters, no trailing dots or spaces (leading dots stay: `.gitignore`), no
 * lone surrogate (core can't take one), at most
 * [SHARED_NAME_MAX_BYTES] UTF-8 bytes with its extension kept. Empty after that: `shared-file`
 * with the extension [extensionOf] gives for [mimeType]. Never used as a path on disk.
 */
fun safeFileName(raw: String?, mimeType: String, extensionOf: (String) -> String?): String {
    val base = raw.orEmpty().substringAfterLast('/').substringAfterLast('\\')
    val cleaned = base.filterNot { it.isISOControl() || isBidiControl(it) || it == '﻿' }.trim().trimEnd('.', ' ')
    if (cleaned.isEmpty()) {
        val extension = extensionOf(mimeType)?.takeIf { ext -> ext.isNotEmpty() && ext.length <= 10 && ext.all { it.isLetterOrDigit() } }
        return if (extension != null) "shared-file.$extension" else "shared-file"
    }
    return capUtf8(wellFormed(cleaned), SHARED_NAME_MAX_BYTES)
}

/** [name] cut to [max] UTF-8 bytes, keeping its extension (up to 16 characters) whole. */
private fun capUtf8(name: String, max: Int): String {
    if (name.toByteArray(Charsets.UTF_8).size <= max) return name
    val dot = name.lastIndexOf('.')
    val extension = if (dot > 0 && name.length - dot <= 16) name.substring(dot) else ""
    val stem = if (extension.isEmpty()) name else name.substring(0, dot)
    val room = max - extension.toByteArray(Charsets.UTF_8).size
    val out = StringBuilder()
    var used = 0
    var i = 0
    while (i < stem.length) {
        val cp = stem.codePointAt(i)
        val chars = Character.charCount(cp)
        val bytes = String(Character.toChars(cp)).toByteArray(Charsets.UTF_8).size
        if (used + bytes > room) break
        out.appendCodePoint(cp)
        used += bytes
        i += chars
    }
    return out.toString() + extension
}
