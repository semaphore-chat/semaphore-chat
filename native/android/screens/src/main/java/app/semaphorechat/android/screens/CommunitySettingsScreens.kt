// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.ConfirmPhrase
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.ProfileCover
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour

object CommunitySettingsTags {
    /** The community menu's sheet, once the user's rights there are known. */
    const val MENU_READY = "community-menu-ready"
    const val MENU = "community-menu-sheet"
    const val MENU_INVITE = "community-invite"
    const val MENU_SETTINGS = "community-settings"
    const val MENU_CREATE_CHANNEL = "community-create-channel"
    const val LIST = "community-settings-list"
    const val INVITE_SHEET = "invite-sheet"
    const val INVITE_LINK = "invite-link"
    const val INVITE_COPY = "invite-copy"
    const val INVITE_SHARE = "invite-share"
    const val INVITE_CREATE_NEW = "invite-create-new"
    const val INVITES_CREATE = "invites-create"
    const val INVITE_DELETE = "invite-delete"
    const val OVERVIEW_NAME = "community-overview-name"
    const val OVERVIEW_DESCRIPTION = "community-overview-description"
    const val DELETE_COMMUNITY = "community-delete"
    const val MENU_MARK_READ = "community-menu-mark-read"
    const val MENU_NOTIFICATIONS = "community-menu-notifications"
    fun section(section: CommunitySection) = "community-section-${section.name}"
    fun invite(code: String) = "invite-row-$code"
}

/**
 * The community menu's rows above Leave community: Mark all as read, Notification settings, Invite
 * people, Create channel, Entrance sound, then Community settings. The first two need no rights.
 */
@Composable
internal fun CommunityMenuRows(menu: CommunityMenuModel, actions: CommunityMenuActions, close: () -> Unit) {
    actions.onMarkRead?.let { markRead ->
        ListRow(
            LoungeText.MARK_ALL_READ,
            leading = { Icon(Icons.Check, size = IconSize.Md) },
            onClick = {
                close()
                markRead()
            },
            modifier = Modifier.testTag(CommunitySettingsTags.MENU_MARK_READ),
        )
    }
    actions.onNotifications?.let { notifications ->
        ListRow(
            LoungeText.NOTIFICATION_SETTINGS,
            leading = { Icon(Icons.Bell, size = IconSize.Md) },
            chevron = true,
            onClick = {
                close()
                notifications()
            },
            modifier = Modifier.testTag(CommunitySettingsTags.MENU_NOTIFICATIONS),
        )
    }
    val invite = actions.onInvite
    if (menu.invite && invite != null) {
        ListRow(
            InviteText.INVITE,
            leading = { Icon(Icons.UserPlus, size = IconSize.Md) },
            onClick = {
                close()
                invite()
            },
            modifier = Modifier.testTag(CommunitySettingsTags.MENU_INVITE),
        )
    }
    val create = actions.onCreateChannel
    if (menu.createChannel && create != null) {
        ListRow(
            ChannelText.CREATE,
            leading = { Icon(Icons.Plus, size = IconSize.Md) },
            onClick = {
                close()
                create()
            },
            modifier = Modifier.testTag(CommunitySettingsTags.MENU_CREATE_CHANNEL),
        )
    }
    // For every member, rights or not.
    actions.entrance?.let { entrance ->
        ListRow(
            entrance.label,
            leading = { Icon(Icons.Volume2, size = IconSize.Md) },
            onClick = {
                close()
                entrance.onClick()
            },
            modifier = Modifier.testTag(EntranceSoundTags.MENU),
        )
    }
    val settings = actions.onSettings
    if (menu.settings && settings != null) {
        ListRow(
            InviteText.SETTINGS,
            leading = { Icon(Icons.Settings, size = IconSize.Md) },
            chevron = true,
            onClick = {
                close()
                settings()
            },
            modifier = Modifier.testTag(CommunitySettingsTags.MENU_SETTINGS),
        )
    }
}

// ----- Invite people -------------------------------------------------------------------------------

/**
 * Invite people: on open a link (my newest default one if it is still good, else a new one),
 * Copy and Share, and the options. Changing them offers "Create new link"; the shown link stays
 * until the new one lands.
 */
