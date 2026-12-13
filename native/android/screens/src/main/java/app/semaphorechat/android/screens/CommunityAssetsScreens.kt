// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.chat.EmojiImage

// ----- Settings > Custom emoji ---------------------------------------------------------------------------

/**
 * Settings > Custom emoji (the web's `CustomEmojiSection`): Upload emoji opens the photo picker,
 * then a sheet names the picked image; below, the community's emoji, each deletable after a
 * question. Only someone with MANAGE_EMOJIS opens the page.
 */
@Composable
fun CustomEmojiScreen(model: CustomEmojiModel, actions: CustomEmojiActions, onBack: () -> Unit) {
    SettingsFrame(title = EmojiText.TITLE, onBack = onBack) {
        Text(EmojiText.DESCRIPTION, tone = TextTone.Secondary)
        if (model.canManage) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Button(
                    EmojiText.UPLOAD,
                    onClick = actions.onUpload,
                    variant = ButtonVariant.Primary,
                    startIcon = Icons.Upload,
                    fullWidth = true,
                    loading = model.picking,
                    modifier = Modifier.testTag(CommunityAssetsTags.EMOJI_UPLOAD),
                )
                Text(EmojiText.UPLOAD_HINT, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
        }
        // Also when a pick waited for the rights and they came without the right.
        model.pickError?.let { Alert(AlertSeverity.Danger, it) }
        when (val emojis = model.emojis) {
            Load.Loading -> SectionSkeleton(EmojiText.LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                emojis.message,
                title = EmojiText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(EmojiText.count(emojis.value.size)) {
                if (emojis.value.isEmpty()) {
                    Text(EmojiText.EMPTY, tone = TextTone.Secondary)
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        emojis.value.forEach { emoji -> EmojiRow(emoji, model.canManage, actions) }
                    }
                }
            }
        }
    }
    model.draft?.let { draft ->
        Sheet(open = true, onClose = actions.onCancelAdd, title = EmojiText.UPLOAD) {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md), verticalAlignment = Alignment.CenterVertically) {
                draft.picture?.let { Image(it, contentDescription = null, contentScale = ContentScale.Fit, modifier = Modifier.size(Tokens.Avatar.Xl)) }
                Column(Modifier.weight(1f)) {
                    Text(draft.fileName, variant = TextVariant.Name, truncate = true)
                    Text(fileSizeText(draft.sizeBytes), variant = TextVariant.Meta, tone = TextTone.Secondary)
                }
            }
            TextField(
                draft.name,
                { actions.onName(it.take(EmojiRules.NAME_MAX + 20)) },
                label = EmojiText.SHORTCODE,
                placeholder = EmojiText.SHORTCODE_PLACEHOLDER,
                helper = EmojiText.SHORTCODE_HELPER,
                error = draft.nameError,
                required = true,
                enabled = !model.adding,
                imeAction = ImeAction.Done,
                onImeAction = actions.onSubmit,
                modifier = Modifier.testTag(CommunityAssetsTags.EMOJI_NAME),
            )
            model.uploading?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
            model.addError?.let { Alert(AlertSeverity.Danger, it) }
            Button(
                EmojiText.UPLOAD,
                onClick = actions.onSubmit,
                variant = ButtonVariant.Primary,
                startIcon = Icons.Upload,
                loading = model.adding,
                fullWidth = true,
                modifier = Modifier.testTag(CommunityAssetsTags.EMOJI_SUBMIT),
            )
        }
    }
    val target = model.confirmDelete
    ConfirmDialog(
        open = target != null,
        title = EmojiText.deleteTitle(target?.name.orEmpty()),
        description = EmojiText.DELETE_BODY,
        confirmLabel = EmojiText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = model.deleting,
        error = model.deleteError,
    )
}

@Composable
private fun EmojiRow(emoji: EmojiItem, canManage: Boolean, actions: CustomEmojiActions) {
    ListRow(
        ":${emoji.name}:",
        secondary = emoji.addedBy?.let(EmojiText::addedBy),
        leading = { EmojiImage(emoji.fileId, Tokens.Avatar.Md) },
        trailing = if (canManage) {
            {
                IconButton(
                    Icons.Trash2,
                    label = EmojiText.deleteLabel(emoji.name),
                    onClick = { actions.onAskDelete(emoji) },
                    size = ButtonSize.Sm,
                    modifier = Modifier.testTag(CommunityAssetsTags.deleteEmoji(emoji.id)),
                )
            }
        } else {
            null
        },
        modifier = Modifier.testTag(CommunityAssetsTags.emoji(emoji.id)),
    )
}

// ----- Settings > Soundboard -----------------------------------------------------------------------------

/**
 * Settings > Soundboard (the web's `SoundboardSection`): Add sound opens the file picker, then a
 * sheet names the picked clip (with a Play to hear it first); below, the community's sounds, each
 * with Play and, for DELETE_SOUNDBOARD_SOUND, Delete after a question. A preview plays only on a
 * tap, on this phone only.
 */
