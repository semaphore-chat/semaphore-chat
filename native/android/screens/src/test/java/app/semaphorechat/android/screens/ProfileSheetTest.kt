// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.click
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.longClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.ProfileCoverText
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.MentionTarget
import app.semaphorechat.android.kit.chat.MessageRow
import app.semaphorechat.android.kit.chat.PieceKind
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The profile sheet in each state, and its ways in: a member row, a message's author, a mention. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ProfileSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun themed(content: @Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }

    private val format = ChatFormat.fixed(1_789_763_400_000L)

    /** 12 March 2025, 12:00 UTC. */
    private val joined = 1_741_780_800_000L

    private val ann = ProfileCard("u-ann", "Ann Lee", "ann", status = "Shipping", bio = "Hello there")

    private fun sheet(model: ProfileModel, actions: ProfileSheetActions = ProfileSheetActions()) = themed {
        ProfileSheet(open = true, model = model, actions = actions)
    }

    @Test
    fun aMembersProfileShowsWhatTheCommunityKnows() {
        sheet(profileModel(ProfileState.Ready(ann), MemberItem("u-ann", "Ann Lee", role = "Admin", online = true, joinedAtMs = joined), null, MessagePhase.Idle, format))
        rule.onNodeWithText("Ann Lee").assertExists()
        rule.onNodeWithText("@ann").assertExists()
        rule.onNodeWithText("Shipping").assertExists()
        rule.onNodeWithText(ProfileText.ABOUT).assertExists()
        rule.onNodeWithText("Hello there").assertExists()
        rule.onNodeWithText(ProfileText.MEMBER_SINCE).assertExists()
        rule.onNodeWithText("Mar 12, 2025").assertExists()
        rule.onNodeWithText(ProfileText.ROLES).assertExists()
        rule.onNodeWithText("Admin").assertExists()
        rule.onNodeWithText(ProfileText.MESSAGE).assertExists()
        rule.onNodeWithText(ProfileText.EDIT).assertDoesNotExist()
        // The avatar carries the presence, so it is named with it.
        rule.onNodeWithContentDescription("Ann Lee").assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "online"))
        rule.onNodeWithTag(ProfileCoverText.BANNER_TAG, useUnmergedTree = true).assertExists()
    }

    @Test
    fun everyRoleTheyHoldIsShownHighestFirst() {
        val member = MemberItem("u-ann", "Ann Lee", role = "Admin", rolePosition = 1, roles = listOf("Admin", "Moderator", "Event Hosts"), joinedAtMs = joined)
        val model = profileModel(ProfileState.Ready(ann), member, null, MessagePhase.Idle, format)
        assertEquals(listOf("Admin", "Moderator", "Event Hosts"), model.roles)
        sheet(model)
        rule.onNodeWithText(ProfileText.ROLES).assertExists()
        listOf("Admin", "Moderator", "Event Hosts").forEach { rule.onNodeWithText(it).assertExists() }
    }

    @Test
    fun aMemberWithOnlyTheDefaultRoleHasNoRolesSection() {
        sheet(profileModel(ProfileState.Ready(ann), MemberItem("u-ann", "Ann Lee", online = true, joinedAtMs = joined), null, MessagePhase.Idle, format))
        rule.onNodeWithText(ProfileText.MEMBER_SINCE).assertExists()
        rule.onNodeWithText(ProfileText.ROLES).assertDoesNotExist()
    }

    @Test
    fun outsideACommunityThereIsNoRoleNorMemberSince() {
        sheet(profileModel(ProfileState.Ready(ann.copy(status = null, bio = null)), null, null, MessagePhase.Idle, format))
        rule.onNodeWithText(ProfileText.MEMBER_SINCE).assertDoesNotExist()
        rule.onNodeWithText(ProfileText.ROLES).assertDoesNotExist()
        rule.onNodeWithText(ProfileText.ABOUT).assertDoesNotExist()
        // No presence known: no "Online"/"Offline" line, and the avatar is decorative.
        rule.onNodeWithText(ProfileText.ONLINE).assertDoesNotExist()
        rule.onNodeWithText(ProfileText.OFFLINE).assertDoesNotExist()
        rule.onNodeWithContentDescription("Ann Lee").assertDoesNotExist()
    }

    @Test
    fun messageAsks() {
        var asked = 0
        sheet(profileModel(ProfileState.Ready(ann), null, true, MessagePhase.Idle, format), ProfileSheetActions(onMessage = { asked++ }))
        rule.onNode(hasText(ProfileText.MESSAGE) and hasClickAction()).performClick()
        assertEquals(1, asked)
    }

    @Test
    fun aBusyMessageSaysSo() {
        sheet(ProfileModel(ProfileState.Ready(ann), message = MessagePhase.Working))
        rule.onNodeWithText(ProfileText.MESSAGE)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Busy"))
    }

    @Test
    fun aFailedMessageSaysWhy() {
        sheet(ProfileModel(ProfileState.Ready(ann), message = MessagePhase.Failed("Nope")))
        rule.onNodeWithText(ProfileText.MESSAGE_FAILED).assertExists()
        rule.onNodeWithText("Nope").assertExists()
    }

    @Test
    fun anIdleMemberShowsTheAwayDotAndIdleText() {
        val member = MemberItem("u-ann", "Ann Lee", online = true, idle = true, joinedAtMs = joined)
        val model = profileModel(ProfileState.Ready(ann.copy(status = null)), member, null, MessagePhase.Idle, format)
        sheet(model)
        rule.onNodeWithText(ProfileText.IDLE).assertExists()
        // The kit's dot keeps its own "away" word; the screen's text says "Idle".
        rule.onNodeWithContentDescription("Ann Lee").assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "away"))
    }

    @Test
    fun yourOwnProfileOffersEditInsteadOfMessage() {
        var edits = 0
        sheet(ProfileModel(ProfileState.Ready(ann.copy(isMe = true))), ProfileSheetActions(onEdit = { edits++ }))
        rule.onNodeWithText(ProfileText.MESSAGE).assertDoesNotExist()
        rule.onNode(hasText(ProfileText.EDIT) and hasClickAction()).performClick()
        assertEquals(1, edits)
    }

    @Test
    fun aDeletedUserSaysSoWithNoActions() {
        sheet(ProfileModel(ProfileState.NotFound))
        rule.onNodeWithText(ProfileText.NOT_FOUND).assertExists()
        rule.onNodeWithText(ProfileText.MESSAGE).assertDoesNotExist()
    }

    @Test
    fun aFailureOffersTryAgain() {
        var retries = 0
        sheet(ProfileModel(ProfileState.Failed("Service Unavailable (503)")), ProfileSheetActions(onRetry = { retries++ }))
        rule.onNodeWithText(ProfileText.FAILED).assertExists()
        rule.onNodeWithText(ProfileText.TRY_AGAIN).performClick()
        assertEquals(1, retries)
    }

    @Test
    fun aMemberRowOpensTheirProfile() {
        var opened: String? = null
        themed {
            MembersSheet(
                open = true,
                model = MembersModel(Load.Ready(listOf(MemberItem("u-ann", "Ann", online = true)))),
                onRetry = {},
                onClose = {},
                onOpen = { opened = it },
            )
        }
        rule.onNodeWithText("Ann").performClick()
        assertEquals("u-ann", opened)
    }

    @Test
    fun aDmDetailsRowOpensTheirProfile() {
        var opened: String? = null
        themed {
            DmDetailsSheet(
                open = true,
                model = DmDetailsModel("Ann", isGroup = false, members = listOf(DmMember("u-ann", "Ann", "ann"))),
                actions = DmDetailsActions(onOpenPerson = { opened = it }),
            )
        }
        rule.onNodeWithText("@ann").performClick()
        assertEquals("u-ann", opened)
    }

    private fun message(authorId: String, author: String, pieces: List<ChatPiece>) =
        ChatMessage(1, "m1", authorId, author, 1_789_763_400_000L, pieces)

    private fun chatWith(message: ChatMessage, onOpenProfile: (String) -> Unit) = themed {
        ChatScreen(
            ChatHeaderModel("general"),
            ChatModel(face = ChatFace.Ready, atStart = true, messages = listOf(message)),
            format,
            ChatActions(onOpenProfile = onOpenProfile),
        )
    }

    @Test
    fun aMessagesAuthorOpensTheirProfile() {
        var opened: String? = null
        chatWith(message("u-ann", "Ann", listOf(ChatPiece("hi"))), onOpenProfile = { opened = it })
        rule.onNodeWithTag(ChatKitText.AUTHOR_TAG).performClick()
        assertEquals("u-ann", opened)
    }

    @Test
    fun aUserMentionOpensTheirProfileAndAChannelMentionItsChannel() {
        val profiles = mutableListOf<String>()
        val channels = mutableListOf<Pair<String, String>>()
        val actions = ChatActions(onOpenProfile = { profiles += it }, onOpenChannel = { community, channel -> channels += community to channel })
        openMention(MentionTarget.User("u-ann"), actions)
        openMention(MentionTarget.Channel("ch-dev", "c-1"), actions)
        openMention(MentionTarget.None, actions)
        openMention(MentionTarget.Hidden, actions)
        assertEquals(listOf("u-ann"), profiles)
        assertEquals(listOf("c-1" to "ch-dev"), channels)
    }

    @Test
    fun tappingARenderedMentionOpensTheMentionedPersonNotTheAuthor() {
        var opened: String? = null
        val actions = ChatActions(onOpenProfile = { opened = it })
        val words = "hey @Ann look"
        themed {
            MessageRow(
                "Bo",
                "u-bo",
                "8:30 PM",
                listOf(
                    ChatPiece("hey "),
                    ChatPiece("@Ann", PieceKind.Mention(MentionTarget.User("u-ann"))),
                    ChatPiece(" look"),
                ),
                onMention = { openMention(it, actions) },
                onAuthor = { actions.onOpenProfile("u-bo") },
            )
        }
        // A touch on the mention's own glyphs, found from the drawn text's layout.
        val text = rule.onNodeWithText(words, useUnmergedTree = true)
        val layouts = mutableListOf<TextLayoutResult>()
        text.fetchSemanticsNode().config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts)
        val glyph = layouts.first().getBoundingBox(words.indexOf("@Ann") + 1)
        text.performTouchInput { click(glyph.center) }
        assertEquals("u-ann", opened)
    }

    @Test
    fun aMessageWithNoAuthorIdHasNoProfileToOpen() {
        chatWith(message("", "System", listOf(ChatPiece("hi"))), onOpenProfile = {})
        rule.onNodeWithTag(ChatKitText.AUTHOR_TAG).assertDoesNotExist()
    }

    @Test
    fun aLongPressOnTheAuthorStillOpensTheMessageActions() {
        var opened = 0
        var actions = 0
        themed {
            MessageRow("Ann", "u-ann", "8:30 PM", listOf(ChatPiece("hi")), onLongPress = { actions++ }, onAuthor = { opened++ })
        }
        rule.onNodeWithTag(ChatKitText.AUTHOR_TAG).performTouchInput { longClick() }
        assertEquals(1, actions)
        assertEquals(0, opened)
        rule.onNodeWithTag(ChatKitText.AUTHOR_TAG).performClick()
        assertEquals(1, opened)
    }
}
