// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.AppearanceActions
import app.semaphorechat.android.screens.AppearanceScreen
import app.semaphorechat.android.screens.NotificationsActions
import app.semaphorechat.android.screens.NotificationsScreen
import app.semaphorechat.android.screens.Picture
import app.semaphorechat.android.screens.PictureRules
import app.semaphorechat.android.screens.ProfileActions
import app.semaphorechat.android.screens.ProfileScreen
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SessionsActions
import app.semaphorechat.android.screens.SessionsScreen
import app.semaphorechat.android.screens.SettingsAccount
import app.semaphorechat.android.screens.SettingsListScreen
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.SignOutDialog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.semaphore.SessionState

/**
 * The settings screen on top: the list, or a section over it. A section is read from core only
 * while it is shown (the store's [SettingsStore.open] and [SettingsStore.close]).
 */
@Composable
fun SettingsHost(model: AppModel, route: Route.Settings) {
    val settings = model.store.settings
    val section = route.section
    if (section == null) {
        val session by model.store.session.collectOnMain()
        val me = (session as? SessionState.SignedIn)?.me
        SettingsListScreen(
            account = me?.let { SettingsAccount(it.id, personName(it), it.username) },
            onBack = model::back,
            onOpen = model::openSettingsSection,
            onSignOut = model.signOut::ask,
        )
        return
    }
    DisposableEffect(section) {
        settings.open(section)
        // A rotation disposes this effect too: hide rather than close, so the draft survives it.
        onDispose { settings.hide(section) }
    }
    when (section) {
        SettingsSection.Notifications -> {
            val form by settings.notifications.form.collectOnMain()
            val actions = remember(settings) {
                NotificationsActions(
                    onChange = settings.notifications::change,
                    onReset = settings.notifications::discard,
                    onSave = settings.notifications::save,
                    onRetry = model.store::retry,
                    onFlag = settings.notifications::flag,
                )
            }
            NotificationsScreen(form, actions, onBack = model::back)
        }
        SettingsSection.Appearance -> {
            val appearance by model.store.appearance.collectOnMain()
            val systemDark = isSystemInDarkTheme()
            val actions = remember(settings) {
                AppearanceActions(
                    onMode = settings.appearance::setMode,
                    onMatchSystem = settings.appearance::setMatchSystem,
                    onColour = settings.appearance::setColour,
                    onIntensity = settings.appearance::setIntensity,
                )
            }
            AppearanceScreen(appearanceModel(appearance, systemDark), actions, onBack = model::back)
        }
        SettingsSection.Sessions -> {
            val sessions by settings.sessions.model.collectOnMain()
            val actions = remember(settings) {
                SessionsActions(
                    onAskRevoke = settings.sessions::askRevoke,
                    onAskRevokeOthers = settings.sessions::askRevokeOthers,
                    onConfirm = settings.sessions::confirm,
                    onCancel = settings.sessions::cancel,
                    onDismissNotice = settings.sessions::dismissNotice,
                    onRetry = model.store::retry,
                )
            }
            SessionsScreen(sessions, actions, onBack = model::back)
        }
        SettingsSection.Profile -> ProfileHost(model)
    }
}

/** The profile section, with the system's image picker behind Change avatar and Change banner. */
@Composable
private fun ProfileHost(model: AppModel) {
    val profile = model.store.settings.profile
    val form by profile.form.collectOnMain()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var picking by remember { mutableStateOf(Picture.Avatar) }
    // The system's photo picker: no storage permission, one content URI, read only on Save.
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri: Uri? ->
        if (uri != null) {
            val picture = picking
            scope.launch(UiDispatcher) {
                val file = withContext(Dispatchers.IO) { runCatching { pickedFile(context.contentResolver, uri, PictureRules.MAX_BYTES) }.getOrNull() }
                if (file != null) profile.pick(picture, file)
            }
        }
    }
    val actions = remember(profile) {
        ProfileActions(
            onChange = profile::change,
            onPick = {
                picking = it
                pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
            },
            onRemove = profile::remove,
            onReset = profile::discard,
            onSave = profile::save,
            onRetry = model.store::retry,
            onFlag = profile::flag,
        )
    }
    ProfileScreen(form, actions, onBack = model::back)
}

/** The Sign out confirm, over every screen that offers Sign out… (draw it after the screens). */
@Composable
fun SignOutHost(model: AppModel) {
    val phase by model.signOut.phase.collectOnMain()
    SignOutDialog(phase, onConfirm = model.signOut::confirm, onCancel = model.signOut::cancel)
}
