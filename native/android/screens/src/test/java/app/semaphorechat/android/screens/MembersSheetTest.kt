// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.text.TextLayoutResult
import app.semaphorechat.android.kit.stories.STORY_PINK
import app.semaphorechat.android.kit.stories.WithRoleColours
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.runtime.CompositionLocalProvider
import app.semaphorechat.android.kit.AvatarImages
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalAvatarImages
import app.semaphorechat.android.kit.chat.ImageLoad
import kotlinx.coroutines.flow.MutableStateFlow
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The members sheet and its ways in, as a reader meets them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class MembersSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun themed(content: @androidx.compose.runtime.Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }

    private val format = ChatFormat.fixed(1_789_763_400_000L)

    @Test
    fun groupsAreHeadingsAndAnOfflineRowSaysSo() {
        themed {
            MembersSheet(
                open = true,
                model = MembersModel(
                    Load.Ready(
                        listOf(
                            MemberItem("u-a", "Ann", role = "Admin", rolePosition = 1, online = true),
                            MemberItem("u-b", "Bo", online = false, status = "Away"),
                        ),
                    ),
                ),
                onRetry = {},
                onClose = {},
            )
        }
        rule.onNodeWithText("1 online").assertExists()
        rule.onNodeWithText("Admin — 1").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
        rule.onNodeWithText("Offline — 1").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
        rule.onNodeWithText("Bo", useUnmergedTree = false)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "offline"))
        rule.onNodeWithText("Ann", useUnmergedTree = false)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Admin, online"))
        rule.onNodeWithText("Away", useUnmergedTree = true).assertExists()
    }

    @Test
    fun aMemberWithAnAvatarAsksForItsPictureAndOneWithoutDoesNot() {
        val asked = mutableListOf<Pair<String, AvatarSize>>()
        val images = AvatarImages { id, size -> asked += id to size; MutableStateFlow(ImageLoad.Loading) }
        themed {
            CompositionLocalProvider(LocalAvatarImages provides images) {
                MembersSheet(
                    open = true,
                    model = MembersModel(
                        Load.Ready(
                            listOf(
                                MemberItem("u-a", "Ann", online = true, avatarFileId = "f-ann"),
                                MemberItem("u-b", "Bo", online = false, avatarFileId = "f-bo"),
                                MemberItem("u-c", "Cy", online = true),
                            ),
                        ),
                    ),
                    onRetry = {},
                    onClose = {},
                )
            }
        }
        rule.waitForIdle()
        // Offline members keep their pictures too (dimmed with the row).
        assertEquals(setOf("f-ann", "f-bo"), asked.map { it.first }.toSet())
    }

    @Test
    fun rolesNamedOnlineAndOfflineSitBesideThePlainGroups() {
        // Role names are free text: a role called "Online" (or "Offline") makes a second group
        // with the same title, which must not collide with the plain ones.
        themed {
            MembersSheet(
                open = true,
                model = MembersModel(
                    Load.Ready(
                        listOf(
                            MemberItem("u-a", "Ann", role = "Online", rolePosition = 1, online = true),
                            MemberItem("u-b", "Bo", online = true),
                            MemberItem("u-c", "Cy", role = "Offline", rolePosition = 2, online = true),
                            MemberItem("u-d", "Di", online = false),
                        ),
                    ),
                ),
                onRetry = {},
                onClose = {},
            )
        }
        rule.onAllNodesWithText("Online — 1", useUnmergedTree = true).assertCountEquals(2)
        rule.onAllNodesWithText("Offline — 1", useUnmergedTree = true).assertCountEquals(2)
        listOf("Ann", "Bo", "Cy", "Di").forEach { rule.onNodeWithText(it, useUnmergedTree = true).assertExists() }
    }

    @Test
    fun aFailureOffersTryAgainAndEmptySaysSo() {
        var retried = 0
        themed { MembersSheet(open = true, model = MembersModel(Load.Failed("Service Unavailable (503)")), onRetry = { retried++ }, onClose = {}) }
        rule.onNodeWithText(MembersText.FAILED).assertExists()
        rule.onNodeWithText(MembersText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun anEmptyCommunitySaysSo() {
        themed { MembersSheet(open = true, model = MembersModel(Load.Ready(emptyList())), onRetry = {}, onClose = {}) }
        rule.onNodeWithText(MembersText.EMPTY).assertExists()
    }

    @Test
    fun aChannelHeaderOpensTheMembers() {
        var opened = 0
        themed {
            ChatScreen(
                ChatHeaderModel("general", community = "Lumen Studio", members = true),
                ChatModel(face = ChatFace.Ready, atStart = true),
                format,
                ChatActions(onOpenMembers = { opened++ }),
            )
        }
        rule.onNodeWithContentDescription(MembersText.OPEN).performClick()
        assertEquals(1, opened)
    }

    @Test
    fun aDmHeaderHasNoMembersButton() {
        themed {
            ChatScreen(
                ChatHeaderModel("Priya", dm = DmHeaderModel(isGroup = false, people = listOf(DmPerson("u-p", "Priya")))),
                ChatModel(face = ChatFace.Ready, atStart = true),
                format,
                ChatActions(),
            )
        }
        rule.onNodeWithContentDescription(MembersText.OPEN).assertDoesNotExist()
    }

    @Test
    fun theCommunityHomesOnlineCountOpensTheMembers() {
        var opened = 0
        val lumen = CommunitySummary("c-lumen", "Lumen Studio")
        themed {
            LoungeScreen(
                communities = Load.Ready(listOf(lumen)),
                home = CommunityHomeModel(lumen, Load.Ready(CommunityChannels(emptyList(), emptyList())), online = 12),
                allOpen = false,
                sheetQuery = "",
                onSheetQuery = {},
                onOpenCommunity = {},
                onOpenAll = {},
                onCloseAll = {},
                onOpenChannel = {},
                onRetry = {},
                onOpenMembers = { opened++ },
            )
        }
        rule.onNodeWithText("12 online").performClick()
        assertEquals(1, opened)
    }

    @Test
    fun anOfflineNameStaysDimWhateverTheirRole() {
        themed {
            WithRoleColours {
                MembersSheet(
                    open = true,
                    model = MembersModel(
                        Load.Ready(
                            listOf(
                                MemberItem("u-a", "Ann", online = true, colour = STORY_PINK),
                                MemberItem("u-b", "Bo", online = false, colour = STORY_PINK),
                            ),
                        ),
                    ),
                    onRetry = {},
                    onClose = {},
                )
            }
        }
        fun ink(name: String): Color {
            val results = mutableListOf<TextLayoutResult>()
            rule.onNodeWithText(name, useUnmergedTree = true).fetchSemanticsNode()
                .config[SemanticsActions.GetTextLayoutResult].action!!.invoke(results)
            return results.single().layoutInput.style.color
        }
        assertEquals(Color(0xFFFF8FB8), ink("Ann"))
        assertEquals(STORY_THEMES.first().palette.textDim, ink("Bo"))
    }
}
