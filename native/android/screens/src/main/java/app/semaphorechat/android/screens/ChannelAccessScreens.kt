// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.ConfirmTone
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour

/** Test tags of the private channel and webhook pages (the device test finds them by these). */
object ChannelAccessTags {
    const val SEARCH = "members-search"
    const val WEBHOOK_NAME = "webhook-name"
    const val WEBHOOK_AVATAR = "webhook-avatar"
    const val WEBHOOK_CREATE = "webhook-create"
    const val SECRET = "webhook-secret"
    const val SECRET_COPY = "webhook-secret-copy"
    const val SECRET_DONE = "webhook-secret-done"
    fun privateChannel(id: String) = "private-channel-$id"
    fun member(id: String) = "member-$id"
    fun remove(id: String) = "member-remove-$id"
    fun candidate(id: String) = "candidate-$id"
    fun add(id: String) = "candidate-add-$id"
    fun webhook(id: String) = "webhook-$id"
    fun deleteWebhook(id: String) = "webhook-delete-$id"
}

@Composable
private fun PersonAvatar(person: PersonRow) =
    Avatar(person.name, colour = personColour(person.id), decorative = true, picture = person.avatarFileId)

// ----- Settings > Private channels -------------------------------------------------------------------

/** Settings > Private channels (the web's `PrivateChannelsSection`): each private channel opens its Members. */
@Composable
fun PrivateChannelsScreen(model: PrivateChannelsModel, onOpen: (String) -> Unit, onRetry: () -> Unit, onBack: () -> Unit) {
    SettingsFrame(CommunitySection.PrivateChannels.title, onBack) {
        Text(PrivateMembersText.PRIVATE_DESCRIPTION, tone = TextTone.Secondary)
        when (val channels = model.channels) {
            Load.Loading -> SectionSkeleton(ChannelText.LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                channels.message,
                title = ChannelText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, onRetry),
            )
            is Load.Ready -> {
                val hidden = channels.value.filter { it.isPrivate }
                if (hidden.isEmpty()) {
                    Card {
                        Text(PrivateMembersText.NO_PRIVATE, variant = TextVariant.Name)
                        Text(PrivateMembersText.NO_PRIVATE_BODY, tone = TextTone.Secondary)
                    }
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        hidden.forEach { channel ->
                            ListRow(
                                channel.name,
                                secondary = channel.type.label,
                                leading = { Icon(Icons.Lock, size = IconSize.Md) },
                                chevron = true,
                                onClick = { onOpen(channel.id) },
                                modifier = Modifier.testTag(ChannelAccessTags.privateChannel(channel.id)),
                            )
                        }
                    }
                }
            }
        }
    }
}

// ----- a private channel's Members ----------------------------------------------------------------------

/**
 * A private channel's Members (the web's `PrivateChannelsSection` panel; desktop's
 * `PrivateChannelsTab`): who is in it, each removable after a question, then Add members: a
 * search over the community's members who aren't in it yet, each with Add.
 */
