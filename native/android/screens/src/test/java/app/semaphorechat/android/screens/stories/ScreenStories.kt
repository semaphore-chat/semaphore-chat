// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.CompositionLocalProvider
import app.semaphorechat.android.screens.MenuEntrance
import app.semaphorechat.android.screens.TEST_ENTRANCE_WORDS
import app.semaphorechat.android.kit.layout.SettingsLayout
import app.semaphorechat.android.screens.LocalFirstLevelBeside
import app.semaphorechat.android.screens.SettingsPaneText
import app.semaphorechat.android.kit.layout.PhonePane
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.screens.VoiceRoomCard
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.ChannelIcon
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.CommunityHomeModel
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.ConnectFailure
import app.semaphorechat.android.screens.ConnectScreen
import app.semaphorechat.android.screens.ConnectState
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LoungeScreen
import app.semaphorechat.android.screens.CommunityLeaveActions
import app.semaphorechat.android.screens.CommunityLeaveModel
import app.semaphorechat.android.screens.CommunityMenuActions
import app.semaphorechat.android.screens.CommunityMenuModel
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.PersonItem
import app.semaphorechat.android.screens.ServerSummary
import app.semaphorechat.android.screens.SignInScreen
import app.semaphorechat.android.screens.SignInState
import app.semaphorechat.android.screens.ServerScheme
import app.semaphorechat.android.screens.StartScreen
import app.semaphorechat.android.screens.StartState
import app.semaphorechat.android.screens.TextChannelItem
import app.semaphorechat.android.screens.VoiceRoomItem

private val none: () -> Unit = {}
private val ignore: (String) -> Unit = {}

private val SERVER = ServerSummary("https://chat.lumen.studio", "Lumen Studio", canRegister = true, passwordReset = true)
private val PLAIN_SERVER = ServerSummary("http://192.168.1.20:3000", null, canRegister = false, passwordReset = false)

private val COMMUNITIES = listOf(
    CommunitySummary("c-couch", "Couch Co-op", unread = true),
    CommunitySummary("c-lumen", "Lumen Studio", mentions = 1, unread = true),
    CommunitySummary("c-trail", "Trailheads", unread = true),
    CommunitySummary("c-synth", "Synth Club"),
)

private val LUMEN_CHANNELS = CommunityChannels(
    text = listOf(
        TextChannelItem("ch-announcements", "announcements", ChannelIcon.Megaphone, unread = true),
        TextChannelItem("ch-general", "general", unread = true),
        TextChannelItem("ch-dev", "dev"),
        TextChannelItem("ch-design", "design", unread = true, mentions = 1),
        TextChannelItem("ch-leads", "leads", ChannelIcon.Lock),
        TextChannelItem("ch-random", "random", mentions = 120),
    ),
    voice = listOf(
        VoiceRoomItem(
            "vc-lounge",
            "Lounge",
            listOf(
                PersonItem("u-priya", "Priya", speaking = true),
                PersonItem("u-sam", "Sam", you = true),
                PersonItem("u-noor", "Noor", speaking = true),
                PersonItem("u-ivan", "Ivan"),
                PersonItem("u-mae", "Mae"),
            ),
        ),
        VoiceRoomItem("vc-standup", "Standup"),
    ),
)

private val MARKED_ROOM = VoiceRoomItem(
    "v5",
    "Five people",
    listOf(
        PersonItem("u-priya", "Priya", speaking = true),
        PersonItem("u-sam", "Sam", muted = true),
        PersonItem("u-noor", "Noor", serverMuted = true, deafened = true),
        PersonItem("u-ivan", "Ivan", deafened = true),
        PersonItem("u-mae", "Someone With A Name Long Enough To Never Fit On One Phone Row", muted = true, you = true),
    ),
    live = listOf(PersonItem("u-priya", "Priya")),
)

