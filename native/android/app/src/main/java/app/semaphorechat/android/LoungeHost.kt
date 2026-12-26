// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.screens.CallPage
import android.net.Uri
import android.os.Build
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import app.semaphorechat.android.kit.chat.LocalRemotePictures
import app.semaphorechat.android.kit.chat.LocalViewerPictures
import app.semaphorechat.android.kit.chat.MediaItem
import app.semaphorechat.android.kit.chat.displayName
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.LocalAuthorColours
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.AttachmentLook
import app.semaphorechat.android.screens.AttachmentModel
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.CommunityHomeModel
import app.semaphorechat.android.screens.CommunityLeaveActions
import app.semaphorechat.android.screens.CommunityLeaveModel
import app.semaphorechat.android.screens.CommunityMenuActions
import app.semaphorechat.android.screens.CommunityMenuModel
import app.semaphorechat.android.screens.ComposerCaps
import app.semaphorechat.android.screens.CreateOrigin
import app.semaphorechat.android.screens.DmCallModel
import app.semaphorechat.android.screens.DmHeaderModel
import app.semaphorechat.android.screens.FriendsSummary
import app.semaphorechat.android.screens.FullscreenWindow
import app.semaphorechat.android.screens.GifTab
import app.semaphorechat.android.screens.InboxActions
import app.semaphorechat.android.screens.CommunityHomeCentre
import app.semaphorechat.android.screens.CommunityLeft
import app.semaphorechat.android.screens.CommunityMenuOverlay
import app.semaphorechat.android.screens.Frame
import app.semaphorechat.android.screens.InboxLeft
import app.semaphorechat.android.screens.LoungeLayout
import app.semaphorechat.android.screens.PersonItem
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.kit.voice.live
import app.semaphorechat.android.screens.LoungePaneText
import app.semaphorechat.android.screens.MentionOptionsSheet
import app.semaphorechat.android.kit.Overlay
import app.semaphorechat.android.screens.isFirstLevelPage
import app.semaphorechat.android.screens.loungeCentreLabel
import app.semaphorechat.android.screens.phonePaneOf
import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.LocalDownloads
import app.semaphorechat.android.screens.LocalSavingFiles
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.ParticipantActions
import app.semaphorechat.android.screens.PrivacyModel
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SidePanel
import app.semaphorechat.android.screens.ThreadHeaderModel
import app.semaphorechat.android.screens.ThreadScreen
import app.semaphorechat.android.screens.ThreadText
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.screens.VoiceCallScreen
import app.semaphorechat.android.screens.dmCallMode
import app.semaphorechat.android.screens.onlineCount
import app.semaphorechat.android.screens.open
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.semaphore.dmLabel
import uniffi.semaphore.Conversation

private val NO_PRIVACY: kotlinx.coroutines.flow.StateFlow<PrivacyModel> = kotlinx.coroutines.flow.MutableStateFlow(PrivacyModel())

/**
 * The Lounge's left pane: the community's home (its channels) or the inbox (its conversations).
 * [selected] is the page open beside it (its row is the highlighted one). A pane a phone is not
 * showing ([shown] false) stays composed and keeps its state, but draws no sheet: its sheets are
 * over the frame, and there is nothing of the list on screen for them to belong to.
 */
