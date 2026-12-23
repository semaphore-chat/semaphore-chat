// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.kit.stories.WithRoleColours
import app.semaphorechat.android.kit.stories.STORY_PINK
import app.semaphorechat.android.kit.stories.STORY_GREEN
import app.semaphorechat.android.screens.FriendConfirm
import app.semaphorechat.android.screens.FriendConfirmDialog
import app.semaphorechat.android.screens.ProfileFriendActions
import app.semaphorechat.android.screens.ProfileFriendButtons
import app.semaphorechat.android.screens.ProfileFriendModel
import app.semaphorechat.android.screens.Relation
import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.MemberItem
import app.semaphorechat.android.screens.MessagePhase
import app.semaphorechat.android.screens.ProfileCard
import app.semaphorechat.android.screens.ProfileSheet
import app.semaphorechat.android.screens.ProfileSheetActions
import app.semaphorechat.android.screens.ProfileState
import app.semaphorechat.android.screens.profileModel

/** Friday 18 September 2026, 20:30 UTC. */
private const val NOW = 1_789_763_400_000L
private val FORMAT = ChatFormat.fixed(NOW)

/** 12 March 2025. */
private const val JOINED = 1_741_780_800_000L

private val PRIYA = ProfileCard(
    id = "u-priya",
    name = "Priya Raman",
    username = "priya",
    avatarFileId = "avatar-warm-priya",
    bannerFileId = "img-banner",
    status = "Shipping the beta",
    bio = "Design lead at Lumen. Ask me about type, colour and why the button is that shade of blue.",
)

private val PRIYA_MEMBER = MemberItem(
    "u-priya",
    "Priya Raman",
    role = "Admin",
    rolePosition = 1,
    roles = listOf("Admin", "Design", "Event Hosts"),
    online = true,
    joinedAtMs = JOINED,
)

private val MANY_ROLES = listOf(
    "Admin", "Moderator", "Design", "Event Hosts", "Voice Regulars", "Beta Testers", "Translators", "Night Owls", "Bots Wrangler",
)

private val PLAIN = ProfileCard(id = "u-sam", name = "sam", username = "sam")

private const val LONG_NAME = "Someone With A Display Name Long Enough To Never Fit On One Phone Row"
private val LONG_BIO = List(12) { "A long About me that goes on, line after line, past the sheet's height." }.joinToString(" ")

@Composable
private fun UnderChannel() = ChatScreen(
    ChatHeaderModel("general", community = "Lumen Studio", members = true),
    ChatModel(face = ChatFace.Ready, atStart = true),
    FORMAT,
    ChatActions(),
)

@Composable
private fun Profile(
    state: ProfileState,
    member: MemberItem? = null,
    dmOnline: Boolean? = null,
    dmIdle: Boolean = false,
    message: MessagePhase = MessagePhase.Idle,
    images: Boolean = false,
    moreActions: Boolean = false,
    friend: ProfileFriendModel? = null,
) {
    val sheet = @Composable {
        UnderChannel()
        ProfileSheet(
            open = true,
            model = profileModel(state, member, dmOnline, message, FORMAT, dmIdle),
            actions = ProfileSheetActions(),
            moreActions = when {
                friend != null -> { { ProfileFriendButtons(friend, ProfileFriendActions()) } }
                moreActions -> { { Button("Add friend", onClick = {}, variant = ButtonVariant.Soft, fullWidth = true) } }
                else -> null
            },
        )
    }
    if (images) WithImages { sheet() } else sheet()
}