@Composable
fun ChannelMembersScreen(model: ChannelMembersModel, actions: ChannelMembersActions, onBack: () -> Unit) {
    val label = channelLabel(model.channel)
    // The channel's name, once its list has loaded.
    SettingsFrame(if (model.channel.name.isEmpty()) ChannelText.MEMBERS else label, onBack) {
        Text(PrivateMembersText.description(label), tone = TextTone.Secondary)
        when (val members = model.members) {
            Load.Loading -> SectionSkeleton(PrivateMembersText.LOADING, rows = 3)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                members.message,
                title = PrivateMembersText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(PrivateMembersText.count(members.value.size)) {
                if (members.value.isEmpty()) {
                    Text(PrivateMembersText.EMPTY, tone = TextTone.Secondary)
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        members.value.forEach { person ->
                            ListRow(
                                person.name,
                                secondary = person.handle,
                                leading = { PersonAvatar(person) },
                                trailing = if (model.canRemove) {
                                    {
                                        IconButton(
                                            Icons.X,
                                            label = PrivateMembersText.removeLabel(person.name),
                                            onClick = { actions.onAskRemove(person) },
                                            size = ButtonSize.Sm,
                                            modifier = Modifier.testTag(ChannelAccessTags.remove(person.id)),
                                        )
                                    }
                                } else {
                                    null
                                },
                                modifier = Modifier.testTag(ChannelAccessTags.member(person.id)),
                            )
                        }
                    }
                }
            }
        }
        // Adding waits for the members: who can be added depends on them.
        if (model.canAdd && model.members is Load.Ready) SettingsGroup(PrivateMembersText.ADD) {
            TextField(
                model.query,
                actions.onQuery,
                label = PrivateMembersText.SEARCH,
                labelHidden = true,
                placeholder = PrivateMembersText.SEARCH_PLACEHOLDER,
                shape = TextFieldShape.Round,
                type = TextFieldType.Search,
                startIcon = Icons.Search,
                modifier = Modifier.testTag(ChannelAccessTags.SEARCH),
            )
            model.addError?.let { Alert(AlertSeverity.Danger, it) }
            Candidates(model, actions)
        }
    }
    val person = model.confirmRemove
    ConfirmDialog(
        open = person != null,
        title = PrivateMembersText.removeTitle(person?.name.orEmpty(), label),
        description = PrivateMembersText.REMOVE_BODY,
        confirmLabel = PrivateMembersText.REMOVE,
        onConfirm = actions.onConfirmRemove,
        onCancel = actions.onCancelRemove,
        busy = model.removing,
        error = model.removeError,
    )
}