@Composable
internal fun LoungeLeft(
    model: AppModel,
    route: Route,
    selected: Route?,
    shown: Boolean,
    onNewMessage: () -> Unit,
    onOpenMembers: () -> Unit,
    onOpenChannelMenu: (String) -> Unit,
    onOpenProfile: (String) -> Unit,
    calls: LoungeCalls,
) {
    when (route) {
        is Route.Community -> {
            val context = LocalContext.current
            val communities by model.store.communities.collectOnMain()
            val canCreateCommunity by model.store.communityAdd.canCreate.collectOnMain()
            val community = route.id?.let { id -> (communities as? Load.Ready)?.value?.firstOrNull { it.id == id } }
            val home = community?.let {
                val channels by remember(it.id) { model.store.watch(it.id) }.collectOnMain()
                val members by remember(it.id) { model.store.watchMembers(it.id) }.collectOnMain()
                CommunityHomeModel(it, withLive(channels, calls.callRoom, calls.call), onlineCount(members))
            }
            val leave by model.communityLeave.collectOnMain()
            // Only this community's question: another's never shows here.
            val leavePhase = leave?.takeIf { it.communityId == route.id }?.phase ?: LeavePhase.Idle
            val leaveActions = remember(model, route.id) {
                route.id?.let { id ->
                    CommunityLeaveActions(
                        onAsk = { model.askLeaveCommunity(id) },
                        onConfirm = { model.confirmLeaveCommunity(id) },
                        onCancel = model::cancelLeaveCommunity,
                    )
                }
            }
            // Read when the question opens: a call there is ended by leaving.
            val inCall = route.id?.let { id -> remember(id, leavePhase.open) { model.inCallIn(id) } } ?: false
            // The menu's Invite people and Community settings, by the user's rights here.
            // Keyed on the route, not on the community's row: the row is missing while the
            // list isn't Ready, and that must not drop an open Invite people with it.
            val admin = route.id?.let { rememberCommunityAdmin(model, it) }
            val adminState = admin?.let { store -> store.model.collectOnMain().value }
            // Create channel (the "+" on "Channels" and the menu's row), from its own store:
            // made only for someone with CREATE_CHANNEL here (the admin store's rights), so an
            // ordinary member's home reads no channel settings on every burst.
            val canCreateChannel = adminState?.rights?.createChannel == true
            val channelAdmin = route.id?.takeIf { canCreateChannel }?.let { rememberCommunityChannels(model, it) }
            val menuActions = remember(admin, channelAdmin, home?.community?.name) {
                CommunityMenuActions(
                    onMarkRead = route.id?.let { id ->
                        {
                            model.markCommunityRead(id) { text ->
                                Toast.makeText(context.applicationContext, text, Toast.LENGTH_SHORT).show()
                            }
                        }
                    },
                    onNotifications = { model.openSettingsSection(SettingsSection.Notifications) },
                    onInvite = admin?.let { store -> { store.openSheet(home?.community?.name.orEmpty()) } },
                    onSettings = admin?.let { store -> { model.navigator.openCommunitySettings(store.communityId) } },
                    onCreateChannel = channelAdmin?.let { store -> { store.openCreate(CreateOrigin.Home) } },
                )
            }
            var menuOpen by rememberSaveable(route.id) { mutableStateOf(false) }
            val menu = CommunityMenuModel.of(adminState?.rights)
            // A pane a phone hides keeps its state, but its sheets close: they belong to the list
            // on screen, not to a later return to it.
            LaunchedEffect(shown, admin, channelAdmin) {
                if (!shown) {
                    menuOpen = false
                    admin?.closeSheet()
                    channelAdmin?.closeCreate()
                }
            }
            CommunityLeft(
                communities = communities,
                home = home,
                onOpenChannel = model::openChannelFromList,
                onRetry = model.store::retry,
                onJoinVoice = { communityId, channelId ->
                    model.openVoicePrejoin(communityId, channelId, micDenied = context.voicePermissionState().micDenied)
                },
                onOpenMembers = onOpenMembers,
                onWatchLive = calls.onWatchLive,
                onOpenPerson = onOpenProfile,
                onAddCommunity = model::addCommunity,
                canCreateCommunity = canCreateCommunity,
                onChannelOptions = onOpenChannelMenu,
                selectedChannelId = (selected as? Route.Channel)?.channelId,
                onOpenMenu = if (home != null && leaveActions != null) ({ menuOpen = true }) else null,
                menuOpen = menuOpen,
                // CREATE_CHANNEL: a "+" on "Channels" (the web's section title).
                onCreateChannel = menuActions.onCreateChannel?.takeIf { menu.createChannel },
            )
            if (shown) {
                // The sheets and dialogs draw over the whole frame, not inside the list's island.
                if (home != null && leaveActions != null) {
                    CommunityMenuOverlay(
                        home,
                        CommunityLeaveModel(leavePhase, inCall),
                        leaveActions,
                        menu,
                        menuActions,
                        open = menuOpen,
                        onClose = { menuOpen = false },
                    )
                }
                if (admin != null) InviteSheetHost(admin, home?.community?.name.orEmpty())
                if (channelAdmin != null) CreateChannelSheetHost(model, channelAdmin)
            }
        }
        Route.Inbox -> {
            val context = LocalContext.current
            val inbox by model.store.inbox.state.collectOnMain()
            // Shown after a cold start too (a tapped DM notification): its lists load from here.
            LaunchedEffect(Unit) { model.store.watchInbox() }
            // The Friends entry's line and badge (#1174): read from here on.
            LaunchedEffect(Unit) { model.store.watchFriends() }
            val friends by model.store.friends.model.collectOnMain()
            val format = rememberChatFormat(context)
            val actions = remember(model) {
                InboxActions(
                    onTab = model::setInboxTab,
                    onOpenDm = model::openDm,
                    onOpenMention = model::openMention,
                    onMarkAllRead = model.store.inbox::markAllRead,
                    onRetry = model.store::retry,
                    onNewMessage = onNewMessage,
                    onOpenFriends = model::openFriends,
                    onLoadMore = model.store.inbox::loadMore,
                    onMentionOptions = model.store.inbox::openOptions,
                    onCloseOptions = model.store.inbox::closeOptions,
                    onMarkRead = model.store.inbox::markRead,
                    onDismiss = model.store.inbox::dismiss,
                )
            }
            InboxLeft(
                inbox = markingCall(inbox, (calls.callRoom as? DmCallRef)?.dmGroupId),
                format = format,
                actions = actions,
                friends = (friends.data as? Load.Ready)?.value?.summary ?: FriendsSummary(),
                selectedDmId = (selected as? Route.Dm)?.id,
                friendsSelected = selected == Route.Friends,
            )
            LaunchedEffect(shown) { if (!shown) model.store.inbox.closeOptions() }
            if (shown) MentionOptionsSheet(inbox, actions)
        }
        else -> Unit
    }
}