@Composable
fun InviteSheet(open: Boolean, model: InviteSheetModel, actions: InviteSheetActions, onClose: () -> Unit) {
    Sheet(
        open = open,
        onClose = onClose,
        // Short: a phone's sheet title truncates, and the menu it came from named the community.
        title = InviteText.INVITE,
        modifier = Modifier.testTag(CommunitySettingsTags.INVITE_SHEET),
    ) {
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            when (val link = model.link) {
                InviteLinkState.Making -> Card {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                        Spinner()
                        Text(InviteText.MAKING, tone = TextTone.Secondary)
                    }
                }
                is InviteLinkState.Failed -> Alert(
                    AlertSeverity.Danger,
                    link.message,
                    title = InviteText.CREATE_FAILED,
                    action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
                )
                is InviteLinkState.Ready -> LinkCard(link, actions)
            }
            model.error?.let { Alert(AlertSeverity.Danger, it, title = InviteText.CREATE_FAILED) }
            Option(InviteText.EXPIRES) {
                SelectField(
                    value = model.options.expiry.name,
                    onValueChange = { picked -> actions.onOptions(model.options.copy(expiry = InviteExpiry.valueOf(picked))) },
                    options = InviteExpiry.entries.map { SelectOption(it.name, it.label) },
                    label = InviteText.EXPIRES,
                    modifier = Modifier.testTag("invite-expiry"),
                )
            }
            Option(InviteText.MAX_USES) {
                SelectField(
                    value = model.options.maxUses.name,
                    onValueChange = { picked -> actions.onOptions(model.options.copy(maxUses = InviteMaxUses.valueOf(picked))) },
                    options = InviteMaxUses.entries.map { SelectOption(it.name, it.label) },
                    label = InviteText.MAX_USES,
                    modifier = Modifier.testTag("invite-max-uses"),
                )
            }
            if (model.changed) {
                Button(
                    InviteText.CREATE_NEW,
                    onClick = actions.onCreateNew,
                    variant = ButtonVariant.Primary,
                    loading = model.making,
                    fullWidth = true,
                    modifier = Modifier.testTag(CommunitySettingsTags.INVITE_CREATE_NEW),
                )
            }
        }
    }
}

/** A labelled option: its name, then its picker at the row's end. */
@Composable
private fun Option(label: String, field: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        Box(Modifier.weight(1f)) { Text(label) }
        field()
    }
}

@Composable
private fun LinkCard(link: InviteLinkState.Ready, actions: InviteSheetActions) {
    Card {
        Text(InviteText.LINK, variant = TextVariant.Meta, tone = TextTone.Secondary)
        Text(
            link.link ?: InviteText.NO_LINK,
            modifier = Modifier.testTag(CommunitySettingsTags.INVITE_LINK),
            tone = if (link.link == null) TextTone.Secondary else TextTone.Default,
        )
        val url = link.link ?: return@Card
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), modifier = Modifier.fillMaxWidth()) {
            Button(
                InviteText.COPY,
                onClick = { actions.onCopy(url) },
                variant = ButtonVariant.Primary,
                startIcon = Icons.Copy,
                modifier = Modifier.weight(1f).testTag(CommunitySettingsTags.INVITE_COPY),
            )
            Button(
                InviteText.SHARE,
                onClick = { actions.onShare(url) },
                startIcon = Icons.Share2,
                modifier = Modifier.weight(1f).testTag(CommunitySettingsTags.INVITE_SHARE),
            )
        }
    }
}

// ----- the settings list ---------------------------------------------------------------------------

/** Community settings on a phone: Back, the community's name, then a row per section the user may open. */
@Composable
fun CommunitySettingsListScreen(
    community: String,
    sections: List<CommunitySection>?,
    onOpen: (CommunitySection) -> Unit,
    onBack: () -> Unit,
    /** The section open beside the list (Compact and Wide): its row is the selected one. */
    selected: CommunitySection? = null,
) {
    SettingsFrame(community.ifBlank { InviteText.SETTINGS }, onBack) {
        if (sections == null) {
            Column(
                modifier = Modifier.semantics { contentDescription = InviteText.SETTINGS },
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
            ) { repeat(2) { Skeleton(SkeletonShape.TextLines(1)) } }
            return@SettingsFrame
        }
        Column(Modifier.testTag(CommunitySettingsTags.LIST), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            sections.forEach { section ->
                ListRow(
                    section.title,
                    size = ListRowSize.Lg,
                    leading = { Icon(section.icon(), size = IconSize.Md) },
                    chevron = true,
                    selected = section == selected,
                    onClick = { onOpen(section) },
                    modifier = Modifier.testTag(CommunitySettingsTags.section(section)),
                )
            }
        }
    }
}