/** A full room: the rows are a press target high, with no gap between them. */
private val CROWDED_ROOM = VoiceRoomItem(
    "v12",
    "Lounge",
    listOf("Priya", "Sam", "Noor", "Ivan", "Mae", "Tomas", "Aiko", "Grace", "Chloe", "Noah", "Zara", "Diego").mapIndexed { i, name ->
        PersonItem("u-$name", name, speaking = i % 5 == 0, muted = i % 4 == 1, deafened = i == 5)
    },
    live = listOf(PersonItem("u-Noor", "Noor")),
)

private val LUMEN = COMMUNITIES[1]

/** The communities with icons (one still loading, one that fails: initials), and voice people with pictures. */
private val PICTURED_COMMUNITIES = listOf(
    COMMUNITIES[0].copy(iconFileId = "avatar-warm-couch"),
    COMMUNITIES[1].copy(iconFileId = "avatar-lumen"),
    COMMUNITIES[2].copy(iconFileId = "slow-trail"),
    COMMUNITIES[3].copy(iconFileId = "broken-synth"),
)

private val PICTURED_CHANNELS = LUMEN_CHANNELS.copy(
    voice = LUMEN_CHANNELS.voice.map { room ->
        room.copy(people = room.people.map { if (it.id == "u-priya" || it.id == "u-noor") it.copy(avatarFileId = "avatar-warm-${it.id}") else it })
    },
)

// Core's sentences; stories have no core to ask.
private val TLS = ConnectFailure.TlsRefused(
    "The connection isn't secure",
    "This device doesn't trust the server's certificate, or the server doesn't use HTTPS at that address.",
)
private val NOT_SEMAPHORE = ConnectFailure.NotSemaphore(
    "That isn't a Semaphore Chat server",
    "Something answered at that address, but not Semaphore Chat. Check the address.",
)

@Composable
private fun Connect(state: ConnectState) =
    ConnectScreen(state, onSchemeChange = {}, onUrlChange = ignore, onConnect = none, onContinue = none, onOpenWeb = ignore)

@Composable
private fun SignIn(state: SignInState) = SignInScreen(state, ignore, ignore, none, none, none, none)

@Composable
private fun Lounge(
    communities: Load<List<CommunitySummary>> = Load.Ready(COMMUNITIES),
    home: CommunityHomeModel? = CommunityHomeModel(LUMEN, Load.Ready(LUMEN_CHANNELS), online = 12),
    allOpen: Boolean = false,
    query: String = "",
    canCreate: Boolean = true,
    leave: CommunityLeaveModel = CommunityLeaveModel(),
    menuOpen: Boolean = false,
    menu: CommunityMenuModel = CommunityMenuModel(),
) = LoungeScreen(
    communities, home, allOpen, query, ignore, ignore, none, none, ignore, none,
    onOpenMembers = none,
    onAddCommunity = {},
    canCreateCommunity = canCreate,
    leave = leave,
    leaveActions = CommunityLeaveActions(none, none, none),
    menuOpenAtStart = menuOpen,
    menu = menu,
    menuActions = CommunityMenuActions(
        onInvite = none,
        onSettings = none,
        onCreateChannel = none,
        onMarkRead = none,
        onNotifications = none,
        entrance = MenuEntrance(TEST_ENTRANCE_WORDS.title, none),
    ),
)

private fun mutedHome(vararg ids: String) = CommunityHomeModel(
    LUMEN,
    Load.Ready(LUMEN_CHANNELS.copy(text = LUMEN_CHANNELS.text.map { it.copy(muted = it.id in ids) })),
    online = 12,
)

/** The server's refusal when the owner leaves (`MembershipService.remove`). */
private const val OWNER_CANT_LEAVE = "The owner can't leave the community. Transfer ownership first, or delete the community."

private const val LONG = "The Extremely Long Community Name That Never Ends, Really"

/** Core's words (`semaphore_core::compat`), which this module can't ask for. */
private const val TOO_OLD_TITLE = "This server needs an update"

private fun tooOldText(server: String) =
    "$server runs an older version than this app works with. Whoever runs it needs to update it to 0.16 or newer."

