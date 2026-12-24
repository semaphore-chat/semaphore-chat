// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.screens.MembersText
import app.semaphorechat.android.kit.stories.WithRoleColours
import app.semaphorechat.android.kit.stories.STORY_PINK
import app.semaphorechat.android.kit.stories.STORY_GREEN
import app.semaphorechat.android.kit.stories.STORY_BLUE
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.CommunityHomeModel
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LoungeScreen
import app.semaphorechat.android.screens.MemberItem
import app.semaphorechat.android.screens.MembersModel
import app.semaphorechat.android.screens.MembersSheet
import app.semaphorechat.android.screens.TextChannelItem

/** Friday 18 September 2026, 20:30 UTC. */
private const val NOW = 1_789_763_400_000L
private val FORMAT = ChatFormat.fixed(NOW)
private val none: () -> Unit = {}
private val ignore: (String) -> Unit = {}

private val LUMEN = CommunitySummary("c-lumen", "Lumen Studio")

private val MIXED = listOf(
    MemberItem("u-alex", "Alex", role = "Admin", rolePosition = 1, online = true, status = "Shipping the beta"),
    MemberItem("u-priya", "Priya Raman", role = "Admin", rolePosition = 1, online = true, inRoom = "Lounge"),
    MemberItem("u-sam", "Sam", role = "Moderator", rolePosition = 2, online = true),
    MemberItem("u-noor", "Noor", online = true, inRoom = "Lounge"),
    MemberItem("u-diego", "Diego", online = true, status = "On a plane until Monday"),
    MemberItem("u-mae", "Mae", online = false),
    MemberItem("u-ivan", "Ivan", role = "Moderator", rolePosition = 2, online = false),
    MemberItem("u-kai", "kai", online = false, status = "Back next week"),
)

/** A private channel's own members (core's `channel_members`): no roles, so Online and Offline only. */
private val PRIVATE = listOf(
    MemberItem("u-alex", "Alex", online = true, status = "Shipping the beta"),
    MemberItem("u-priya", "Priya Raman", online = true),
    MemberItem("u-ivan", "Ivan", online = false),
)

private const val LONG_ONE = "Priya Raman With A Very Long Display Name"

private val COLOURED = listOf(
    MemberItem("u-alex", "Alex", role = "Admin", roleId = "admin", rolePosition = 1, online = true, colour = STORY_PINK, status = "Shipping the beta"),
    MemberItem("u-priya", LONG_ONE, role = "Admin", roleId = "admin", rolePosition = 1, online = true, colour = STORY_PINK),
    MemberItem("u-sam", "Sam", role = "Moderator", roleId = "mods", rolePosition = 2, online = true, colour = STORY_GREEN),
    MemberItem("u-noor", "Noor", online = true, colour = STORY_BLUE),
    MemberItem("u-diego", "Diego", online = true),
    MemberItem("u-ivan", "Ivan", role = "Moderator", roleId = "mods", rolePosition = 2, online = false, colour = STORY_GREEN),
)

private const val LONG_NAME = "Someone With A Display Name Long Enough To Never Fit On One Phone Row"
private const val LONG_ROLE = "Community Events Coordinator"

private val FIRST = listOf("Ava", "Ben", "Cleo", "Dev", "Eli", "Fay", "Gus", "Hana", "Ines", "Jon", "Kit", "Lia")
private val LAST = listOf("Park", "Okafor", "Silva", "Novak", "Haddad")

/** Sixty members: a page of online, more offline, a few with roles. */
private val MANY = FIRST.flatMapIndexed { i, first ->
    LAST.mapIndexed { j, last ->
        val n = i * LAST.size + j
        MemberItem(
            "u-$n",
            "$first $last",
            role = if (n % 11 == 0) "Moderator" else null,
            rolePosition = if (n % 11 == 0) 2 else null,
            online = n % 3 == 0,
            status = if (n % 7 == 0) "Around in the evenings" else null,
        )
    }
}

@Composable
private fun UnderChannel() = ChatScreen(
    ChatHeaderModel("general", community = "Lumen Studio", members = true),
    ChatModel(face = ChatFace.Ready, atStart = true),
    FORMAT,
    ChatActions(),
)

@Composable
private fun Members(model: MembersModel) {
    UnderChannel()
    MembersSheet(open = true, model = model, onRetry = none, onClose = none)
}