/** A person's profile sheet (`screen-profile-*`): each state the sheet has. */
val PROFILE_STORIES: List<Story> = listOf(
    Story("screen-profile-member") { Profile(ProfileState.Ready(PRIYA), PRIYA_MEMBER, images = true) },
    Story("screen-profile-role-colours") {
        WithRoleColours {
            Profile(ProfileState.Ready(PRIYA), PRIYA_MEMBER.copy(roleColours = listOf(STORY_PINK, STORY_GREEN, null)), images = true)
        }
    },
    Story("screen-profile-no-banner") { Profile(ProfileState.Ready(PRIYA.copy(bannerFileId = null, avatarFileId = null)), PRIYA_MEMBER) },
    Story("screen-profile-plain") { Profile(ProfileState.Ready(PLAIN), MemberItem("u-sam", "sam", online = false, joinedAtMs = JOINED)) },
    Story("screen-profile-dm") { Profile(ProfileState.Ready(PRIYA.copy(status = null)), dmOnline = true, images = true) },
    Story("screen-profile-no-context") { Profile(ProfileState.Ready(PLAIN.copy(bio = "Just here for the voice rooms."))) },
    Story("screen-profile-me") { Profile(ProfileState.Ready(PRIYA.copy(isMe = true)), PRIYA_MEMBER, images = true) },
    Story("screen-profile-loading") { Profile(ProfileState.Loading) },
    Story("screen-profile-not-found") { Profile(ProfileState.NotFound) },
    Story("screen-profile-error") { Profile(ProfileState.Failed("Service Unavailable (503)")) },
    Story("screen-profile-message-busy") { Profile(ProfileState.Ready(PRIYA), PRIYA_MEMBER, message = MessagePhase.Working) },
    Story("screen-profile-message-failed") {
        Profile(ProfileState.Ready(PRIYA), PRIYA_MEMBER, message = MessagePhase.Failed("The server answered with an error. Try again in a moment."))
    },
    Story("screen-profile-long") {
        Profile(
            ProfileState.Ready(
                PRIYA.copy(
                    name = LONG_NAME,
                    username = "someone_with_a_username_that_is_also_far_too_long_for_a_phone",
                    status = "A status line that runs well past the edge of a phone screen and keeps going",
                    bio = LONG_BIO,
                ),
            ),
            PRIYA_MEMBER.copy(
                role = "Community Events Coordinator And Then Some",
                roles = listOf("Community Events Coordinator And Then Some And Then Even More Words", "Admin"),
            ),
            images = true,
        )
    },
    Story("screen-profile-many-roles") { Profile(ProfileState.Ready(PRIYA.copy(bio = null)), PRIYA_MEMBER.copy(roles = MANY_ROLES)) },
    Story("screen-profile-more-actions") { Profile(ProfileState.Ready(PRIYA), PRIYA_MEMBER, moreActions = true) },
    // The friend and block actions in the slot (#1174), for each place you can stand.
    Story("screen-profile-friend-none") { Profile(ProfileState.Ready(PLAIN), friend = ProfileFriendModel(Relation.None)) },
    Story("screen-profile-friend-sent") { Profile(ProfileState.Ready(PLAIN), friend = ProfileFriendModel(Relation.Sent("f1"))) },
    Story("screen-profile-friend-received") { Profile(ProfileState.Ready(PLAIN), friend = ProfileFriendModel(Relation.Received("f1"))) },
    Story("screen-profile-friend-friends") { Profile(ProfileState.Ready(PRIYA), PRIYA_MEMBER, friend = ProfileFriendModel(Relation.Friends("f1"))) },
    Story("screen-profile-friend-blocked") { Profile(ProfileState.Ready(PLAIN), friend = ProfileFriendModel(Relation.Blocked)) },
    Story("screen-profile-friend-busy") { Profile(ProfileState.Ready(PLAIN), friend = ProfileFriendModel(Relation.None, busy = true)) },
    Story("screen-profile-friend-failed") {
        Profile(ProfileState.Ready(PLAIN), friend = ProfileFriendModel(Relation.None, error = "The server answered with an error. Try again in a moment."))
    },
    Story("screen-profile-block-confirm") {
        Profile(ProfileState.Ready(PLAIN), friend = ProfileFriendModel(Relation.Friends("f1")))
        FriendConfirmDialog(FriendConfirm.Block("u-sam", "sam"), busy = false, error = null, onConfirm = {}, onCancel = {})
    },
    Story("screen-profile-remove-failed") {
        Profile(ProfileState.Ready(PRIYA), PRIYA_MEMBER, friend = ProfileFriendModel(Relation.Friends("f1")))
        FriendConfirmDialog(FriendConfirm.Remove("f1", "Priya Raman"), busy = false, error = "Can't reach the server.", onConfirm = {}, onCancel = {})
    },
)