/**
 * The Lounge: [LoungeLayout] with the list ([LoungeLeft]) and the detail ([LoungeDetail]) of the
 * [frame] composed together, at every width. A phone shows one of them; Compact and Wide both,
 * with [callSlot] (the call bar) under the list. Both panes keep their place in the composition
 * when the width changes, so a conversation survives a rotation or a fold.
 */
@Composable
internal fun LoungeHost(
    model: AppModel,
    frame: Frame.Lounge,
    /** The whole stack: a page over another page (not directly over the list) keeps its Back. */
    stack: List<Route>,
    inboxCount: Int,
    links: LinkOpener,
    calls: LoungeCalls,
    callSlot: (@Composable () -> Unit)?,
    onNewMessage: () -> Unit,
    onOpenDmDetails: () -> Unit,
    onOpenMembers: () -> Unit,
    onOpenChannelMenu: (String) -> Unit,
    onOpenProfile: (String) -> Unit,
    onAddFriend: () -> Unit,
    /** What the Wide side panel shows. */
    panel: SidePanel?,
    /** The members (or details) buttons show and hide that panel here. */
    listBeside: Boolean,
    contents: PanelContents,
) {
    val communities by model.store.communities.collectOnMain()
    val allOpen by model.allOpen.collectOnMain()
    val query by model.sheetQuery.collectOnMain()
    val place = frame.place
    val phonePane = phonePaneOf(frame)
    val phone = LocalWidthRange.current == WidthRange.Phone
    val leftShown = !phone || phonePane == PhonePane.Left
    // A search in the side panel leaves the conversation under it in the centre.
    val beneath = if (panel is SidePanel.Search) stack.dropLast(1) else stack
    val detail = if (panel is SidePanel.Search) beneath.last() else frame.detail
    val firstLevel = isFirstLevelPage(beneath, if (panel is SidePanel.Search) frame.copy(detail = detail) else frame)
    val listShown = if (listBeside) panel is SidePanel.Members || panel is SidePanel.Details else null
    LoungeLayout(
        communities = communities,
        current = (place as? Route.Community)?.id,
        inboxCurrent = place == Route.Inbox,
        inboxCount = inboxCount,
        allOpen = allOpen,
        sheetQuery = query,
        onSheetQuery = model::onSheetQuery,
        onOpenCommunity = model::openCommunity,
        onOpenInbox = model::openInbox,
        onOpenAll = model::openAll,
        onCloseAll = model::closeAll,
        leftLabel = if (place == Route.Inbox) LoungePaneText.CONVERSATIONS else LoungePaneText.CHANNELS,
        centreLabel = loungeCentreLabel(detail),
        left = {
            LoungeLeft(
                model = model,
                route = place,
                selected = detail,
                shown = leftShown,
                onNewMessage = onNewMessage,
                onOpenMembers = onOpenMembers,
                onOpenChannelMenu = onOpenChannelMenu,
                onOpenProfile = onOpenProfile,
                calls = calls,
            )
        },
        centre = {
            if (detail != null) {
                LoungeDetail(
                    model = model,
                    route = detail,
                    links = links,
                    calls = calls,
                    onOpenDmDetails = onOpenDmDetails,
                    onOpenMembers = onOpenMembers,
                    onOpenChannelMenu = onOpenChannelMenu,
                    onOpenProfile = onOpenProfile,
                    onAddFriend = onAddFriend,
                    firstLevel = firstLevel,
                    listShown = listShown,
                    contents = contents,
                )
            } else if (place is Route.Community) {
                LoungeHomeCentre(model, place, onOpenMembers)
            }
        },
        onOpenSettings = model::openSettings,
        onSignOut = model.signOut::ask,
        onAddCommunity = model::addCommunity,
        onRetry = model.store::retry,
        phonePane = phonePane,
        callSlot = callSlot,
        right = panel?.let { shownPanel -> { SidePanelContent(shownPanel, contents) } },
        rightLabel = panel?.let(::sidePanelLabel).orEmpty(),
    )
}

/**
 * [channels] with what only the call knows on the card of the voice room you are in ([callRoom]):
 * who is talking, muted or deafened, and who is live.
 */
internal fun withLive(channels: Load<CommunityChannels>, callRoom: CallRoomRef?, call: VoiceCallModel?): Load<CommunityChannels> {
    val room = callRoom as? VoiceRoomRef ?: return channels
    val loaded = (channels as? Load.Ready)?.value ?: return channels
    val participants = call?.participants.orEmpty().associateBy { it.id }
    if (participants.isEmpty()) return channels
    val live = participants.values.filter { it.live }.map { PersonItem(it.id, it.name, it.speaking, it.picture) }
    val updated = loaded.copy(
        voice = loaded.voice.map { item ->
            if (item.id != room.channelId) return@map item
            val people = item.people.map { person ->
                val now = participants[person.id] ?: return@map person
                person.copy(speaking = now.speaking, muted = now.muted, deafened = now.deafened, serverMuted = now.serverMuted)
            }
            item.copy(people = people, live = live)
        },
    )
    return if (updated == loaded) channels else Load.Ready(updated)
}

