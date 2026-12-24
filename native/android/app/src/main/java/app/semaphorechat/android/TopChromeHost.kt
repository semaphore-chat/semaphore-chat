// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.PrejoinModel
import app.semaphorechat.android.screens.JoinFailureNotice
import app.semaphorechat.android.screens.selfQuality
import app.semaphorechat.android.screens.JoinFailureAlert
import app.semaphorechat.android.screens.pushToTalkButtonEnabled
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.kit.voice.IncomingCallBanner
import app.semaphorechat.android.screens.CallEndedNotice
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.UpdateBanner
import app.semaphorechat.android.screens.UpdateState
import app.semaphorechat.android.screens.busy
import app.semaphorechat.android.screens.callBarStatus
import app.semaphorechat.android.screens.micOff
import app.semaphorechat.android.screens.VoiceCallModel
import androidx.compose.foundation.layout.BoxScope

/** The call bar: in the top overlay on a phone (and outside the Lounge), under the list at Compact and Wide. */
@Composable
internal fun CallBarRow(current: VoiceCallModel, model: AppModel, voice: VoiceStore, onMute: () -> Unit) {
    CallBar(
        roomName = current.roomName,
        status = callBarStatus(current),
        muted = micOff(current),
        deafened = current.deafened,
        onMute = onMute,
        onDeafen = voice::toggleDeafen,
        onLeave = voice::leave,
        busy = current.status.busy(),
        onOpen = model::openCurrentCall,
        quality = current.selfQuality(),
        onPushToTalk = if (current.pushToTalk) voice::setPushToTalkHeld else null,
        pushToTalkHeld = current.pushToTalkHeld,
        pushToTalkEnabled = pushToTalkButtonEnabled(current),
        micAllowed = current.micAllowed,
        serverMuted = current.serverMuted,
        cameraOn = current.cameraOn,
        onFlipCamera = voice::switchCamera,
        onHold = current.onHold,
        onResume = voice::resumeHeld,
    )
}

/** What lies over the top of every screen: the call bar on a phone, the update row, a ringing call and notices. */
@Composable
internal fun BoxScope.TopChromeHost(
    model: AppModel,
    voice: VoiceStore,
    route: Route,
    callInSlot: Boolean,
    call: VoiceCallModel?,
    callRoom: CallRoomRef?,
    ring: Ring?,
    updates: UpdateController,
    prejoin: PrejoinModel?,
    joinError: JoinFailureNotice?,
    notice: String?,
    onCloseNotice: () -> Unit,
    onMute: () -> Unit,
    onDmCall: (String, String, Boolean) -> Unit,
) {
    val ended by voice.ended.collectOnMain()
    val downgraded by voice.micDowngraded.collectOnMain()
    val micUnpublished by voice.micUnpublished.collectOnMain()
    val updateState by updates.state.collectOnMain()
    val activity = LocalContext.current.findActivity()
    val updateRetry: () -> Unit = {
        val waiting = (updates.state.value as? UpdateState.Failed)?.update
        if (waiting != null) activity?.let { updates.beginInstall(it, waiting) } else updates.checkNow()
    }
    Column(
        // At Compact and Wide the Lounge's centre island starts after its left column: the
        // notices sit over the centre, not over the list and its call bar.
        modifier = Modifier.fillMaxWidth().safeDrawingPadding()
            .then(if (callInSlot) Modifier.padding(start = Tokens.Layout.Gutter + Tokens.Layout.LeftColumn + Tokens.Layout.Gutter) else Modifier)
            .padding(Tokens.Space.Md).align(Alignment.TopCenter),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        val current = call
        if (!callInSlot && callBarVisible(route, current) && current != null) {
            CallBarRow(current, model, voice, onMute)
        }
        // A newer release from the signed feed: a non-blocking row, on every screen but the
        // Updates section that has the same controls.
        if (!(route is Route.Settings && route.section == SettingsSection.Updates)) {
            UpdateBanner(
                state = updateState,
                onInstall = { update -> activity?.let { updates.beginInstall(it, update) } },
                onOpenSettings = { activity?.let(updates::requestInstallPermission) },
                onRetry = updateRetry,
            )
        }
        // A DM call ringing while the app is open: on every screen but its DM (whose header
        // prompt has it) and a call screen.
        ring?.let { ringing ->
            if (incomingBannerVisible(route, ringing.dmGroupId)) {
                IncomingCallBanner(
                    name = ringing.name,
                    isGroup = ringing.isGroup,
                    onJoin = { onDmCall(ringing.dmGroupId, ringing.name, false) },
                    onDecline = model::declineRing,
                    elsewhere = current?.roomName?.takeIf { callRoom != DmCallRef(ringing.dmGroupId) },
                    picture = ringing.picture,
                )
            }
        }
        // The mic foreground type was refused after the service started, or the mic could not be
        // published: the call listens.
        if (current != null && (downgraded || micUnpublished)) {
            Alert(AlertSeverity.Warning, "The microphone isn't available, so you're listening only.")
        }
        if (route !is Route.Voice && route !is Route.DmCall) {
            ended?.let { CallEndedNotice(it.model, onRetry = voice::retry, onDismiss = voice::dismissEnded) }
        }
        notice?.let { Alert(AlertSeverity.Warning, it, onClose = onCloseNotice) }
        // A join without the pre-join sheet (a DM call, a ring's Answer) fails here; one from the
        // sheet shows in the sheet.
        if (prejoin == null) {
            joinError?.let {
                JoinFailureAlert(it, onRetry = voice::retryJoin, onDetails = voice::openDetails, onDismiss = voice::dismissJoinError)
            }
        }
    }
}
