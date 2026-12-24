// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.runtime.remember
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.SettingsLayout
import app.semaphorechat.android.screens.Frame
import app.semaphorechat.android.screens.LocalFirstLevelBeside
import app.semaphorechat.android.screens.LocalSettingsGuard
import app.semaphorechat.android.screens.LocalSettingsRoute
import app.semaphorechat.android.screens.NavSection
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsGuard
import app.semaphorechat.android.screens.SettingsPaneText
import app.semaphorechat.android.screens.SettleDefaults
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.isFirstLevelSection
import app.semaphorechat.android.screens.phonePaneOf
import app.semaphorechat.android.screens.sectionOf
import app.semaphorechat.android.screens.settle
import uniffi.semaphore.SessionState

/**
 * Settings, community settings and the instance admin on [SettingsLayout]: the section list on the
 * left, the open page on the right at Compact and Wide; at a phone one of them, each drawn as it
 * always was. The same tree at every width, so a fold keeps the open section and what was typed.
 */
@Composable
fun SettingsPagesHost(
    model: AppModel,
    frame: Frame.SettingsPages,
    stack: List<Route>,
    updates: UpdateController?,
    openWeb: (String) -> Unit,
    callSlot: (@Composable () -> Unit)?,
) {
    val range = LocalWidthRange.current
    val guard = remember { SettingsGuard(stack = { model.navigator.stack.value }, back = model.navigator::popTo) }
    val list = frame.list
    val detail = frame.detail
    val nav = detail?.let(::sectionOf)
    val communityStore = (list as? Route.CommunitySettings)?.let { rememberCommunityAdmin(model, it.communityId) }
    val communityState = communityStore?.model?.collectOnMain()?.value
    val adminState by model.store.instanceAdmin.model.collectOnMain()
    // Opening settings beside nothing opens the first section the user may open.
    LaunchedEffect(stack, range, communityState?.rights, adminState.rights) {
        val defaults = SettleDefaults(
            communityRights = (list as? Route.CommunitySettings)?.let { c -> communityState?.rights?.let { mapOf(c.communityId to it) } }.orEmpty(),
            instanceRights = adminState.rights,
        )
        settle(stack, range, defaults)?.let { model.navigator.pushIf(stack, it) }
    }
    val firstLevel = isFirstLevelSection(stack, frame)
    // Your own profile, from the list's account card.
    var profileOpen by rememberSaveable { mutableStateOf(false) }
    val session by model.store.session.collectOnMain()
    val meId = (session as? SessionState.SignedIn)?.me?.id
    val openProfile = { profileOpen = true }
    SettingsLayout(
        nav = {
            when (list) {
                is Route.Settings -> SettingsHost(
                    model, list, updates, openWeb, selected = (nav as? NavSection.Settings)?.section, guard = guard, onOpenProfile = openProfile,
                )
                is Route.CommunitySettings -> CommunitySettingsHost(
                    model, list, store = requireNotNull(communityStore), selected = (nav as? NavSection.Community)?.section, guard = guard,
                )
                is Route.InstanceAdmin -> InstanceAdminHost(model, list, openWeb, selected = (nav as? NavSection.InstanceAdmin)?.section, guard = guard)
                else -> Unit
            }
        },
        navLabel = SettingsPaneText.SECTIONS,
        content = {
            if (detail != null) {
                CompositionLocalProvider(LocalSettingsGuard provides guard, LocalSettingsRoute provides detail, LocalFirstLevelBeside provides firstLevel) {
                    when (detail) {
                        is Route.Settings -> SettingsHost(model, detail, updates, openWeb)
                        is Route.CommunitySettings -> CommunitySettingsHost(model, detail, store = requireNotNull(communityStore))
                        is Route.InstanceAdmin -> InstanceAdminHost(model, detail, openWeb)
                        is Route.ChannelSettings -> ChannelSettingsHost(model, detail)
                        is Route.MentionGroupSettings -> MentionGroupSettingsHost(model, detail)
                        is Route.RoleSettings -> RoleSettingsHost(model, detail)
                        is Route.RoleMembers -> RoleMembersHost(model, detail)
                        is Route.MemberRoles -> MemberRolesHost(model, detail)
                        Route.PushSetup -> PushSetupHost(model)
                        Route.PushTroubleshoot -> PushTroubleshootHost(model)
                        Route.Licences -> LicencesHost(model)
                        else -> Unit
                    }
                }
            }
        },
        contentLabel = SettingsPaneText.PAGE,
        callSlot = callSlot,
        phonePane = phonePaneOf(frame),
        phoneContentBare = true,
        phonePaneTitles = false,
    )
    if (profileOpen && meId != null) {
        ProfileSheetHost(
            model,
            meId,
            communityId = null,
            dmOnline = null,
            format = rememberChatFormat(LocalContext.current),
            onClose = { profileOpen = false },
            onEditProfile = { openSectionFromSettings(model, guard, SettingsSection.Profile) },
        )
    }
}