/** The centre of a community with no channel open: its name, a line and Members. */
@Composable
private fun LoungeHomeCentre(model: AppModel, place: Route.Community, onOpenMembers: () -> Unit) {
    val id = place.id ?: return
    val communities by model.store.communities.collectOnMain()
    val community = (communities as? Load.Ready)?.value?.firstOrNull { it.id == id } ?: return
    val channels by remember(id) { model.store.watch(id) }.collectOnMain()
    val members by remember(id) { model.store.watchMembers(id) }.collectOnMain()
    CommunityHomeCentre(CommunityHomeModel(community, channels, onlineCount(members)), onOpenMembers, model.store::retry)
}

/** The call state and controls the Lounge's detail screens need from Screens. */
internal class LoungeCalls(
    val call: VoiceCallModel?,
    val callRoom: CallRoomRef?,
    val ring: Ring?,
    val voice: VoiceStore,
    val fullscreenWindow: FullscreenWindow,
    val participantActions: ParticipantActions,
    val onMute: () -> Unit,
    val onCamera: () -> Unit,
    val onOutput: () -> Unit,
    val onMore: () -> Unit,
    val onSoundboard: (() -> Unit)?,
    val onDmCall: (String, String, Boolean) -> Unit,
    /** A share asked for from the home's card: the call view opens it large, then says so. */
    val openShare: String?,
    val onWatchLive: (String) -> Unit,
    val onShareOpened: () -> Unit,
    /** What the call page shows, for the picture-in-picture window; null when the page goes. */
    val onPage: (CallPage?) -> Unit = {},
    val onVideoTiles: (List<VideoTileRequest>) -> Unit = voice::setVideoDemands,
)