private fun CommunitySection.icon() = when (this) {
    CommunitySection.Overview -> Icons.Info
    CommunitySection.Invites -> Icons.Link
    CommunitySection.Channels -> Icons.Hash
    CommunitySection.PrivateChannels -> Icons.Lock
    CommunitySection.Roles -> Icons.ShieldUser
    CommunitySection.CustomEmoji -> Icons.Smile
    CommunitySection.Soundboard -> Icons.Volume2
    CommunitySection.Members -> Icons.Users
    CommunitySection.MentionGroups -> Icons.AtSign
    CommunitySection.Moderation -> Icons.Shield
}

// ----- Invites -------------------------------------------------------------------------------------

/**
 * Settings > Invites: Create invite (the Invite people sheet), then every invite of the
 * community's this user may see, newest first. A row's tap opens Copy link, Share and, where the
 * server allows, Delete invite.
 */
@Composable
fun InvitesScreen(model: InvitesPageModel, actions: InvitesPageActions, onBack: () -> Unit) {
    SettingsFrame(CommunitySection.Invites.title, onBack) {
        Text(InviteText.DESCRIPTION, tone = TextTone.Secondary)
        Button(
            InviteText.CREATE,
            onClick = actions.onCreate,
            variant = ButtonVariant.Primary,
            startIcon = Icons.Plus,
            fullWidth = true,
            modifier = Modifier.testTag(CommunitySettingsTags.INVITES_CREATE),
        )
        model.custom?.let { CustomLinkCard(it, actions.custom) }
        when (val invites = model.invites) {
            Load.Loading -> Column(
                modifier = Modifier.semantics { contentDescription = InviteText.LOADING },
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
            ) { repeat(3) { Skeleton(SkeletonShape.TextLines(2)) } }
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                invites.message,
                title = InviteText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> InviteList(invites.value, actions)
        }
    }
    InviteRowSheet(model.open, actions)
    model.custom?.let { CustomLinkOverlays(it, actions.custom) }
    ConfirmDialog(
        open = model.confirmDelete != null,
        title = InviteText.DELETE_TITLE,
        description = InviteText.DELETE_BODY,
        confirmLabel = InviteText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = model.deleting,
        error = model.deleteError,
    )
}

@Composable
private fun InviteList(rows: List<InviteRowModel>, actions: InvitesPageActions) {
    SettingsGroup(InviteText.count(rows.size)) {
        if (rows.isEmpty()) {
            Card {
                Text(InviteText.EMPTY, variant = TextVariant.Name)
                Text(InviteText.EMPTY_BODY, tone = TextTone.Secondary)
            }
            return@SettingsGroup
        }
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            rows.forEach { row -> InviteCard(row, onClick = { actions.onOpen(row) }) }
        }
    }
}

@Composable
private fun InviteCard(row: InviteRowModel, onClick: () -> Unit) {
    Card(onClick = onClick, modifier = Modifier.fillMaxWidth().testTag(CommunitySettingsTags.invite(row.code))) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Icon(Icons.Link, size = IconSize.Md)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    Box(Modifier.weight(1f, fill = false)) { Text(row.code, variant = TextVariant.Name, truncate = true) }
                    Pill(row.status.label, tone = row.status.tone, small = true)
                }
                Text(row.details, variant = TextVariant.Meta, tone = TextTone.Secondary)
                Text(row.createdBy, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            Icon(Icons.EllipsisVertical, size = IconSize.Md)
        }
    }
}

/** A row's actions: Copy link, Share and, where allowed, Delete invite. */
@Composable
private fun InviteRowSheet(row: InviteRowModel?, actions: InvitesPageActions) {
    Sheet(open = row != null, onClose = { actions.onOpen(null) }, title = row?.code.orEmpty()) {
        if (row == null) return@Sheet
        val link = row.link
        if (link != null) {
            ListRow(
                InviteText.COPY,
                leading = { Icon(Icons.Copy, size = IconSize.Md) },
                onClick = {
                    actions.onOpen(null)
                    actions.onCopy(link)
                },
                modifier = Modifier.testTag(CommunitySettingsTags.INVITE_COPY),
            )
            ListRow(
                InviteText.SHARE,
                leading = { Icon(Icons.Share2, size = IconSize.Md) },
                onClick = {
                    actions.onOpen(null)
                    actions.onShare(link)
                },
                modifier = Modifier.testTag(CommunitySettingsTags.INVITE_SHARE),
            )
        }
        if (row.deletable) {
            Button(
                InviteText.DELETE,
                onClick = {
                    actions.onOpen(null)
                    actions.onAskDelete(row)
                },
                variant = ButtonVariant.QuietDanger,
                startIcon = Icons.Trash2,
                fullWidth = true,
                modifier = Modifier.testTag(CommunitySettingsTags.INVITE_DELETE),
            )
        }
    }
}

