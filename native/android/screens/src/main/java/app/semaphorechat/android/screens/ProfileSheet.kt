// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.ProfileCover
import app.semaphorechat.android.kit.ProfileCoverSkeleton
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.roleColour
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/**
 * A person's profile as a bottom sheet (the native `ProfileModal`, the web's `UserProfileModal`,
 * Discord's mobile profile): the banner with the avatar and presence, the name, @username and
 * status, "About me", and in a community "Member since" and their roles. Then the actions: Message
 * on someone else's, Edit profile on your own, and [moreActions] after them (moderation, friends).
 * Its content scrolls, for a long "About me"; a long name wraps, as Discord's does.
 */
@Composable
fun ProfileSheet(
    open: Boolean,
    model: ProfileModel,
    actions: ProfileSheetActions,
    moreActions: (@Composable ColumnScope.() -> Unit)? = null,
) {
    Sheet(open = open, onClose = actions.onClose, title = ProfileText.TITLE, modifier = Modifier.testTag(ProfileText.SHEET_TAG)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            when (val state = model.state) {
                ProfileState.Loading -> ProfileSkeleton()
                ProfileState.NotFound -> Alert(
                    AlertSeverity.Info,
                    title = ProfileText.NOT_FOUND,
                    message = ProfileText.NOT_FOUND_BODY,
                    announce = false,
                )
                is ProfileState.Failed -> Alert(
                    AlertSeverity.Danger,
                    title = ProfileText.FAILED,
                    message = state.message,
                    action = AlertAction(ProfileText.TRY_AGAIN, actions.onRetry),
                )
                is ProfileState.Ready -> Profile(model, state.card, actions, moreActions)
            }
        }
    }
}

@Composable
private fun ProfileSkeleton() {
    // The loaded sheet's cover, then its name and handle: nothing moves when the profile lands.
    ProfileCoverSkeleton()
    Skeleton(SkeletonShape.TextLines(2))
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColumnScope.Profile(
    model: ProfileModel,
    card: ProfileCard,
    actions: ProfileSheetActions,
    moreActions: (@Composable ColumnScope.() -> Unit)?,
) {
    ProfileCover(
        card.name,
        colour = personColour(card.id),
        avatarFileId = card.avatarFileId,
        bannerFileId = card.bannerFileId,
        presence = presenceOf(model.online, model.idle),
    )
    Column(
        Modifier.semantics(mergeDescendants = true) {
            model.online?.let {
                stateDescription = when {
                    !it -> "offline"
                    model.idle -> "idle"
                    else -> "online"
                }
            }
        },
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs),
    ) {
        Text(card.name, variant = TextVariant.Title, heading = true)
        Text(ProfileText.username(card.username), variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
        profileLine(model, card)?.let { Text(it, tone = TextTone.Secondary) }
    }
    card.bio?.let { Section(ProfileText.ABOUT) { Text(it) } }
    model.memberSince?.let { Section(ProfileText.MEMBER_SINCE) { Text(it) } }
    if (model.roles.isNotEmpty()) {
        Section(ProfileText.ROLES) {
            // Highest first, wrapping onto more lines as Discord's do.
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            ) { model.roles.forEachIndexed { index, role -> Pill(role, dotColour = roleColour(model.roleColours.getOrNull(index))) } }
        }
    }
    if (card.isMe) {
        Button(ProfileText.EDIT, onClick = actions.onEdit, variant = ButtonVariant.Soft, startIcon = Icons.Pencil, fullWidth = true)
    } else {
        val message = model.message
        Button(
            ProfileText.MESSAGE,
            onClick = actions.onMessage,
            variant = ButtonVariant.Primary,
            startIcon = Icons.MessageSquare,
            fullWidth = true,
            loading = message == MessagePhase.Working,
        )
        if (message is MessagePhase.Failed) {
            Alert(AlertSeverity.Danger, title = ProfileText.MESSAGE_FAILED, message = message.message)
        }
        moreActions?.invoke(this)
    }
}

@Composable
private fun Section(title: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        Text(title, variant = TextVariant.Section, tone = TextTone.Secondary, heading = true)
        content()
    }
}