/** Every screen state: `screen-<screen>-<state>`. */
val SCREEN_STORIES: List<Story> = listOf(
    Story("screen-connect") { Connect(ConnectState()) },
    Story("screen-connect-probing") { Connect(ConnectState(url = "chat.lumen.studio", probing = true)) },
    Story("screen-connect-invalid") {
        Connect(ConnectState(url = "example.com/chat", urlError = "Enter only the server address, like chat.example.com"))
    },
    Story("screen-connect-unreachable") {
        Connect(ConnectState(url = "chat.lumen.stduio", failure = ConnectFailure.Unreachable))
    },
    Story("screen-connect-tls") { Connect(ConnectState(url = "192.168.1.20", failure = TLS)) },
    Story("screen-connect-not-semaphore") {
        Connect(ConnectState(url = "example.com", failure = NOT_SEMAPHORE))
    },
    Story("screen-connect-server-too-old") {
        Connect(ConnectState(url = "chat.lumen.studio", failure = ConnectFailure.ServerTooOld(TOO_OLD_TITLE, tooOldText("Lumen"))))
    },
    Story("screen-connect-needs-setup") {
        Connect(ConnectState(url = "new.lumen.studio", failure = ConnectFailure.NeedsSetup("https://new.lumen.studio")))
    },
    Story("screen-connect-failed") {
        Connect(ConnectState(url = "chat.lumen.studio", failure = ConnectFailure.Failed("Service Unavailable (503)")))
    },
    Story("screen-connect-http") {
        Connect(ConnectState(scheme = ServerScheme.Http, url = "192.168.1.20:3000"))
    },
    Story("screen-connect-insecure") {
        Connect(ConnectState(scheme = ServerScheme.Http, url = "192.168.1.20:3000", insecure = PLAIN_SERVER))
    },
    Story("screen-connect-session-ended") {
        Connect(ConnectState(url = "https://chat.lumen.studio", notice = "Your session ended. Sign in again."))
    },
    Story("screen-connect-banned") {
        Connect(ConnectState(url = "https://chat.lumen.studio", notice = "You were signed out because this account was banned."))
    },
    Story("screen-connect-password-changed") {
        Connect(
            ConnectState(
                url = "https://chat.lumen.studio",
                notice = "Your password was changed, so you were signed out. Sign in with the new password.",
            ),
        )
    },
    Story("screen-connect-signed-out-elsewhere") {
        Connect(ConnectState(url = "https://chat.lumen.studio", notice = "This device was signed out from another device. Sign in again."))
    },
    Story("screen-sign-in") { SignIn(SignInState(SERVER)) },
    Story("screen-sign-in-filled") { SignIn(SignInState(SERVER, username = "alexk", password = "hunter2")) },
    Story("screen-sign-in-busy") { SignIn(SignInState(SERVER, username = "alexk", password = "hunter2", busy = true)) },
    Story("screen-sign-in-error") {
        SignIn(SignInState(SERVER, username = "alexk", error = "Wrong username or password."))
    },
    Story("screen-sign-in-session-ended") {
        SignIn(SignInState(SERVER, username = "alexk", notice = "Your session ended. Sign in again."))
    },
    Story("screen-sign-in-banned") {
        SignIn(SignInState(SERVER, username = "alexk", notice = "You were signed out because this account was banned."))
    },
    Story("screen-sign-in-password-changed") {
        SignIn(
            SignInState(
                SERVER,
                username = "alexk",
                notice = "Your password was changed, so you were signed out. Sign in with the new password.",
            ),
        )
    },
    Story("screen-sign-in-signed-out-elsewhere") {
        SignIn(SignInState(SERVER, username = "alexk", notice = "This device was signed out from another device. Sign in again."))
    },
    Story("screen-sign-in-insecure") { SignIn(SignInState(PLAIN_SERVER)) },
    Story("screen-sign-in-long-name") {
        SignIn(SignInState(SERVER.copy(name = LONG, url = "https://a-very-long-subdomain.of-a-long-domain.example.com")))
    },
    Story("screen-start") { StartScreen(StartState.Starting, none, none) },
    Story("screen-start-restoring") { StartScreen(StartState.Restoring("https://chat.lumen.studio"), none, none) },
    Story("screen-start-unreachable") {
        StartScreen(
            StartState.Unreachable("https://chat.lumen.studio", "CLIENT_UNREACHABLE", "Can't reach the server."),
            none,
            none,
        )
    },
    Story("screen-start-unreachable-link-waiting") {
        StartScreen(
            StartState.Unreachable("https://chat.lumen.studio", "CLIENT_UNREACHABLE", "Can't reach the server."),
            none,
            none,
            linkWaiting = true,
        )
    },
    Story("screen-start-tls-refused") {
        StartScreen(
            StartState.Unreachable("https://chat.lumen.studio", "CLIENT_TLS", TLS.message, TLS.title),
            none,
            none,
        )
    },
    Story("screen-start-server-error") {
        StartScreen(
            StartState.Unreachable("https://chat.lumen.studio", "UNKNOWN", "The server answered with an error. Try again in a moment."),
            none,
            none,
        )
    },
    Story("screen-start-store-unreadable") {
        StartScreen(StartState.Unreachable("https://chat.lumen.studio", StartState.STORE_UNREADABLE, ""), none, none)
    },
    Story("screen-start-server-too-old") {
        StartScreen(StartState.TooOld("https://chat.lumen.studio", TOO_OLD_TITLE, tooOldText("Lumen")), none, none)
    },
    Story("screen-start-server-too-old-long-name") {
        StartScreen(StartState.TooOld("https://chat.lumen.studio", TOO_OLD_TITLE, tooOldText(LONG)), none, none)
    },
    Story("screen-start-failed") { StartScreen(StartState.StartFailed("the secret store could not be read"), none, none) },
    Story("screen-lounge") { Lounge() },
    Story("screen-lounge-pictures") {
        WithImages { Lounge(communities = Load.Ready(PICTURED_COMMUNITIES), home = CommunityHomeModel(PICTURED_COMMUNITIES[1], Load.Ready(PICTURED_CHANNELS))) }
    },
    Story("screen-lounge-sheet-pictures") {
        WithImages { Lounge(communities = Load.Ready(PICTURED_COMMUNITIES), home = CommunityHomeModel(PICTURED_COMMUNITIES[1], Load.Ready(PICTURED_CHANNELS)), allOpen = true) }
    },
    Story("screen-lounge-loading") { Lounge(communities = Load.Loading, home = null) },
    Story("screen-lounge-error") { Lounge(communities = Load.Failed("Service Unavailable (503)"), home = null) },
    Story("screen-lounge-sheet-error") { Lounge(communities = Load.Failed("Service Unavailable (503)"), home = null, allOpen = true) },
    Story("screen-lounge-no-communities") { Lounge(communities = Load.Ready(emptyList()), home = null) },
    Story("screen-lounge-no-communities-join-only") {
        Lounge(communities = Load.Ready(emptyList()), home = null, canCreate = false)
    },
    Story("screen-lounge-channels-loading") { Lounge(home = CommunityHomeModel(LUMEN, Load.Loading)) },
    Story("screen-lounge-channels-error") {
        Lounge(home = CommunityHomeModel(LUMEN, Load.Failed("Internal Server Error (500)")))
    },
    Story("screen-lounge-no-channels") {
        Lounge(home = CommunityHomeModel(LUMEN, Load.Ready(CommunityChannels(emptyList(), emptyList()))))
    },
    Story("screen-lounge-voice-only") {
        Lounge(home = CommunityHomeModel(LUMEN, Load.Ready(CommunityChannels(emptyList(), LUMEN_CHANNELS.voice))))
    },
    Story("screen-lounge-voice-crowd") {
        Lounge(home = CommunityHomeModel(LUMEN, Load.Ready(CommunityChannels(LUMEN_CHANNELS.text.take(2), listOf(CROWDED_ROOM)))))
    },
    Story("screen-lounge-long-names") {
        val long = CommunitySummary("c-long", LONG, mentions = 3)
        Lounge(
            communities = Load.Ready(listOf(long) + COMMUNITIES),
            home = CommunityHomeModel(
                long,
                Load.Ready(
                    CommunityChannels(
                        text = listOf(
                            TextChannelItem("a", "a-channel-name-that-goes-on-and-on-and-on-past-the-edge", unread = true, mentions = 3),
                            TextChannelItem("b", "another-quite-long-channel-name-for-wrapping"),
                        ),
                        voice = listOf(VoiceRoomItem("v", "A voice room with a name too long to fit on a phone", listOf(PersonItem("p", "Priya")))),
                    ),
                ),
            ),
        )
    },
    Story("screen-lounge-many-channels") {
        Lounge(
            home = CommunityHomeModel(
                LUMEN,
                Load.Ready(
                    CommunityChannels(
                        text = (1..40).map { TextChannelItem("t$it", "channel-$it", unread = it % 3 == 0, mentions = if (it % 7 == 0) it else 0) },
                        voice = LUMEN_CHANNELS.voice,
                    ),
                ),
            ),
        )
    },
    // #1237: muted channels are dimmed with no unread mark; a mention keeps its badge.
    Story("screen-lounge-muted") {
        Lounge(home = mutedHome("ch-general", "ch-dev", "ch-design"))
    },
    Story("screen-lounge-muted-selected") {
        WideLounge(home = mutedHome("ch-general", "ch-dev", "ch-design"), selectedChannelId = "ch-general")
    },
    // Every channel muted, as under a default level of Nothing.
    Story("screen-lounge-muted-all") {
        Lounge(home = mutedHome(*LUMEN_CHANNELS.text.map { it.id }.toTypedArray()))
    },
    Story("screen-lounge-many-communities") {
        val many = (1..12).map { CommunitySummary("c$it", "Community $it", mentions = if (it == 4) 7 else 0, unread = it % 2 == 0) }
        Lounge(communities = Load.Ready(many), home = CommunityHomeModel(many[3], Load.Ready(LUMEN_CHANNELS)))
    },
    Story("screen-lounge-voice-room-card-join") {
        Column(Modifier.padding(Tokens.Space.Sm)) {
            VoiceRoomCard(LUMEN_CHANNELS.voice[0], onJoin = none)
            VoiceRoomCard(LUMEN_CHANNELS.voice[1], onJoin = none)
            VoiceRoomCard(VoiceRoomItem("v", "A voice room with a name too long to fit on a phone", listOf(PersonItem("p", "Priya"))), onJoin = none)
            VoiceRoomCard(LUMEN_CHANNELS.voice[0])
        }
    },
    // H1: a room with one person, five with every mark, and thirty.
    Story("screen-lounge-voice-room-card-people") {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(Tokens.Space.Sm)) {
            VoiceRoomCard(VoiceRoomItem("v1", "One person", listOf(PersonItem("u-priya", "Priya", serverMuted = true))), onJoin = none)
            VoiceRoomCard(MARKED_ROOM, onJoin = none, onWatchLive = ignore, onOpenPerson = ignore)
            VoiceRoomCard(VoiceRoomItem("v30", "Thirty people", (1..30).map { PersonItem("u-$it", "Person $it", muted = it % 4 == 0) }), onJoin = none)
        }
    },
    Story("screen-lounge-sheet") { Lounge(allOpen = true) },
    // The community menu and Leave community's question.
    Story("screen-lounge-community-menu") { Lounge(menuOpen = true) },
    // #1186: an inviter (Invite people and Community settings > Invites), and the rights still loading.
    Story("screen-lounge-community-menu-inviter") { Lounge(menuOpen = true, menu = CommunityMenuModel.of(CommunityRights(createInvite = true))) },
    Story("screen-lounge-community-menu-loading") { Lounge(menuOpen = true, menu = CommunityMenuModel.of(null)) },
    // #1187: CREATE_CHANNEL adds the menu's Create channel and a "+" on "Channels".
    Story("screen-lounge-channel-creator") { Lounge(menu = CommunityMenuModel.of(CommunityRights(createChannel = true))) },
    Story("screen-lounge-community-menu-admin") {
        Lounge(menuOpen = true, menu = CommunityMenuModel.of(CommunityRights(createInvite = true, createChannel = true, updateChannel = true)))
    },
    Story("screen-lounge-leave") { Lounge(leave = CommunityLeaveModel(LeavePhase.Confirming)) },
    Story("screen-lounge-leave-in-call") { Lounge(leave = CommunityLeaveModel(LeavePhase.Confirming, inCall = true)) },
    Story("screen-lounge-leave-working") { Lounge(leave = CommunityLeaveModel(LeavePhase.Working)) },
    Story("screen-lounge-leave-owner-refused") { Lounge(leave = CommunityLeaveModel(LeavePhase.Failed(OWNER_CANT_LEAVE))) },
    Story("screen-lounge-sheet-filtered") { Lounge(allOpen = true, query = "tr") },
    Story("screen-lounge-sheet-no-match") { Lounge(allOpen = true, query = "zzz") },
    Story("screen-lounge-sheet-no-communities") {
        Lounge(communities = Load.Ready(emptyList()), home = null, allOpen = true)
    },
)