// ----- Overview ------------------------------------------------------------------------------------

/**
 * Settings > Overview: the community's name, description, icon and banner as a draft over the
 * saved ones, with the unsaved-changes bar (as Settings > Profile), then Delete community for
 * whoever may. Without UPDATE_COMMUNITY the fields show disabled, with why.
 */
@Composable
fun OverviewScreen(form: Load<OverviewForm>, actions: OverviewActions, onBack: () -> Unit) {
    val ready = (form as? Load.Ready)?.value
    SettingsFrame(
        title = CommunitySection.Overview.title,
        onBack = onBack,
        dirty = ready?.dirty == true,
        onFlag = actions.onFlag,
        bar = ready?.takeIf { it.dirty }?.let { current ->
            {
                val invalid = current.errors.isNotEmpty()
                UnsavedBar(
                    text = current.saveError ?: when {
                        invalid -> SettingsText.FIX_FIELDS
                        current.uploading != null -> current.uploading
                        current.flagged -> SettingsText.CAREFUL
                        else -> SettingsText.unsaved(current.changes)
                    },
                    danger = current.saveError != null || invalid || current.flagged,
                    saving = current.saving,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                )
            }
        },
    ) {
        when (form) {
            Load.Loading -> SectionSkeleton(OverviewText.LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                OverviewText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> {
                form.value.notice?.let { Alert(AlertSeverity.Success, it) }
                OverviewFields(form.value, actions)
            }
        }
    }
    val delete = ready?.delete
    ConfirmDialog(
        open = delete != null,
        title = OverviewText.deleteTitle(ready?.name.orEmpty()),
        description = OverviewText.deleteBody(ready?.name.orEmpty()),
        confirmLabel = OverviewText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = delete?.busy == true,
        error = delete?.error,
        phrase = ConfirmPhrase(ready?.name.orEmpty(), delete?.typed.orEmpty(), actions.onTyped, OverviewText.PHRASE_LABEL),
    )
}

@Composable
private fun OverviewFields(form: OverviewForm, actions: OverviewActions) {
    val editable = form.canEdit && !form.saving
    Text(OverviewText.DESCRIPTION, tone = TextTone.Secondary)
    if (!form.canEdit) Alert(AlertSeverity.Info, OverviewText.NO_EDIT)
    SettingsGroup(OverviewText.PREVIEW) {
        // What Save would leave of the saved pictures; a picked one is named under its picker.
        ProfileCover(
            form.draft.name.trim().ifEmpty { form.name },
            colour = personColour(form.id),
            avatarFileId = form.iconFileId.takeIf { form.icon.kind == PictureKind.Keep },
            bannerFileId = form.bannerFileId.takeIf { form.banner.kind == PictureKind.Keep },
        )
    }
    if (form.canEdit) {
        SettingsGroup(OverviewText.ICON) {
            PicturePicker(Picture.Avatar, form.icon, form.iconProblem, editable, actions.onPick, actions.onRemove, avatarName = "icon")
        }
        SettingsGroup(OverviewText.BANNER) {
            PicturePicker(Picture.Banner, form.banner, form.bannerProblem, editable, actions.onPick, actions.onRemove)
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
        TextField(
            form.draft.name,
            { actions.onChange(OverviewField.Name, it.take(CommunityLimits.NAME)) },
            label = OverviewText.NAME,
            required = true,
            error = form.errors[OverviewField.Name],
            enabled = editable,
            modifier = Modifier.testTag(CommunitySettingsTags.OVERVIEW_NAME),
        )
        TextField(
            form.draft.description,
            { actions.onChange(OverviewField.Description, it.take(CommunityLimits.DESCRIPTION)) },
            label = OverviewText.ABOUT,
            placeholder = OverviewText.ABOUT_PLACEHOLDER,
            helper = "${form.draft.description.trim().length}/${CommunityLimits.DESCRIPTION}",
            error = form.errors[OverviewField.Description],
            enabled = editable,
            lines = 4,
            modifier = Modifier.testTag(CommunitySettingsTags.OVERVIEW_DESCRIPTION),
        )
    }
    if (form.canDelete) {
        SettingsGroup(OverviewText.DANGER) {
            Card {
                Text(OverviewText.DANGER_BODY, tone = TextTone.Secondary)
                Button(
                    OverviewText.DELETE,
                    onClick = actions.onAskDelete,
                    variant = ButtonVariant.Danger,
                    startIcon = Icons.Trash2,
                    enabled = !form.saving,
                    modifier = Modifier.testTag(CommunitySettingsTags.DELETE_COMMUNITY),
                )
            }
        }
    }
}

