// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.ui.graphics.ImageBitmap

// Settings > Custom emoji and Settings > Soundboard (#1189, part 2): the server's rules, checked
// here so the form says why before anything is sent, in the words desktop's
// `community_settings/rules.rs` and the server use.

/** A file's extension, lower case, or "" (none, or a dot-file). */
private fun extension(fileName: String): String {
    val dot = fileName.lastIndexOf('.')
    return if (dot > 0) fileName.substring(dot + 1).lowercase() else ""
}

/** The picker said nothing about the file's type: none, or just "some bytes". */
private fun untyped(mime: String) = mime.isEmpty() || mime == "application/octet-stream" || '/' !in mime

/** A file's name less its extension. */
private fun baseName(fileName: String): String {
    val dot = fileName.lastIndexOf('.')
    return if (dot > 0) fileName.substring(0, dot) else fileName
}

/** A custom emoji's rules (`CreateCustomEmojiDto`, `CustomEmojiValidationStrategy`). */
object EmojiRules {
    val TYPES = listOf("image/png", "image/gif", "image/webp")
    const val MAX_BYTES = 256L * 1024
    const val NAME_MIN = 2
    const val NAME_MAX = 32
    const val FILE_PROBLEM = "Choose an image file (PNG, GIF, or WebP, max 256KB)."
    const val NAME_RULE = "Name must be 2-32 characters of lowercase letters, numbers, or underscores, and include at least one letter."

    /** What core sends for [typed]: colons around it are dropped, as core drops them. */
    fun shortcode(typed: String): String = typed.trim().trim(':')

    fun nameError(typed: String): String? {
        val name = shortcode(typed)
        val allowed = name.all { it in 'a'..'z' || it in '0'..'9' || it == '_' }
        return if (name.length in NAME_MIN..NAME_MAX && allowed && name.any { it in 'a'..'z' }) null else NAME_RULE
    }

    /** The type the picker said, or, when it said none, the one the extension names. */
    fun type(mimeType: String, fileName: String): String {
        val mime = mimeType.lowercase().substringBefore(';').trim()
        if (!untyped(mime)) return mime
        return when (extension(fileName)) {
            "png" -> "image/png"
            "gif" -> "image/gif"
            "webp" -> "image/webp"
            else -> mime
        }
    }

    /** Why the server would refuse this file, or null. [sizeBytes] null: not known yet. */
    fun fileProblem(mimeType: String, sizeBytes: Long?): String? =
        if (mimeType !in TYPES || (sizeBytes != null && sizeBytes > MAX_BYTES)) FILE_PROBLEM else null

    /**
     * Discord's: a picked file's name as a shortcode. "Party Blob!.png" is `party_blob`; a name
     * with no letter left gives "" (the field asks for one).
     */
    fun nameFromFile(fileName: String): String {
        val name = baseName(fileName).lowercase()
            .map { if (it in 'a'..'z' || it in '0'..'9') it else '_' }
            .joinToString("")
            .replace(Regex("_+"), "_")
            .trim('_')
            .take(NAME_MAX)
            .trimEnd('_')
        return if (nameError(name) == null) name else ""
    }
}

/** A soundboard sound's rules (`CreateSoundboardSoundDto`, `SoundboardSoundValidationStrategy`). */
object SoundRules {
    val TYPES = listOf("audio/mpeg", "audio/wav", "audio/x-wav", "audio/ogg", "audio/webm", "audio/aac")
    const val MAX_BYTES = 1024L * 1024
    const val MAX_SECONDS = 30
    const val NAME_MAX = 50
    const val EMOJI_MAX = 16
    const val NAME_EMPTY = "Sound name must not be empty"
    const val NAME_LONG = "Sound name must not exceed 50 characters"
    const val NAME_CHARS = "Sound name can only contain letters, numbers, spaces, hyphens, and underscores"
    const val EMOJI_LONG = "Emoji must not exceed 16 characters"
    const val TOO_LARGE = "Sound is too large. Maximum size is 1MB."
    const val WRONG_TYPE = "Choose an MP3, WAV, OGG, WebM, or AAC file."
    /** The server's words (`FileUploadService.assertSoundboardDuration`). */
    const val TOO_LONG = "Soundboard sounds must be 30 seconds or shorter"

    private fun allowedChar(c: Char) = c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9' || c == ' ' || c == '_' || c == '-'

    fun nameError(typed: String): String? {
        val name = typed.trim()
        return when {
            name.isEmpty() -> NAME_EMPTY
            name.length > NAME_MAX -> NAME_LONG
            !name.all(::allowedChar) -> NAME_CHARS
            else -> null
        }
    }

    /** Counted in code points, as the server's gate counts characters (a "📯" is one, not two). */
    /**
     * What the emoji field keeps: a few characters past the limit (so the error shows), counted in
     * code points so a cut never splits one.
     */
    fun capEmoji(typed: String): String {
        val keep = EMOJI_MAX + 8
        return if (typed.codePointCount(0, typed.length) <= keep) typed else typed.substring(0, typed.offsetByCodePoints(0, keep))
    }

