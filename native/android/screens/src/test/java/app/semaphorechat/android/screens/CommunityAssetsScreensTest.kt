// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.stories.WithImages
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Settings > Custom emoji and Settings > Soundboard. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class CommunityAssetsScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { WithImages { content() } } }
    }

    private fun field(tag: String) = SemanticsMatcher.keyIsDefined(SemanticsProperties.EditableText) and hasAnyAncestor(hasTestTag(tag))

    private val blob = EmojiItem("e1", "party_blob", "emoji-1", "Ada")
    private val wave = EmojiItem("e2", "wave", "emoji-2")
    private val horn = SoundItem("s1", "Air horn", "📯", "f1")
    private val rim = SoundItem("s2", "Rim shot", null, "f2")

    @Test
    fun emojiListsShortcodesAndDeleteAsksThenSends() {
        val model = mutableStateOf(CustomEmojiModel(Load.Ready(listOf(blob, wave)), canManage = true))
        var confirmed = 0
        show {
            CustomEmojiScreen(
                model.value,
                CustomEmojiActions(onAskDelete = { model.value = model.value.copy(confirmDelete = it) }, onConfirmDelete = { confirmed++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText(EmojiText.count(2)).assertExists()
        rule.onNodeWithText(":party_blob:").assertExists()
        rule.onNodeWithText(EmojiText.addedBy("Ada")).assertExists()
        rule.onNodeWithContentDescription(EmojiText.deleteLabel("wave")).performClick()
        rule.onNodeWithText(EmojiText.deleteTitle("wave")).assertExists()
        rule.onNodeWithText(EmojiText.DELETE).performClick()
        assertEquals(1, confirmed)
    }

    @Test
    fun theDeleteDialogKeepsItsEmojiWhileTheRowIsGoneAndShowsTheServersWords() {
        show {
            CustomEmojiScreen(
                CustomEmojiModel(Load.Ready(listOf(wave)), canManage = true, confirmDelete = blob, deleteError = "Custom emoji not found"),
                CustomEmojiActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(EmojiText.deleteTitle("party_blob")).assertExists()
        rule.onNodeWithText("Custom emoji not found").assertExists()
    }

    @Test
    fun theUploadSheetNamesThePickAndSendsTheShortcode() {
        val model = mutableStateOf(CustomEmojiModel(Load.Ready(emptyList()), canManage = true))
        var uploads = 0
        var submitted = 0
        show {
            CustomEmojiScreen(
                model.value,
                CustomEmojiActions(
                    onUpload = { uploads++ },
                    onName = { model.value = model.value.copy(draft = model.value.draft?.copy(name = it)) },
                    onSubmit = { submitted++ },
                ),
                onBack = {},
            )
        }
        rule.onNodeWithText(EmojiText.EMPTY).assertExists()
        rule.onNodeWithTag(CommunityAssetsTags.EMOJI_UPLOAD).performClick()
        assertEquals(1, uploads)
        model.value = model.value.copy(draft = EmojiDraft("party.png", 2048))
        rule.onNodeWithText("party.png").assertExists()
        rule.onNode(field(CommunityAssetsTags.EMOJI_NAME), useUnmergedTree = true).performTextInput("Party")
        rule.onNodeWithText(EmojiRules.NAME_RULE).assertExists()
        rule.onNodeWithTag(CommunityAssetsTags.EMOJI_SUBMIT).performClick()
        assertEquals(1, submitted)
    }

    @Test
    fun theUploadSheetShowsProgressAndTheServersRefusal() {
        show {
            CustomEmojiScreen(
                CustomEmojiModel(
                    Load.Ready(emptyList()),
                    canManage = true,
                    draft = EmojiDraft("party.png", 2048, "party"),
                    uploading = OverviewText.uploading("party.png", 1024, 2048),
                    addError = "An emoji named \":party:\" already exists in this community",
                ),
                CustomEmojiActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText("Uploading party.png… 50%").assertExists()
        rule.onNodeWithText("An emoji named \":party:\" already exists in this community").assertExists()
    }

    @Test
    fun aFailedEmojiListOffersTryAgain() {
        var retried = 0
        show { CustomEmojiScreen(CustomEmojiModel(Load.Failed("No server"), canManage = true), CustomEmojiActions(onRetry = { retried++ }), onBack = {}) }
        rule.onNodeWithText(EmojiText.LOAD_FAILED).assertExists()
        rule.onNodeWithText(InviteText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun soundsPlayAndStopOnATap() {
        val model = mutableStateOf(SoundboardModel(Load.Ready(listOf(horn, rim)), canAdd = true, canDelete = true))
        val previews = mutableListOf<String>()
        show {
            SoundboardScreen(
                model.value,
                SoundboardActions(onPreview = {
                    previews += it
                    model.value = model.value.copy(playing = if (model.value.playing == it) null else it)
                }),
                onBack = {},
            )
        }
        rule.onNodeWithText(SoundText.count(2)).assertExists()
        rule.onNodeWithContentDescription(SoundText.play("Air horn")).performClick()
        rule.onNodeWithContentDescription(SoundText.stop("Air horn")).performClick()
        rule.onNodeWithContentDescription(SoundText.play("Air horn")).assertExists()
        assertEquals(listOf("s1", "s1"), previews)
        // No emoji: the speaker stands in.
        rule.onNodeWithText(SoundText.NO_EMOJI).assertExists()
    }

    @Test
    fun theRightsDecideAddAndDelete() {
        val model = mutableStateOf(SoundboardModel(Load.Ready(listOf(horn)), canAdd = true, canDelete = false))
        show { SoundboardScreen(model.value, SoundboardActions(), onBack = {}) }
        rule.onNodeWithTag(CommunityAssetsTags.SOUND_ADD).assertExists()
        rule.onAllNodesWithTag(CommunityAssetsTags.deleteSound("s1")).assertCountEquals(0)
        model.value = model.value.copy(canAdd = false, canDelete = true)
        rule.onAllNodesWithTag(CommunityAssetsTags.SOUND_ADD).assertCountEquals(0)
        rule.onNodeWithTag(CommunityAssetsTags.deleteSound("s1")).assertExists()
        // Play stays for everyone who opens the page.
        rule.onNodeWithTag(CommunityAssetsTags.previewSound("s1")).assertExists()
    }

    @Test
    fun theAddSheetPreviewsThePickAndChecksTheFields() {
        val model = mutableStateOf(
            SoundboardModel(Load.Ready(emptyList()), canAdd = true, draft = SoundDraftModel("horn.mp3", 4096, "horn")),
        )
        val previews = mutableListOf<String>()
        var submitted = 0
        show {
            SoundboardScreen(
                model.value,
                SoundboardActions(
                    onPreview = { previews += it },
                    onEmoji = { model.value = model.value.copy(draft = model.value.draft?.copy(emoji = it)) },
                    onSubmit = { submitted++ },
                ),
                onBack = {},
            )
        }
        rule.onNodeWithTag(CommunityAssetsTags.SOUND_PREVIEW_PICKED).performClick()
        assertEquals(listOf(SoundText.PICKED), previews)
        // Nine horns are nine characters to the server (18 UTF-16 units): fine.
        rule.onNode(field(CommunityAssetsTags.SOUND_EMOJI), useUnmergedTree = true).performTextInput("📯".repeat(9))
        rule.onNodeWithText(SoundRules.EMOJI_LONG).assertDoesNotExist()
        rule.onNode(field(CommunityAssetsTags.SOUND_EMOJI), useUnmergedTree = true).performTextReplacement("📯".repeat(17))
        rule.onNodeWithText(SoundRules.EMOJI_LONG).assertExists()
        rule.onNodeWithTag(CommunityAssetsTags.SOUND_SUBMIT).performClick()
        assertEquals(1, submitted)
    }

    @Test
    fun aRefusedPickAndAPreviewThatCouldNotPlaySayWhy() {
        show {
            SoundboardScreen(
                SoundboardModel(Load.Ready(listOf(horn)), canAdd = true, pickError = SoundRules.TOO_LONG, previewError = SoundText.IN_CALL),
                SoundboardActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(SoundRules.TOO_LONG).assertExists()
        rule.onAllNodesWithText(SoundText.IN_CALL).assertCountEquals(1)
    }
}
