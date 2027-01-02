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
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.ControlAction
import app.semaphorechat.android.screens.ControlState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import app.semaphorechat.android.screens.NewSignInNotice
import app.semaphorechat.android.screens.ShellConnectionLine
import app.semaphorechat.android.screens.SignInNotSavedNotice
import app.semaphorechat.android.screens.TopChromeLayout
import app.semaphorechat.android.screens.settledConnection
import app.semaphorechat.android.screens.shellConnection
import app.semaphorechat.android.screens.updateRowShown
import uniffi.semaphore.SessionState
import uniffi.semaphore.newSignInWarning
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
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
import app.semaphorechat.android.screens.UpdateUploadDialog
import app.semaphorechat.android.screens.busy
import app.semaphorechat.android.screens.callBarStatus
import app.semaphorechat.android.screens.micOff
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.screens.ReplayNotices

@Composable
internal fun CallBarRow(current: VoiceCallModel, model: AppModel, voice: VoiceStore, onMute: () -> Unit) {
    CallBarRow(
        current,
        onMute = onMute,
        onOpen = model::openCurrentCall,
        onDeafen = voice::toggleDeafen,
        onLeave = voice::leave,
        onPushToTalk = voice::setPushToTalkHeld,
        onFlipCamera = voice::switchCamera,
        onResume = voice::resumeHeld,
    )
}

/** The call bar: in the top overlay on a phone (and outside the Lounge), under the list at Compact and Wide. */
@Composable
internal fun CallBarRow(
    current: VoiceCallModel,
    onMute: () -> Unit,
    onOpen: () -> Unit,
    onDeafen: () -> Unit,
    onLeave: () -> Unit,
    onPushToTalk: (Boolean) -> Unit,
    onFlipCamera: () -> Unit,
    onResume: () -> Unit,
) {
    val mic = current.controls.mic
    // While joining or answering the bar's Mute stays a mute for the call about to start; core's
    // buttons say only Leave works, which holds on the call page.
    val joiningMute = current.status == CallStatus.Connecting && !current.pushToTalk && !current.serverMuted
    CallBar(
        roomName = current.roomName,
        status = callBarStatus(current),
        // A failed mic is struck here as on the call page, whatever the engine's mute says yet.
        muted = micOff(current) || mic.state == ControlState.Failed,
        deafened = current.deafened,
        onMute = onMute,
        onDeafen = onDeafen,
        onLeave = onLeave,
        busy = current.status.busy(),
        onOpen = onOpen,
        quality = current.selfQuality(),
        onPushToTalk = if (mic.action == ControlAction.Hold) onPushToTalk else null,
        pushToTalkHeld = current.pushToTalkHeld,
        micLabel = mic.label.takeUnless { joiningMute },
        micEnabled = joiningMute || mic.enabled,
        micSays = mic.says.takeUnless { joiningMute },
        cameraOn = current.cameraOn,
        onFlipCamera = onFlipCamera,
        onHold = current.onHold,
        onResume = onResume,
    )
}

/**
 * The page ([content]) under what is app-wide: a ringing call, a join error, the call bar on a
 * phone, the update row, the connection line and notices; [sheets] go over all of it.
 */
