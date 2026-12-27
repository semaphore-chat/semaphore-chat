// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.PrejoinModel
import app.semaphorechat.android.screens.JoinFailureNotice
import app.semaphorechat.android.kit.UiEffect
import app.semaphorechat.android.screens.CallDetailsSheet
import app.semaphorechat.android.screens.CallDetailsText
import app.semaphorechat.android.screens.CallMenuSheet
import app.semaphorechat.android.screens.CallSoundboardSheet
import app.semaphorechat.android.screens.JoinFailureAlert
import app.semaphorechat.android.screens.SettingsSection
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import kotlinx.coroutines.launch
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.voice.AudioOutputSheet
import app.semaphorechat.android.screens.CameraSettingsSheet
import app.semaphorechat.android.screens.CommunityAddActions
import app.semaphorechat.android.screens.CommunityAddSheet
import app.semaphorechat.android.screens.open
import app.semaphorechat.android.screens.MicSettingsSheet
import app.semaphorechat.android.screens.PrejoinContent
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SidePanel
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.Frame
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.screens.isInboxPlace
import app.semaphorechat.android.screens.membersCommunityOf
import androidx.compose.runtime.MutableState

/** What is open over the screen: Screens' buttons open these, [SheetsHost] draws them. */
internal class OpenSheets(
    audio: MutableState<Boolean>,
    callMenu: MutableState<Boolean>,
    soundboard: MutableState<Boolean>,
    micSettings: MutableState<Boolean>,
    cameraSettings: MutableState<Boolean>,
    composing: MutableState<Boolean>,
    dmSheet: MutableState<DmSheet>,
    members: MutableState<Boolean>,
    channelMenuFor: MutableState<String?>,
    pinsFor: MutableState<String?>,
    profileUser: MutableState<String?>,
    profileCall: MutableState<String?>,
    addingFriend: MutableState<Boolean>,
) {
    var audio by audio
    var callMenu by callMenu
    var soundboard by soundboard
    var micSettings by micSettings
    var cameraSettings by cameraSettings
    var composing by composing
    var dmSheet by dmSheet
    var members by members
    var channelMenuFor by channelMenuFor
    var pinsFor by pinsFor
    private var shownProfile by profileUser
    private var shownCall by profileCall
    var profileUser: String?
        get() = shownProfile
        set(userId) {
            shownCall = null
            shownProfile = userId
        }

    /** Set while the profile was opened from a call: that call's community, "" in a DM call. */
    val profileFromCall: String? get() = shownCall

    fun openCallProfile(userId: String, callCommunity: String?) {
        shownCall = callCommunity.orEmpty()
        shownProfile = userId
    }

    var addingFriend by addingFriend
}

/**
 * The community a profile shows roles and moderation for, or null. Opened from a call
 * ([OpenSheets.profileFromCall]) it is the call's, whatever list is open beside it.
 */
internal fun profileCommunityOf(fromCall: String?, listed: String?, sheetRoute: Route): String? =
    if (fromCall != null) fromCall.ifEmpty { null } else listed ?: (sheetRoute as? Route.Thread)?.communityId

/** The open sheets' state. [sheetRoute] is the screen on top, [account] whose it is. */
@Composable
internal fun rememberOpenSheets(sheetRoute: Route, account: String): OpenSheets {
    val audio = remember { mutableStateOf(false) }
    val callMenu = remember { mutableStateOf(false) }
    val soundboard = remember { mutableStateOf(false) }
    // The mic or the camera is off for good: the way on is the app's page in Settings.
    val micSettings = rememberSaveable { mutableStateOf(false) }
    val cameraSettings = rememberSaveable { mutableStateOf(false) }
    // The inbox's New message picker and a conversation's sheets: they belong to the screen they
    // opened on, so another one starts them closed. A killed process brings them back there.
    val composing = rememberPlacedState(sheetRoute, account, false)
    val dmSheet = rememberPlacedState(sheetRoute, account, DmSheet.None)
    val members = rememberPlacedState(sheetRoute, account, false)
    // A long-press menu: it doesn't come back.
    val channelMenuFor = rememberSaveable(sheetRoute) { mutableStateOf<String?>(null) }
    val pinsFor = rememberPlacedState<String?>(sheetRoute, account, null)
    // A person's profile (their user id), over the screen or over the members or details sheet it
    // was opened from, which shows again when it closes.
    val profileUser = rememberPlacedState<String?>(sheetRoute, account, null)
    val profileCall = rememberPlacedState<String?>(sheetRoute, account, null)
    // Friends' Add friend search, over the Friends screen.
    val addingFriend = rememberPlacedState(sheetRoute, account, false)
    return OpenSheets(audio, callMenu, soundboard, micSettings, cameraSettings, composing, dmSheet, members, channelMenuFor, pinsFor, profileUser, profileCall, addingFriend)
}