    fun emojiError(typed: String): String? = typed.trim().let { if (it.codePointCount(0, it.length) > EMOJI_MAX) EMOJI_LONG else null }

    /**
     * The type the server takes for what the picker said: Android names an M4A `audio/mp4` (the
     * server takes M4A as `audio/aac`), an MP3 sometimes `audio/mp3`, an Opus or Ogg file
     * `audio/opus` or `application/ogg`. With no type at all, the extension names it.
     */
    fun type(mimeType: String, fileName: String): String {
        val mime = mimeType.lowercase().substringBefore(';').trim()
        val mapped = when (mime) {
            in TYPES -> mime
            "audio/mp3", "audio/mpeg3", "audio/x-mpeg", "audio/x-mp3" -> "audio/mpeg"
            "audio/wave", "audio/vnd.wave" -> "audio/wav"
            "application/ogg", "audio/opus", "audio/x-ogg", "audio/vorbis" -> "audio/ogg"
            "audio/mp4", "audio/x-m4a", "audio/m4a", "audio/mp4a-latm", "audio/x-aac", "audio/aacp" -> "audio/aac"
            "video/webm" -> "audio/webm"
            else -> null
        }
        if (mapped != null || !untyped(mime)) return mapped ?: mime
        return when (extension(fileName)) {
            "mp3" -> "audio/mpeg"
            "wav" -> "audio/wav"
            "ogg", "oga", "opus" -> "audio/ogg"
            "webm", "weba" -> "audio/webm"
            "aac", "m4a" -> "audio/aac"
            else -> mime
        }
    }

    /** Why the server would refuse this file, or null; the size first, as desktop checks it. */
    fun fileProblem(mimeType: String, sizeBytes: Long?): String? = when {
        sizeBytes != null && sizeBytes > MAX_BYTES -> TOO_LARGE
        mimeType !in TYPES -> WRONG_TYPE
        else -> null
    }

    /** Longer than the server takes; an unknown length ([durationMs] null) is the server's to judge. */
    fun tooLong(durationMs: Long?): Boolean = durationMs != null && durationMs > MAX_SECONDS * 1000L

    /** A picked file's name as a sound's: the characters the server refuses dropped, cut to 50. */
    fun nameFromFile(fileName: String): String =
        baseName(fileName).filter(::allowedChar).replace(Regex(" +"), " ").trim().take(NAME_MAX).trim()
}

/** A community emoji as the page lists it. */
data class EmojiItem(
    val id: String,
    val name: String,
    val fileId: String,
    /** Who added it: their display name, else username; null when unknown. */
    val addedBy: String? = null,
)

/** The picked image, before it goes up. */
data class EmojiDraft(
    val fileName: String,
    val sizeBytes: Long,
    val name: String = "",
    /** Upload was pressed: the name's rule shows even before it was typed in. */
    val tried: Boolean = false,
    /** The picked image, decoded small; null when it couldn't be. */
    val picture: ImageBitmap? = null,
) {
    val nameError: String? get() = if (tried || name.isNotEmpty()) EmojiRules.nameError(name) else null
}

/** Settings > Custom emoji. */
data class CustomEmojiModel(
    val emojis: Load<List<EmojiItem>> = Load.Loading,
    /** MANAGE_EMOJIS: Upload emoji and Delete. */
    val canManage: Boolean = false,
    /** A picked file being read and checked. */
    val picking: Boolean = false,
    /** Why the picked file was refused before the sheet opened. */
    val pickError: String? = null,
    /** The Upload emoji sheet, open while there is one. */
    val draft: EmojiDraft? = null,
    val adding: Boolean = false,
    /** "Uploading party.png… 40%", while the file goes up. */
    val uploading: String? = null,
    val addError: String? = null,
    /** Held as asked: core drops the row at once and puts it back if the server refuses. */
    val confirmDelete: EmojiItem? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
)