@Composable
private fun Candidates(model: ChannelMembersModel, actions: ChannelMembersActions) {
    when (val candidates = model.candidates) {
        Load.Loading -> SectionSkeleton(PrivateMembersText.LOADING_COMMUNITY, rows = 2)
        is Load.Failed -> Alert(AlertSeverity.Danger, candidates.message, action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry))
        is Load.Ready -> {
            val all = candidates.value
            if (all.isEmpty()) {
                Text(if (model.query.isBlank()) PrivateMembersText.ALL_IN else PrivateMembersText.NO_MATCH, tone = TextTone.Secondary)
                if (model.truncated) Text(PrivateMembersText.TRUNCATED, variant = TextVariant.Meta, tone = TextTone.Secondary)
                return
            }
            val shown = all.take(ADD_CANDIDATES_SHOWN)
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                shown.forEach { person ->
                    val adding = person.id in model.adding
                    ListRow(
                        person.name,
                        secondary = person.handle,
                        leading = { PersonAvatar(person) },
                        trailing = {
                            Button(
                                PrivateMembersText.ADD_BUTTON,
                                onClick = { actions.onAdd(person) },
                                size = ButtonSize.Sm,
                                startIcon = Icons.Plus,
                                loading = adding,
                                modifier = Modifier.testTag(ChannelAccessTags.add(person.id)),
                            )
                        },
                        modifier = Modifier.testTag(ChannelAccessTags.candidate(person.id)),
                    )
                }
            }
            if (all.size > shown.size) {
                Text(PrivateMembersText.more(shown.size, all.size), variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            if (model.truncated) {
                Text(PrivateMembersText.TRUNCATED, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
        }
    }
}

// ----- a text channel's Webhooks -------------------------------------------------------------------------

/**
 * A text channel's Webhooks (the web's `ChannelWebhooksPanel`): Create webhook, the new one's URL
 * shown once with Copy URL and Done, then the channel's webhooks, each deletable after a question.
 * Leaving (Back or Done) with the URL never copied asks first.
 */
@Composable
fun WebhooksScreen(model: WebhooksModel, actions: WebhooksActions, onBack: () -> Unit) {
    SettingsFrame(
        title = ChannelText.WEBHOOKS,
        onBack = onBack,
        dirty = model.unsaved,
        onFlag = actions.onLeave,
    ) {
        // The channel's name, once its list has loaded.
        val label = if (model.channel.name.isEmpty()) "this channel" else channelLabel(model.channel)
        Text(WebhookText.description(label), tone = TextTone.Secondary)
        model.secret?.let { SecretCard(it, actions) }
        SettingsGroup(WebhookText.CREATE) {
            TextField(
                model.draft.name,
                { actions.onName(it.take(WEBHOOK_NAME_MAX + 20)) },
                label = WebhookText.NAME,
                placeholder = WebhookText.NAME_PLACEHOLDER,
                required = true,
                error = model.draft.nameError,
                enabled = !model.creating,
                modifier = Modifier.testTag(ChannelAccessTags.WEBHOOK_NAME),
            )
            TextField(
                model.draft.avatarUrl,
                actions.onAvatarUrl,
                label = WebhookText.AVATAR,
                placeholder = WebhookText.AVATAR_PLACEHOLDER,
                helper = WebhookText.AVATAR_HELPER,
                type = TextFieldType.Url,
                enabled = !model.creating,
                imeAction = ImeAction.Done,
                onImeAction = actions.onCreate,
                modifier = Modifier.testTag(ChannelAccessTags.WEBHOOK_AVATAR),
            )
            model.createError?.let { Alert(AlertSeverity.Danger, it) }
            Button(
                WebhookText.CREATE,
                onClick = actions.onCreate,
                variant = ButtonVariant.Primary,
                startIcon = Icons.Plus,
                loading = model.creating,
                fullWidth = true,
                modifier = Modifier.testTag(ChannelAccessTags.WEBHOOK_CREATE),
            )
        }
        when (val webhooks = model.webhooks) {
            Load.Loading -> SectionSkeleton(WebhookText.LOADING, rows = 2)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                webhooks.message,
                title = WebhookText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(WebhookText.count(webhooks.value.size)) {
                if (webhooks.value.isEmpty()) {
                    Text(WebhookText.EMPTY, tone = TextTone.Secondary)
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        webhooks.value.forEach { webhook ->
                            ListRow(
                                webhook.name,
                                secondary = webhook.created,
                                leading = { Avatar(webhook.name, colour = personColour(webhook.id), decorative = true) },
                                trailing = {
                                    IconButton(
                                        Icons.Trash2,
                                        label = WebhookText.deleteLabel(webhook.name),
                                        onClick = { actions.onAskDelete(webhook) },
                                        size = ButtonSize.Sm,
                                        modifier = Modifier.testTag(ChannelAccessTags.deleteWebhook(webhook.id)),
                                    )
                                },
                                modifier = Modifier.testTag(ChannelAccessTags.webhook(webhook.id)),
                            )
                        }
                    }
                }
            }
        }
    }
    ConfirmDialog(
        open = model.confirmClose,
        title = WebhookText.CLOSE_TITLE,
        description = WebhookText.CLOSE_BODY,
        confirmLabel = WebhookText.CLOSE,
        onConfirm = actions.onConfirmClose,
        onCancel = actions.onCancelClose,
        tone = ConfirmTone.Neutral,
    )
    val target = model.confirmDelete
    ConfirmDialog(
        open = target != null,
        title = WebhookText.deleteTitle(target?.name.orEmpty()),
        description = WebhookText.DELETE_BODY,
        confirmLabel = WebhookText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = model.deleting,
        error = model.deleteError,
    )
}

/** The new webhook's URL, once: Copy URL, then Done. */
@Composable
private fun SecretCard(secret: WebhookSecret, actions: WebhooksActions) {
    Card(modifier = Modifier.fillMaxWidth().testTag(ChannelAccessTags.SECRET)) {
        Alert(AlertSeverity.Warning, WebhookText.SECRET_BODY, title = WebhookText.SECRET_TITLE)
        Text(secret.name, variant = TextVariant.Name)
        Text(secret.url, variant = TextVariant.Meta)
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), modifier = Modifier.fillMaxWidth()) {
            Button(
                if (secret.copied) WebhookText.COPIED_LABEL else WebhookText.COPY,
                onClick = { actions.onCopy(secret.url) },
                variant = ButtonVariant.Primary,
                startIcon = if (secret.copied) Icons.Check else Icons.Copy,
                fullWidth = true,
                modifier = Modifier.weight(1f).testTag(ChannelAccessTags.SECRET_COPY),
            )
            Button(
                WebhookText.DONE,
                onClick = actions.onDone,
                variant = ButtonVariant.Ghost,
                fullWidth = true,
                modifier = Modifier.weight(1f).testTag(ChannelAccessTags.SECRET_DONE),
            )
        }
    }
}