@Composable
fun SoundboardScreen(model: SoundboardModel, actions: SoundboardActions, onBack: () -> Unit) {
    SettingsFrame(title = SoundText.TITLE, onBack = onBack) {
        Text(SoundText.DESCRIPTION, tone = TextTone.Secondary)
        if (model.canAdd) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Button(
                    SoundText.ADD,
                    onClick = actions.onAdd,
                    variant = ButtonVariant.Primary,
                    startIcon = Icons.Plus,
                    fullWidth = true,
                    loading = model.picking,
                    modifier = Modifier.testTag(CommunityAssetsTags.SOUND_ADD),
                )
                Text(SoundText.ADD_HINT, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
        }
        // Also when a pick waited for the rights and they came without the right.
        model.pickError?.let { Alert(AlertSeverity.Danger, it) }
        // Said on the page while the sheet is closed; the sheet says its own.
        if (model.draft == null) model.previewError?.let { Alert(AlertSeverity.Warning, it) }
        when (val sounds = model.sounds) {
            Load.Loading -> SectionSkeleton(SoundText.LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                sounds.message,
                title = SoundText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(SoundText.count(sounds.value.size)) {
                if (sounds.value.isEmpty()) {
                    Text(SoundText.EMPTY, tone = TextTone.Secondary)
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        sounds.value.forEach { sound -> SoundRow(sound, model.playing == sound.id, model.canDelete, actions) }
                    }
                    Text(SoundText.PREVIEW_NOTE, variant = TextVariant.Meta, tone = TextTone.Secondary)
                }
            }
        }
    }
    model.draft?.let { draft ->
        Sheet(open = true, onClose = actions.onCancelAdd, title = SoundText.ADD) {
            val playing = model.playing == SoundText.PICKED
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.FileMusic)
                Column(Modifier.weight(1f)) {
                    Text(draft.fileName, variant = TextVariant.Name, truncate = true)
                    Text(fileSizeText(draft.sizeBytes), variant = TextVariant.Meta, tone = TextTone.Secondary)
                }
                PlayButton(
                    playing,
                    label = if (playing) SoundText.stop(draft.fileName) else SoundText.play(draft.fileName),
                    onClick = { actions.onPreview(SoundText.PICKED) },
                    modifier = Modifier.testTag(CommunityAssetsTags.SOUND_PREVIEW_PICKED),
                )
            }
            model.previewError?.let { Alert(AlertSeverity.Warning, it) }
            TextField(
                draft.name,
                { actions.onName(it.take(SoundRules.NAME_MAX + 20)) },
                label = SoundText.NAME,
                placeholder = SoundText.NAME_PLACEHOLDER,
                error = draft.nameError,
                required = true,
                enabled = !model.adding,
                modifier = Modifier.testTag(CommunityAssetsTags.SOUND_NAME),
            )
            TextField(
                draft.emoji,
                { actions.onEmoji(SoundRules.capEmoji(it)) },
                label = SoundText.EMOJI,
                placeholder = SoundText.EMOJI_PLACEHOLDER,
                error = draft.emojiError,
                enabled = !model.adding,
                imeAction = ImeAction.Done,
                onImeAction = actions.onSubmit,
                modifier = Modifier.testTag(CommunityAssetsTags.SOUND_EMOJI),
            )
            model.uploading?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
            model.addError?.let { Alert(AlertSeverity.Danger, it) }
            Button(
                SoundText.UPLOAD,
                onClick = actions.onSubmit,
                variant = ButtonVariant.Primary,
                startIcon = Icons.Upload,
                loading = model.adding,
                fullWidth = true,
                modifier = Modifier.testTag(CommunityAssetsTags.SOUND_SUBMIT),
            )
        }
    }
    val target = model.confirmDelete
    ConfirmDialog(
        open = target != null,
        title = SoundText.deleteTitle(target?.name.orEmpty()),
        description = SoundText.DELETE_BODY,
        confirmLabel = SoundText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = model.deleting,
        error = model.deleteError,
    )
}

@Composable
private fun PlayButton(playing: Boolean, label: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    IconButton(
        if (playing) Icons.Pause else Icons.Play,
        label = label,
        onClick = onClick,
        size = ButtonSize.Sm,
        selected = playing,
        modifier = modifier,
    )
}

@Composable
private fun SoundRow(sound: SoundItem, playing: Boolean, canDelete: Boolean, actions: SoundboardActions) {
    ListRow(
        sound.name,
        leading = {
            Box(Modifier.size(Tokens.Avatar.Md), contentAlignment = Alignment.Center) {
                Text(sound.emoji ?: SoundText.NO_EMOJI, variant = TextVariant.Title)
            }
        },
        trailing = {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                PlayButton(
                    playing,
                    label = if (playing) SoundText.stop(sound.name) else SoundText.play(sound.name),
                    onClick = { actions.onPreview(sound.id) },
                    modifier = Modifier.testTag(CommunityAssetsTags.previewSound(sound.id)),
                )
                if (canDelete) {
                    IconButton(
                        Icons.Trash2,
                        label = SoundText.deleteLabel(sound.name),
                        onClick = { actions.onAskDelete(sound) },
                        size = ButtonSize.Sm,
                        modifier = Modifier.testTag(CommunityAssetsTags.deleteSound(sound.id)),
                    )
                }
            }
        },
        modifier = Modifier.testTag(CommunityAssetsTags.sound(sound.id)),
    )
}