@Composable
private fun Home(online: Int?) = LoungeScreen(
    Load.Ready(listOf(LUMEN)),
    CommunityHomeModel(
        LUMEN,
        Load.Ready(CommunityChannels(listOf(TextChannelItem("ch-general", "general"), TextChannelItem("ch-dev", "dev")), emptyList())),
        online = online,
    ),
    false, "", ignore, ignore, none, none, ignore, none,
    onOpenMembers = none,
)

/** The community's members sheet (`screen-members-*`) and its two ways in. */
val MEMBERS_STORIES: List<Story> = listOf(
    Story("screen-members-mixed") { Members(MembersModel(Load.Ready(MIXED))) },
    Story("screen-members-idle") { Members(MembersModel(Load.Ready(MIXED.map { if (it.id == "u-noor") it.copy(idle = true) else it }))) },
    Story("screen-members-all-offline") { Members(MembersModel(Load.Ready(MIXED.map { it.copy(online = false) }))) },
    Story("screen-members-empty") { Members(MembersModel(Load.Ready(emptyList()))) },
    Story("screen-members-loading") { Members(MembersModel(Load.Loading)) },
    Story("screen-members-error") { Members(MembersModel(Load.Failed("Service Unavailable (503)"))) },
    Story("screen-members-private-ready") { Members(MembersModel(Load.Ready(PRIVATE))) },
    Story("screen-members-private-failed") { Members(MembersModel(Load.Failed("Can't reach the server. Check your connection and try again."))) },
    Story("screen-members-long") { Members(MembersModel(Load.Ready(MANY))) },
    Story("screen-members-truncated") { Members(MembersModel(Load.Ready(MANY), truncated = true)) },
    Story("screen-members-pictures") {
        // Pictures online and offline (the dimmed row keeps its picture); a loading one and a broken
        // one keep their initials.
        WithImages {
            Members(
                MembersModel(
                    Load.Ready(
                        listOf(
                            MIXED[0].copy(avatarFileId = "avatar-warm-alex"),
                            MIXED[1].copy(avatarFileId = "avatar-priya"),
                            MIXED[2].copy(avatarFileId = "slow-sam"),
                            MIXED[3].copy(avatarFileId = "broken-noor"),
                            MIXED[5].copy(avatarFileId = "avatar-mae"),
                            MIXED[6],
                        ),
                    ),
                ),
            )
        }
    },
    Story("screen-members-long-names") {
        Members(
            MembersModel(
                Load.Ready(
                    listOf(
                        MemberItem("u-long", LONG_NAME, role = LONG_ROLE, rolePosition = 1, online = true, status = "A status line that runs well past the edge of a phone screen"),
                        MemberItem("u-long2", LONG_NAME + " Again", online = true, inRoom = "A voice room with a name too long to fit"),
                        MemberItem("u-long3", "An Offline Person With A Very Long Name Indeed", role = LONG_ROLE, rolePosition = 1, online = false),
                    ) + MIXED.take(3),
                ),
            ),
        )
    },
    // Role groups with coloured names (an offline one stays dim), and a cut online list.
    Story("screen-members-role-colours") { WithRoleColours { Members(MembersModel(Load.Ready(COLOURED), onlineTotal = 5)) } },
    Story("screen-members-online-cut") {
        WithRoleColours { Members(MembersModel(Load.Ready(COLOURED), truncated = true, onlineTotal = 1_240, onlineTruncated = true)) }
    },
    Story("screen-members-offline-cut") { Members(MembersModel(Load.Ready(MIXED), truncated = true, onlineTotal = 5)) },
    Story("screen-chat-header-members") { UnderChannel() },
    Story("screen-community-home-online") { Home(online = 12) },
    Story("screen-community-home-members") { Home(online = null) },
)

/** The members beside the chat at Wide, and the sheet below. */
internal val PANEL_MEMBERS_STORIES: List<Story> = listOf(
    Story("screen-panel-members", ALL_STORY_SIZES) { PanelMembers(MembersModel(Load.Ready(MIXED))) },
    Story("screen-panel-members-long", ALL_STORY_SIZES) {
        WithRoleColours { PanelMembers(MembersModel(Load.Ready(COLOURED + MANY), truncated = true, onlineTotal = 1_240, onlineTruncated = true)) }
    },
    Story("screen-panel-members-loading", ALL_STORY_SIZES) { PanelMembers(MembersModel(Load.Loading)) },
)

@Composable
private fun PanelMembers(model: MembersModel) = WithSidePanel(MembersText.TITLE, wideChat = { WideChat(listShown = true) }) { inPanel ->
    MembersSheet(open = true, model = model, onRetry = none, onClose = none, inPanel = inPanel)
}