@Composable
internal fun TopChromeHost(
    model: AppModel,
    voice: VoiceStore,
    route: Route,
    /** The page whose own ring prompt stands in for the banner ([SidePanelWiring.ringRoute]). */
    ringRoute: Route = route,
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
    sheets: @Composable () -> Unit,
    accountNotices: AccountNoticeStore? = SemaphoreHost.current()?.accountNotices,
    content: @Composable () -> Unit,
) {
    val ended by voice.ended.collectOnMain()
    val downgraded by voice.micDowngraded.collectOnMain()
    val micUnpublished by voice.micUnpublished.collectOnMain()
    val updateState by updates.state.collectOnMain()
    val dismissedUpdate by updates.dismissed.collectOnMain()
    val uploadQuestion by updates.uploadQuestion.collectOnMain()
    val connection by model.store.connection.collectOnMain()
    val activity = LocalContext.current.findActivity()
    val updateRetry: () -> Unit = {
        val waiting = (updates.state.value as? UpdateState.Failed)?.update
        if (waiting != null) activity?.let { updates.beginInstall(it, waiting) } else updates.checkNow()
    }
    val bar: @Composable () -> Unit = {
        val current = call
        if (!callInSlot && callBarVisible(route, current) && current != null) {
            CallBarRow(current, model, voice, onMute)
        }
    }
    val chrome: @Composable () -> Unit = {
        val current = call
        ShellConnectionLine(shellConnection(route, settledConnection(connection.toChat())))
        // A newer release from the signed feed: a non-blocking row, on every screen but the
        // Updates section that has the same controls.
        if (!(route is Route.Settings && route.section == SettingsSection.Updates) &&
            updateRowShown(updateState, dismissedUpdate, inCall = current != null)
        ) {
            UpdateBanner(
                state = updateState,
                onInstall = { update -> activity?.let { updates.beginInstall(it, update) } },
                onOpenSettings = { activity?.let(updates::requestInstallPermission) },
                onRetry = updateRetry,
                onClose = updates::dismiss,
            )
        }
        accountNotices?.let { AccountNotices(model, it, route) }
        E2eeNoticeRows(model)
        // The mic foreground type was refused after the service started, or the mic could not be
        // published: the call listens. The call page says so under its buttons.
        if (current != null && (downgraded || micUnpublished) && route !is Route.Voice && route !is Route.DmCall) {
            Alert(AlertSeverity.Warning, "The microphone isn't available, so you're listening only.")
        }
        if (route !is Route.Voice && route !is Route.DmCall) {
            ended?.let { CallEndedNotice(it.model, onRetry = voice::retry, onDismiss = voice::dismissEnded) }
        }
        notice?.let { Alert(AlertSeverity.Warning, it, onClose = onCloseNotice) }
    }
    // What still shows over a fullscreen share or the media viewer.
    val urgent: @Composable () -> Unit = {
        val current = call
        // A DM call ringing while the app is open: on every screen but its DM (whose header
        // prompt has it) and a call screen.
        ring?.let { ringing ->
            if (incomingBannerVisible(ringRoute, ringing.dmGroupId)) {
                IncomingCallBanner(
                    name = ringing.name,
                    isGroup = ringing.isGroup,
                    onJoin = { onDmCall(ringing.dmGroupId, ringing.name, false) },
                    onDecline = model::declineRing,
                    elsewhere = current?.roomName?.takeIf { callRoom != DmCallRef(ringing.dmGroupId) }
                        ?: ringing.callElsewhere,
                    picture = ringing.picture,
                )
            }
        }
        // A join without the pre-join sheet (a DM call, a ring's Answer) fails here; one from the
        // sheet shows in the sheet.
        if (prejoin == null) {
            joinError?.let {
                JoinFailureAlert(it, onRetry = voice::retryJoin, onDetails = voice::openDetails, onDismiss = voice::dismissJoinError)
            }
        }
    }
    // Who keeps the call's voices for a replay, on every screen until dismissed.
    val notice: @Composable (Boolean) -> Unit = { short ->
        call?.let {
            ReplayNotices(
                it.replayNotices,
                it.replayLine,
                onSettings = {
                    model.openSettings()
                    model.openSettingsSection(SettingsSection.Privacy)
                },
                onDismiss = voice::dismissReplayNotices,
                short = short,
            )
        }
    }
    TopChromeLayout(chrome, urgent, over = sheets, bar = bar, notice = notice, content = content)
    UpdateUploadDialog(
        uploadQuestion,
        onInstall = { activity?.let(updates::confirmInstall) },
        onCancel = updates::cancelInstall,
    )
}

@Composable
private fun AccountNotices(model: AppModel, notices: AccountNoticeStore, route: Route) {
    val signIns by notices.newSignIns.collectOnMain()
    val notSaved by notices.signInNotSaved.collectOnMain()
    val session by model.store.session.collectOnMain()
    val userId = (session as? SessionState.SignedIn)?.me?.id
    signIns[userId]?.let { signIn ->
        NewSignInNotice(
            message = remember(signIn) { newSignInWarning(signIn.ipAddress, signIn.providerLinked) },
            onReview = {
                notices.dismissSignIn(signIn.userId)
                model.openSettings()
                model.openSettingsSection(SettingsSection.Sessions)
            },
            onDismiss = { notices.dismissSignIn(signIn.userId) },
        )
    }
    val onSignInScreen = route == Route.Connect || route == Route.SignIn
    val unreadable = remember(route) { onSignInScreen && notices.storeUnavailable() }
    if (unreadable) {
        SignInNotSavedNotice()
    } else if (notSaved) {
        SignInNotSavedNotice(onClose = notices::dismissNotSaved)
    }
}