class CustomEmojiActions(
    val onUpload: () -> Unit = {},
    val onName: (String) -> Unit = {},
    val onSubmit: () -> Unit = {},
    val onCancelAdd: () -> Unit = {},
    val onAskDelete: (EmojiItem) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

object EmojiText {
    const val TITLE = "Custom emoji"
    const val DESCRIPTION = "Small images members can use in messages and reactions as :shortcode:."
    const val UPLOAD = "Upload emoji"
    const val UPLOAD_HINT = "PNG, GIF or WebP, max 256KB"
    const val SHORTCODE = "Shortcode"
    const val SHORTCODE_PLACEHOLDER = "party_blob"
    const val SHORTCODE_HELPER = "Lowercase letters, numbers and underscores, 2-32 characters, at least one letter."
    const val LOADING = "Loading custom emoji"
    const val LOAD_FAILED = "Couldn't load the custom emoji"
    const val EMPTY = "No custom emoji yet"
    const val UNREADABLE = "Couldn't read that image. Pick it again."
    /** A pick that waited for the rights, which came without MANAGE_EMOJIS. */
    const val NOT_ALLOWED = "You can't upload emoji in this community."
    const val ADD_FAILED = "Couldn't upload the emoji. Try again."
    const val DELETE = "Delete"
    const val DELETE_FAILED = "Couldn't delete the emoji. Try again."
    const val DELETE_BODY = "Messages and reactions that use it will show its shortcode instead."
    fun count(n: Int) = "Emoji ($n)"
    fun addedBy(name: String) = "Added by $name"
    fun deleteLabel(name: String) = "Delete :$name:"
    fun deleteTitle(name: String) = "Delete :$name:?"
}

/** A soundboard sound as the page lists it. */
data class SoundItem(val id: String, val name: String, val emoji: String? = null, val fileId: String)

/** The picked clip, before it goes up. */
data class SoundDraftModel(
    val fileName: String,
    val sizeBytes: Long,
    val name: String = "",
    val emoji: String = "",
    val tried: Boolean = false,
) {
    val nameError: String? get() = if (tried || name.isNotEmpty()) SoundRules.nameError(name) else null
    val emojiError: String? get() = SoundRules.emojiError(emoji)
}

/** Settings > Soundboard. */
data class SoundboardModel(
    val sounds: Load<List<SoundItem>> = Load.Loading,
    /** CREATE_SOUNDBOARD_SOUND: Add sound. */
    val canAdd: Boolean = false,
    /** DELETE_SOUNDBOARD_SOUND: a sound's Delete. */
    val canDelete: Boolean = false,
    val picking: Boolean = false,
    val pickError: String? = null,
    /** The Add sound sheet, open while there is one. */
    val draft: SoundDraftModel? = null,
    val adding: Boolean = false,
    val uploading: String? = null,
    val addError: String? = null,
    val confirmDelete: SoundItem? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
    /** What the preview plays: a sound's id, or [SoundText.PICKED] for the sheet's clip. */
    val playing: String? = null,
    /** Why the last preview didn't play. */
    val previewError: String? = null,
)

class SoundboardActions(
    val onAdd: () -> Unit = {},
    val onName: (String) -> Unit = {},
    val onEmoji: (String) -> Unit = {},
    val onSubmit: () -> Unit = {},
    val onCancelAdd: () -> Unit = {},
    /** Play or Stop: a sound's id, or [SoundText.PICKED]. */
    val onPreview: (String) -> Unit = {},
    val onAskDelete: (SoundItem) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

object SoundText {
    /** The preview's key for the picked clip, which has no id yet. */
    const val PICKED = "picked"
    const val TITLE = "Soundboard"
    const val DESCRIPTION = "Short clips (max 1MB, 30 seconds). Members can play them in voice channels."
    const val ADD = "Add sound"
    const val ADD_HINT = "MP3, WAV, OGG, WebM or AAC"
    /** A pick that waited for the rights, which came without CREATE_SOUNDBOARD_SOUND. */
    const val NOT_ALLOWED = "You can't add sounds in this community."
    const val NAME = "Name"
    const val NAME_PLACEHOLDER = "Air horn"
    const val EMOJI = "Emoji (optional)"
    const val EMOJI_PLACEHOLDER = "📯"
    const val UPLOAD = "Upload"
    const val NO_EMOJI = "🔊"
    const val LOADING = "Loading the soundboard"
    const val LOAD_FAILED = "Couldn't load the soundboard"
    const val EMPTY = "No sounds yet"
    const val UNREADABLE = "Couldn't read that file. Pick it again."
    const val ADD_FAILED = "Couldn't add the sound. Try again."
    const val DELETE = "Delete"
    const val DELETE_FAILED = "Couldn't delete the sound. Try again."
    const val DELETE_BODY = "Members can no longer play it."
    const val PLAY_FAILED = "Couldn't play the sound."
    const val IN_CALL = "Previews don't play during a call."
    const val PREVIEW_NOTE = "Previews play on this phone only."
    fun count(n: Int) = "Sounds ($n)"
    fun play(name: String) = "Play $name"
    fun stop(name: String) = "Stop $name"
    fun deleteLabel(name: String) = "Delete $name"
    fun deleteTitle(name: String) = "Delete “$name”?"
}

/** The pages' nodes, for tests. */
object CommunityAssetsTags {
    const val EMOJI_UPLOAD = "emoji-upload"
    const val EMOJI_NAME = "emoji-name"
    const val EMOJI_SUBMIT = "emoji-submit"
    const val SOUND_ADD = "sound-add"
    const val SOUND_NAME = "sound-name"
    const val SOUND_EMOJI = "sound-emoji"
    const val SOUND_SUBMIT = "sound-submit"
    const val SOUND_PREVIEW_PICKED = "sound-preview-picked"
    fun emoji(id: String) = "emoji-$id"
    fun deleteEmoji(id: String) = "emoji-delete-$id"
    fun sound(id: String) = "sound-$id"
    fun previewSound(id: String) = "sound-preview-$id"
    fun deleteSound(id: String) = "sound-delete-$id"
}