/** The Lounge's detail pane: a channel, DM, thread, search, Friends, voice room or DM call. */
@Composable
internal fun LoungeDetail(
    model: AppModel,
    route: Route,
    links: LinkOpener,
    calls: LoungeCalls,
    onOpenDmDetails: () -> Unit,
    onOpenMembers: () -> Unit,
    onOpenChannelMenu: (String) -> Unit,
    onOpenProfile: (String) -> Unit,
    onAddFriend: () -> Unit,
    /** [route] is the first page over its list (not a #mention's channel over another): beside it, no Back. */
    firstLevel: Boolean = false,
    /** Whether the members or details show beside the chat; null where their button opens a sheet. */
    listShown: Boolean? = null,
    contents: PanelContents,
) {
    when (route) {
        Route.Friends -> FriendsHost(model, onAddFriend = onAddFriend, onOpenProfile = onOpenProfile)
        is Route.Dm -> {
            LaunchedEffect(Unit) { model.store.watchInbox() }
            val dms by model.store.inbox.dms.collectOnMain()
            val row = dms[route.id]
            val here = calls.callRoom == DmCallRef(route.id)
            val ringHere = calls.ring?.takeIf { it.dmGroupId == route.id }
            val callModel = DmCallModel(
                mode = dmCallMode(
                    inHere = here && calls.call != null,
                    joiningHere = here && (calls.call == null || calls.call?.status == app.semaphorechat.android.screens.CallStatus.Connecting),
                    ringingHere = ringHere != null,
                ),
                caller = ringHere?.callerName,
                isGroup = ringHere?.isGroup ?: row?.isGroup ?: false,
                elsewhere = calls.call?.roomName?.takeIf { !here } ?: ringHere?.callElsewhere,
            )
            val name = remember(row) { row?.let { dmLabel(it) }.orEmpty() }
            val header = row?.let { ChatHeaderModel(name, dm = dmHeader(it), call = callModel, firstLevel = firstLevel) }
                ?: ChatHeaderModel("", dm = DmHeaderModel(isGroup = false, people = emptyList()), call = callModel, firstLevel = firstLevel)
            val callActions = DmCallActions(
                onCall = { video -> calls.onDmCall(route.id, name.ifBlank { ringHere?.name.orEmpty() }, video) },
                onOpenCall = model::openCurrentCall,
                onDecline = model::declineRing,
            )
            // Keyed: a notification for another conversation replaces this one at this call site.
            val shownHeader = header.copy(listShown = listShown)
            key(route.id) {
                ConversationChat(
                    model,
                    links,
                    remember(route.id) { model.dmChat(route.id) },
                    remember(route.id) { model.dmComposer(route.id) },
                    shownHeader,
                    onOpenDetails = { onOpenDmDetails() },
                    onOpenProfile = onOpenProfile,
                    call = callActions,
                    onOpenThread = { message -> message.id?.let { model.openThreadFromRow(route, it) } },
                    linkOf = { message -> message.id?.let { model.messageLink(Conversation.DirectMessage(route.id), null, it) } },
                )
            }
        }
        is Route.Search -> contents.search(route, false)
        is Route.DmCall -> calls.call?.takeIf { calls.callRoom == DmCallRef(route.dmGroupId) }?.let { current ->
            VoiceCallScreen(
                current,
                onMute = calls.onMute,
                onDeafen = calls.voice::toggleDeafen,
                onCamera = calls.onCamera,
                onOutput = calls.onOutput,
                onLeave = calls.voice::leave,
                onVideoTiles = calls.onVideoTiles,
                onPage = calls.onPage,
                participants = calls.participantActions,
                onMore = calls.onMore,
                onPushToTalk = calls.voice::setPushToTalkHeld,
                onFlipCamera = calls.voice::switchCamera,
                fullscreenWindow = calls.fullscreenWindow,
                onResume = calls.voice::resumeHeld,
                focus = calls.voice.focus,
                openShare = calls.openShare,
                onShareOpened = calls.onShareOpened,
            )
        }
        is Route.Channel -> {
            val communities by model.store.communities.collectOnMain()
            val channels by remember(route.communityId) { model.store.watch(route.communityId) }.collectOnMain()
            val channel = (channels as? Load.Ready)?.value?.text?.firstOrNull { it.id == route.channelId }
            val communityName = (communities as? Load.Ready)?.value
                ?.firstOrNull { it.id == route.communityId }?.name.orEmpty()
            // Keyed: another channel at this call site (a #mention, then Back) is a new chat, with
            // its own remembered state and effects.
            key(route.channelId) {
                ConversationChat(
                    model,
                    links,
                    remember(route.channelId) { model.chat(route.channelId, route.communityId) },
                    remember(route.communityId, route.channelId) { model.composer(route.communityId, route.channelId) },
                    ChatHeaderModel(channel?.name.orEmpty(), channel?.icon ?: app.semaphorechat.android.screens.ChannelIcon.Hash, communityName, members = true, menu = true, firstLevel = firstLevel, listShown = listShown),
                    onOpenMembers = onOpenMembers,
                    onOpenChannelMenu = { onOpenChannelMenu(route.channelId) },
                    onOpenProfile = onOpenProfile,
                    onOpenThread = { message -> message.id?.let { model.openThreadFromRow(route, it) } },
                    linkOf = { message ->
                        message.id?.let { model.messageLink(Conversation.Channel(route.channelId), route.communityId, it) }
                    },
                )
            }
        }
        is Route.Thread -> {
            val communityId = route.communityId
            val channelId = route.channelId
            val dmId = route.dmId
            val channelName = if (communityId != null && channelId != null) {
                val channels by remember(communityId) { model.store.watch(communityId) }.collectOnMain()
                (channels as? Load.Ready)?.value?.text?.firstOrNull { it.id == channelId }?.name.orEmpty()
            } else {
                ""
            }
            // Back returns to what the thread is in: its channel, or its conversation.
            val backLabel = when {
                dmId != null -> ThreadText.BACK_TO_CONVERSATION
                channelName.isNotBlank() -> ThreadText.backTo(channelName)
                else -> ThreadText.BACK
            }
            val contextChat = when {
                dmId != null -> remember(dmId) { model.dmChat(dmId) }
                communityId != null && channelId != null -> remember(communityId, channelId) { model.chat(channelId, communityId) }
                else -> null
            }
            val contextState = chatStateOrEmpty(contextChat)
            val parent = contextState.messages.firstOrNull { it.id == route.parentMessageId }
            key(route.parentMessageId) {
                ConversationChat(
                    model,
                    links,
                    remember(route.parentMessageId, communityId, channelId) { model.threadChat(route.parentMessageId, communityId, channelId) },
                    remember(route.parentMessageId, communityId, channelId) { model.threadComposer(route.parentMessageId, communityId, channelId, route.dmId) },
                    ChatHeaderModel(channelName),
                    thread = ThreadScreenConfig(parent, channelName, backLabel),
                    onOpenProfile = onOpenProfile,
                    // A thread's messages link to the thread, at its first message: the web's
                    // own form (`highlight=P&thread=P`), so the link works there too.
                    // None when the route doesn't say what the thread is in (a thread-kind
                    // notification's tap): no link can be built, so the row is hidden.
                    linkOf = when {
                        dmId != null -> Conversation.DirectMessage(dmId)
                        channelId != null && communityId != null -> Conversation.Channel(channelId)
                        else -> null
                    }?.let { inside ->
                        { message: ChatMessage ->
                            message.id?.let { model.messageLink(inside, communityId, route.parentMessageId, route.parentMessageId) }
                        }
                    },
                )
            }
        }
        is Route.Voice -> calls.call?.let { current ->
            VoiceCallScreen(
                current,
                onMute = calls.onMute,
                onDeafen = calls.voice::toggleDeafen,
                onCamera = calls.onCamera,
                onOutput = calls.onOutput,
                onLeave = calls.voice::leave,
                onVideoTiles = calls.onVideoTiles,
                onPage = calls.onPage,
                participants = calls.participantActions,
                onMore = calls.onMore,
                onSoundboard = calls.onSoundboard,
                onPushToTalk = calls.voice::setPushToTalkHeld,
                onFlipCamera = calls.voice::switchCamera,
                fullscreenWindow = calls.fullscreenWindow,
                onResume = calls.voice::resumeHeld,
                focus = calls.voice.focus,
                openShare = calls.openShare,
                onShareOpened = calls.onShareOpened,
            )
        }
        else -> Unit
    }
}