/** The sheets and dialogs, drawn after the content so they are over it. */
@Composable
internal fun SheetsHost(
    model: AppModel,
    voice: VoiceStore,
    frame: Frame,
    sheetRoute: Route,
    range: WidthRange,
    topRoute: Route,
    shown: OpenSheets,
    call: VoiceCallModel?,
    prejoin: PrejoinModel?,
    joinError: JoinFailureNotice?,
    onJoin: (Boolean) -> Unit,
    soundboard: CallSoundboardStore?,
    soundboardState: CallSoundboardState,
    soundboardShown: Boolean,
    openProfile: (String) -> Unit,
    /** What the Wide side panel shows: that is not drawn as a sheet too. */
    panel: SidePanel?,
    contents: PanelContents,
) {
    val details by voice.details.collectOnMain()
    val context = LocalContext.current
    val ui = rememberCoroutineScope()
    var audioOpen by shown::audio
    var callMenuOpen by shown::callMenu
    var soundboardOpen by shown::soundboard
    var composing by shown::composing
    var dmSheet by shown::dmSheet
    var membersOpen by shown::members
    var channelMenuFor by shown::channelMenuFor
    var pinsFor by shown::pinsFor
    var profileUser by shown::profileUser
    var addingFriend by shown::addingFriend
    var micSettingsOpen by shown::micSettings
    var cameraSettingsOpen by shown::cameraSettings
    // The overlays, after the content so they draw above it: the outputs of the call on screen,
    // then the pre-join sheet.
    if (audioOpen && call != null) {
        val outputs = rememberCallOutputs(call, voice.outputChanges) {
            CallOutputs(voice.audioOutputs(), voice.selectedOutputId())
        }
        AudioOutputSheet(
            open = true,
            options = outputs.options,
            selectedId = outputs.selectedId,
            onSelect = voice::selectOutput,
            onClose = { audioOpen = false },
        )
    }
    Sheet(open = prejoin != null, onClose = voice::dismissPrejoin, title = prejoin?.roomName.orEmpty()) {
        joinError?.let {
            JoinFailureAlert(it, onRetry = voice::retryJoin, onDetails = voice::openDetails, onDismiss = voice::dismissJoinError)
        }
        prejoin?.let { PrejoinContent(it, onJoin = onJoin, onOpenSettings = { openAppSettings(context) }) }
    }
    CallSoundboardSheet(
        open = soundboardShown,
        model = soundboardState.sheet,
        onPlay = { soundboard?.play(it) },
        onStop = { soundboard?.stop() },
        onRetry = model.store::retry,
        onClose = { soundboardOpen = false },
        onEntranceSound = {
            soundboardOpen = false
            soundboard?.let { model.store.openEntranceSound(it.communityId, model.navigator.stack.value) }
        },
    )
    EntranceSoundHost(model)
    CallMenuSheet(
        open = callMenuOpen && call != null,
        onCallDetails = {
            callMenuOpen = false
            voice.openDetails()
        },
        onClose = { callMenuOpen = false },
        onlySharing = call?.onlySharing == true,
        onOnlySharing = voice::setOnlySharing,
        onVoiceSettings = {
            callMenuOpen = false
            model.openSettingsSection(SettingsSection.Voice)
        },
        words = DEVICE_WORDS,
    )
    // After the pre-join sheet: a failed join's Details opens it over that sheet.
    CallDetailsSheet(
        open = details != null,
        model = details,
        onCopy = {
            ui.launch(UiDispatcher) {
                val report = voice.detailsReport()
                if (report.isNotEmpty()) copyToClipboard(context, "call report", report, CallDetailsText.COPIED)
            }
        },
        onClose = voice::closeDetails,
    )
    MicSettingsSheet(
        open = micSettingsOpen,
        onOpenSettings = {
            micSettingsOpen = false
            openAppSettings(context)
        },
        onClose = { micSettingsOpen = false },
    )
    CameraSettingsSheet(
        open = cameraSettingsOpen,
        onOpenSettings = {
            cameraSettingsOpen = false
            openAppSettings(context)
        },
        onClose = { cameraSettingsOpen = false },
    )
    // After the sheets above and the screens: over everything the conversation or the inbox draws.
    // The picker belongs to the inbox list, which stays shown beside Friends or a DM.
    NewMessageHost(model, open = composing && isInboxPlace(frame), onClose = { composing = false })
    val profileShown = profileUser
    if (sheetRoute is Route.Dm && profileShown == null && panel !is SidePanel.Details) {
        contents.dm(sheetRoute.id, false)
    }
    // A community's members and channel menu: at two-pane the frame's place supplies the
    // community even beside a call, thread or search; on a phone it is the top route as before.
    val membersCommunity = membersCommunityOf(frame, sheetRoute, range)
    // A channel's sheet, over its community's home (a long press) or the channel (its header).
    val menuChannel = channelMenuFor
    if (menuChannel != null && membersCommunity != null) {
        ChannelMenuHost(
            model,
            membersCommunity,
            menuChannel,
            onOpenPins = {
                channelMenuFor = null
                openPinsFromMenu(model, shown, menuChannel)
            },
            onOpenSearch = {
                channelMenuFor = null
                openSearchFromMenu(model, shown, membersCommunity, menuChannel)
            },
        ) { channelMenuFor = null }
    }
    // A channel's pinned messages, over the channel (or its community's home, from a row's long press).
    val pinsChannel = pinsFor
    if (pinsChannel != null && membersCommunity != null && profileShown == null && panel == null) {
        contents.pins(membersCommunity, pinsChannel, false)
    }
    // A member's long-press actions (#1190) stand in for the members sheet, which shows again after.
    val menuOver = memberMenuOver(model, shown, panel, membersCommunity)
    if (membersOpen && membersCommunity != null && profileShown == null && menuOver == null && panel == null) {
        contents.members(membersCommunity, (sheetRoute as? Route.Channel)?.channelId, false)
    }
    if (menuOver != null) MemberActionsHost(model, menuOver, rememberChatFormat(context), onProfile = openProfile)
    if (profileShown != null) {
        val profileCommunity = profileCommunityOf(shown.profileFromCall, membersCommunity, sheetRoute)
        val profileDm = (sheetRoute as? Route.Dm)?.id ?: (sheetRoute as? Route.Thread)?.dmId
        val dms by model.store.inbox.dms.collectOnMain()
        // A 1:1's presence is the other person's: only theirs, never a group's.
        val theirDm = profileDm?.let { dms[it] }?.takeIf { row -> !row.isGroup && row.members.any { it.id == profileShown } }
        val dmOnline = theirDm?.online
        ProfileSheetHost(
            model,
            profileShown,
            communityId = profileCommunity,
            dmOnline = dmOnline,
            format = rememberChatFormat(context),
            dmIdle = theirDm?.idle == true,
            onClose = { profileUser = null },
            // In the 1:1 itself (not a thread of it), Message has nowhere to go but back to it.
            inTheirDm = theirDm != null && sheetRoute is Route.Dm,
        )
    }
    // Kick, timeout and ban, over the profile or the long-press sheet that asked. A member
    // kicked or banned has no profile here any more: it closes.
    ModerationDialogHost(model)
    UiEffect(model, sheetRoute) {
        model.store.moderation.removed.collect { key -> if (profileUser == key.userId) profileUser = null }
    }
    if (addingFriend && sheetRoute == Route.Friends && profileShown == null) {
        AddFriendHost(model) { addingFriend = false }
    }
    // Remove friend and Block ask first, from a profile.
    FriendConfirmHost(model)
    // "Add a community", from the dock's "+", the sheet's foot, the empty state or an invite link.
    CommunityAddHost(model.store.communityAdd)
    // Another app's share waiting for its conversation (#1178), over whatever is shown.
    val shares = remember(context) { ShareStore.get(context) }
    ShareHost(model, shares, topRoute) { knownUploadLimit(SemaphoreHost.current()?.host?.core()) }
    // The Sign out confirm, over the "All communities" sheet or the settings list it was asked from.
    SignOutHost(model)
}

@Composable
private fun CommunityAddHost(store: CommunityAddStore) {
    val state by store.state.collectOnMain()
    val actions = remember(store) {
        CommunityAddActions(
            onClose = store::close,
            onBack = store::back,
            onChooseCreate = store::chooseCreate,
            onChooseJoin = store::chooseJoin,
            onName = store::onName,
            onDescription = store::onDescription,
            onCreate = store::create,
            onInvite = store::onInvite,
            onContinue = store::submitInvite,
            onRetry = store::retry,
            onJoin = store::join,
            onOpenCommunity = store::openCommunity,
        )
    }
    CommunityAddSheet(state, actions)
}