/**
 * The Lounge for the wide stories: the Lumen community's list with [selectedChannelId] open, and
 * [centre] beside it (the community home when null); [callSlot] is the call bar under the list.
 * A phone shows [phonePane] only.
 */
@Composable
internal fun WideLounge(
    home: CommunityHomeModel? = CommunityHomeModel(LUMEN, Load.Ready(LUMEN_CHANNELS), online = 12),
    selectedChannelId: String? = null,
    phonePane: PhonePane = PhonePane.Left,
    callSlot: (@Composable () -> Unit)? = null,
    right: (@Composable () -> Unit)? = null,
    rightLabel: String = "",
    centre: (@Composable () -> Unit)? = null,
) = LoungeScreen(
    Load.Ready(COMMUNITIES), home, false, "", ignore, ignore, none, none, ignore, none,
    onOpenMembers = none,
    onAddCommunity = {},
    leaveActions = CommunityLeaveActions(none, none, none),
    menuActions = CommunityMenuActions(onInvite = none, onSettings = none, onCreateChannel = none, onMarkRead = none, onNotifications = none),
    selectedChannelId = selectedChannelId,
    centre = centre,
    phonePane = phonePane,
    callSlot = callSlot,
    right = right,
    rightLabel = rightLabel,
)

/** Lumen's id of the `design` channel (the chat the wide stories open). */
internal const val WIDE_CHANNEL = "ch-design"

/** Lumen with only voice rooms: no text channel to open. */
internal val WIDE_VOICE_ONLY = CommunityHomeModel(LUMEN, Load.Ready(CommunityChannels(emptyList(), LUMEN_CHANNELS.voice)), online = 12)

internal val WIDE_LOADING = CommunityHomeModel(LUMEN, Load.Loading, online = 12)


/**
 * The settings frame for the wide stories (design/guide/layouts.md "Settings with side
 * navigation"): the section [list] beside the open page [content], which hides its Back arrow like
 * a first-level section. A phone shows [phonePane] only, the page drawn as its own screen.
 */
@Composable
internal fun WideSettings(
    phonePane: PhonePane = PhonePane.Centre,
    list: @Composable () -> Unit,
    content: @Composable () -> Unit,
) = SettingsLayout(
    nav = list,
    navLabel = SettingsPaneText.SECTIONS,
    content = { CompositionLocalProvider(LocalFirstLevelBeside provides true) { content() } },
    contentLabel = SettingsPaneText.PAGE,
    phonePane = phonePane,
    phoneContentBare = true,
    phonePaneTitles = false,
)