/** What a DM's call controls do, from its conversation's header and prompt. */
private class DmCallActions(val onCall: (Boolean) -> Unit, val onOpenCall: () -> Unit, val onDecline: () -> Unit)

/** A thread's screen: the channel's (or conversation's) parent row, and where Back goes. */
private class ThreadScreenConfig(val parent: ChatMessage?, val channelName: String, val backLabel: String)

/** The state of [chat], or an empty one while there is none (a thread whose context has none). */
@Composable
private fun chatStateOrEmpty(chat: ConversationStore?): ChatModel {
    val empty = remember { MutableStateFlow(ChatModel()) }
    val state by (chat?.state ?: empty).collectOnMain()
    return state
}

/**
 * A conversation's chat (a channel's or a DM's), or a thread's, over its [ConversationStore]: its
 * list, composer, pickers and lifecycle. A [thread] draws [ThreadScreen] in place of [ChatScreen].
 */
@Composable
private fun ConversationChat(
    model: AppModel,
    links: LinkOpener,
    chat: ConversationStore,
    composer: ComposerStore,
    header: ChatHeaderModel,
    onOpenDetails: () -> Unit = {},
    onOpenMembers: () -> Unit = {},
    onOpenChannelMenu: () -> Unit = {},
    onOpenProfile: (String) -> Unit = {},
    call: DmCallActions? = null,
    onOpenThread: ((ChatMessage) -> Unit)? = null,
    thread: ThreadScreenConfig? = null,
    /** A message's web link for "Copy message link" (#1177): null for a message with none. */
    linkOf: ((ChatMessage) -> String?)? = null,
) {
    val context = LocalContext.current
    val composerState by composer.state.collectOnMain()
    val session = remember { checkNotNull(SemaphoreHost.current()) }
    val scope = rememberCoroutineScope()
    // The system's pickers: no storage permission, a content URI per file, copied in at once.
    val picked: (List<Uri>) -> Unit = { uris ->
        if (uris.isNotEmpty()) {
            // The composer asks each URI about itself and copies it, so a rotation doesn't stop
            // that, and reads the server's limit then: after a cold start the conversation opens
            // before the server has said it.
            val owner = { authority: String ->
                runCatching { context.packageManager.resolveContentProvider(authority, 0)?.packageName }.getOrNull()
            }
            val sources = pickSources(uris, context.packageName, owner, contentSource(context.contentResolver))
            composer.prepare(sources, outgoingDir(context))
        }
    }
    val pickMedia = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(ComposerCaps.MAX_FILES), picked)
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), picked)
    // Take a photo or record a video with the camera app (#1178): into the tray like a pick.
    val camera = rememberCamera(composer.conversation.toString(), readLimit = { captureLimit(session.host.core()) }) { captured ->
        composer.attach(listOf(captured.picked(outgoingDir(context))))
    }
    // The image and video viewer over a message's media, and its Save and Share.
    // Kept across a rotation: the viewer stays open, and a save picker's answer still has its item.
    val viewerState = rememberMediaViewerState()
    val saver = remember(session) {
        MediaSaver(context.contentResolver, session.files.ranges, partials = session.files, targets = SaveTargets(context.applicationContext))
    }
    val saving by session.saves.saving.collectOnMain()
    val downloads by session.saves.rows.collectOnMain()
    val saveActions = rememberSaveActions(session.saves, saver, viewerState)
    // Opening and sharing fetch the file first: a download like a save, the session's, with its
    // progress and Cancel. One too large to open here is offered to Save instead.
    val handOut: (MediaItem, Boolean) -> Unit = { item, share ->
        if (!session.files.fits(item.sizeBytes)) {
            if (item.fileId !in session.saves.saving.value) {
                Toast.makeText(context, "Too large to open here. Choose where to save it.", Toast.LENGTH_LONG).show()
            }
            saveActions.file(item)
        } else {
            val verb = if (share) "share" else "open"
            session.saves.start(item, null, "Couldn't $verb ${displayName(item.name)}") { why ->
                val progress = session.saves.progress(item)
                // Gone elsewhere by the time it is here: no window over that, a notice instead.
                val onScreen = { !session.saves.away(item.fileId) }
                val later: (android.content.Intent) -> Unit = { session.saves.finished(item, it) }
                if (share) {
                    session.files.share(item.fileId, item.name, item.mimeType, item.sizeBytes, progress, onScreen, later, why)
                } else {
                    session.files.open(item.fileId, item.name, item.mimeType, item.sizeBytes, progress, onScreen, later, why)
                }
            }
        }
    }
    val latestHandOut by rememberUpdatedState(handOut)
    val shareMedia: (MediaItem) -> Unit = { item -> latestHandOut(item, true) }
    val playbackAudio = remember(context) { AndroidPlaybackAudio(context.applicationContext) }
    val engines = remember(session) { VideoEngines { id -> MediaPlayerEngine(RangeDataSource(session.files.ranges, id)) } }
    // The chat's one audio player: its rows drive it, and the conversation leaving lets it go.
    val chatAudio = remember(context) { AndroidPlaybackAudio(context.applicationContext, CHAT_AUDIO) }
    val audioEngines = remember(session) { AudioEngines { id -> MediaPlayerAudio(RangeDataSource(session.files.ranges, id)) } }
    val speeds = remember { PlaybackSpeeds.core() }
    val audioPlayer = remember(audioEngines, chatAudio, scope) { AudioPlayer(audioEngines, chatAudio, scope, speeds) }
    val audioState by audioPlayer.model.collectOnMain()
    DisposableEffect(audioPlayer) { onDispose { audioPlayer.stop() } }
    // Joining a call takes the sound: a row that plays would speak over the people in it.
    val voiceCall by session.voice.call.collectOnMain()
    LaunchedEffect(voiceCall != null, audioPlayer) { if (voiceCall != null) audioPlayer.stop() }
    val state by chat.state.collectOnMain()
    // The viewer, or a sheet over the frame, covers the chat: what arrives under it is not read.
    val underSheet = LocalSheetWatch.current?.covering == true
    val covered = viewerState.open != null || underSheet
    // Where a download started here counts as still being looked at (not under the viewer).
    DisposableEffect(composer.conversation, underSheet) {
        val shown = if (underSheet) null else session.saves.chatShown(composer.conversation)
        onDispose { shown?.close() }
    }
    // `visit`: a conversation left and chosen again before a frame was drawn opens again.
    LaunchedEffect(chat, state.visit, covered) {
        if (covered) {
            chat.cover()
        } else if (model.holds(chat.conversation)) {
            chat.open()
        }
    }
    // A thread's parent is drawn from its channel's list: the thread keeps the channel's copy for
    // its reactions ("who reacted" on the parent).
    LaunchedEffect(chat, thread?.parent) { if (thread != null) chat.setParentMessage(thread.parent) }
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    val resumed = lifecycle.currentStateFlow.collectOnMain().value.isAtLeast(Lifecycle.State.RESUMED)
    // Shown while the app is resumed: core counts unread and marks read only then.
    LaunchedEffect(chat, resumed, covered) {
        chat.setShown(resumed && !covered)
        composer.setShown(resumed)
    }
    DisposableEffect(chat) {
        onDispose {
            // Still in the stack (a thread, search or settings over it): Back returns to it as it
            // was. Otherwise it is left, and choosing it again is a new visit (#1415).
            if (model.holds(chat.conversation)) chat.cover() else chat.leave()
            composer.setShown(false)
        }
    }
    val format = rememberChatFormat(context)
    val openDetails by rememberUpdatedState(onOpenDetails)
    val openMembers by rememberUpdatedState(onOpenMembers)
    val openChannelMenu by rememberUpdatedState(onOpenChannelMenu)
    val openProfile by rememberUpdatedState(onOpenProfile)
    // The DM's call controls change with its name and ring; the actions read the latest.
    val latestCall by rememberUpdatedState(call)
    val gifStore = model.store.gifs
    val actions = remember(chat) {
        ChatActions(
            onBack = { model.back() },
            onOpenDetails = { openDetails() },
            onOpenMembers = { openMembers() },
            onOpenChannelMenu = { openChannelMenu() },
            onRetry = chat::open,
            onLoadOlder = chat::loadOlder,
            onLoadNewer = chat::loadNewer,
            onJump = chat::jump,
            onJumpToUnread = chat::jumpToUnread,
            onMarkAllRead = chat::markAllRead,
            onAwayChanged = chat::setAway,
            onAtNewest = chat::atNewest,
            onOpenLink = { links.open(it) },
            onOpenChannel = model::openMentionedChannel,
            onOpenProfile = { openProfile(it) },
            onDraftChange = composer::onDraftChange,
            onDraftShown = composer::fieldShows,
            onSend = composer::send,
            onPickMention = composer::pick,
            onRetrySend = chat::retrySend,
            onDiscardSend = chat::discardSend,
            onAttachMedia = { pickMedia.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) },
            onAttachFiles = { pickFiles.launch(arrayOf("*/*")) },
            onTakePhoto = camera.takePhoto,
            onRecordVideo = camera.recordVideo,
            onRemoveFile = composer::removeFile,
            onCancelPreparing = composer::cancelPreparing,
            onEditAgain = composer::editAgain,
            onDiscardRefused = composer::discardRefused,
            onOpenAttachment = { file -> latestHandOut(mediaItem(file), false) },
            onOpenMedia = { media, index -> viewerState.open = media.map(::mediaItem) to index },
            onRetryUpload = chat::retryUpload,
            uploadPicture = composer::sentPicture,
            onRemoveUpload = chat::removeUpload,
            onCall = { video -> latestCall?.onCall?.invoke(video) },
            onOpenCall = { latestCall?.onOpenCall?.invoke() },
            onDeclineCall = { latestCall?.onDecline?.invoke() },
            // The notice in a DM with someone blocked (#1259): the composer comes back once core's
            // block list drops them; a refusal shows on the chat's problem line.
            onUnblock = { userId -> model.store.friends.unblock(userId, onRefused = chat::showProblem) },
            onReact = chat::react,
            onCopy = { text -> copyToClipboard(context, "message", text, MessageActionText.COPIED) },
            onCopyLink = linkOf?.let { link ->
                { message: ChatMessage ->
                    link(message)?.let { copyToClipboard(context, "link", it, MessageActionText.LINK_COPIED) }
                    Unit
                }
            },
            onDelete = { chat.delete(it) },
            onRemove = chat::delete,
            onPin = chat::pin,
            onUnpin = chat::unpin,
            onShowPeople = chat::showPeople,
            onHidePeople = chat::hidePeople,
            onCannotReact = chat::cannotReact,
            onDismissProblem = chat::dismissProblem,
            onReply = { message -> message.id?.let { composer.replyOr(it, message.author, message.copyText, chat::showProblem) } },
            onEdit = { message ->
                message.id?.let { composer.editOr(it, message.attachments.isNotEmpty(), chat::showProblem) }
            },
            onCancelMode = composer::cancelMode,
            onEditEnded = { chat.showProblem(MessageActionText.EDIT_GONE) },
            onOpenThread = { message -> onOpenThread?.invoke(message) },
            onFollowThread = chat::toggleFollow,
            onFocusShown = chat::clearFocus,
            onOpenQuote = chat::focus,
            onGifShown = { shown -> if (shown) gifStore.show() else gifStore.hide() },
            onGifQuery = gifStore::setQuery,
            onGifPick = { item -> gifStore.urlOf(item)?.let(composer::sendGif) },
            onGifMore = gifStore::loadMore,
            onGifRetry = { model.store.retry() },
            onGifAllow = { session.model.remoteContent?.set(true) },
            onAudioPlayPause = audioPlayer::toggle,
            onAudioSeek = audioPlayer::seek,
            onAudioSpeed = audioPlayer::nextSpeed,
            onSaveAttachment = { file -> saveActions.file(mediaItem(file)) },
            onCancelDownload = session.saves::cancel,
            onTint = chat::tint,
        )
    }
    // The composer's GIF tab: offered while the server has GIF search; its notice's Allow follows
    // the Privacy setting (off while the settings aren't read, or a save is on its way).
    val gifModel by gifStore.state.collectOnMain()
    val privacy by (session.model.remoteContent?.privacy ?: NO_PRIVACY).collectOnMain()
    val gifTab = gifModel.takeIf { it.enabled }?.let { gif ->
        GifTab(gif.query, gif.panel?.let { panel -> if (panel is GifPanel.Notice) GifPanel.Notice(gifAllow(privacy)) else panel })
    }
    var attaching by rememberSaveable { mutableStateOf(false) }
    // Pictures from other sites reach the chat only while the Privacy setting allows them: off,
    // the cards keep their words, GIFs show as links, and nothing is asked for.
    val remotePictures = gatedRemotePictures(session.model.pictures, session.model.remoteContent?.allowed)
    // Names in a channel or thread take their role colour; a DM's (no community) don't.
    val authorColours by remember(composer.community) { model.store.authorColours(composer.community) }.collectOnMain()
    CompositionLocalProvider(
        LocalAuthorColours provides authorColours,
        LocalAttachmentImages provides session.images,
        LocalRemotePictures provides remotePictures,
        LocalViewerPictures provides session.viewerPictures,
        LocalSavingFiles provides saving,
        LocalDownloads provides downloads,
    ) {
      Box(Modifier.fillMaxSize()) {
        if (thread != null) {
            ThreadScreen(
                thread = state.thread ?: ThreadHeaderModel(),
                channelName = thread.channelName,
                backLabel = thread.backLabel,
                parent = thread.parent,
                chat = state,
                format = format,
                actions = actions,
                listState = chat.listState,
                draft = composer.draft,
                composer = composerState,
                attaching = attaching,
                onAttachingChange = { attaching = it },
                emoji = chat.emoji,
                gifs = gifTab,
                audio = audioState,
            )
        } else {
            ChatScreen(header, state, format, actions, chat.listState, composer.draft, composerState, attaching, onAttachingChange = { attaching = it }, emoji = chat.emoji, gifs = gifTab, audio = audioState)
        }
        viewerState.open?.let { (media, index) ->
            Overlay(fullscreen = true) {
                // The viewer fills the window at Compact and Wide: its portal is outside the chat's
                // composition locals, so it gets the two picture loaders it reads.
                CompositionLocalProvider(
                    LocalAttachmentImages provides session.images,
                    LocalViewerPictures provides session.viewerPictures,
                ) {
                    MediaViewerHost(
                        items = media,
                        start = index,
                        onClose = { viewerState.open = null },
                        engines = engines,
                        onShare = shareMedia,
                        onSave = saveActions.media,
                        saving = saving,
                        audio = playbackAudio,
                        speeds = speeds,
                    )
                }
            }
        }
      }
    }
}

/** A sent picture or video as the viewer takes it. */
private fun mediaItem(file: AttachmentModel) = MediaItem(
    fileId = file.fileId,
    name = file.name,
    mimeType = file.mimeType,
    video = file.look == AttachmentLook.Video,
    thumbnail = file.thumbnail,
    sizeBytes = file.sizeBytes,
)
