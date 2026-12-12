// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** "Add a community" and its ways in, as a reader meets them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class CommunityAddSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun themed(content: @androidx.compose.runtime.Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { Box(Modifier.fillMaxSize()) { content() } } } }

    @Test
    fun theChoiceOffersCreateOnlyWhenAllowed() {
        val chosen = mutableListOf<String>()
        themed {
            CommunityAddSheet(
                CommunityAddState.Choose(canCreate = false),
                CommunityAddActions(onChooseCreate = { chosen += "create" }, onChooseJoin = { chosen += "join" }),
            )
        }
        rule.onNodeWithTag(CommunityAddTags.CREATE_ROW).assertDoesNotExist()
        rule.onNodeWithTag(CommunityAddTags.JOIN_ROW).performClick()
        assertEquals(listOf("join"), chosen)
    }

    @Test
    fun createSendsTheTypingAndThePress() {
        val typed = mutableListOf<String>()
        var created = 0
        var back = 0
        themed {
            CommunityAddSheet(
                CommunityAddState.Create(errors = mapOf(CommunityAddField.Name to "Community name is required"), canGoBack = true),
                CommunityAddActions(onName = { typed += it }, onCreate = { created++ }, onBack = { back++ }),
            )
        }
        rule.onNodeWithText("Community name is required").assertExists()
        rule.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag(CommunityAddTags.NAME)), useUnmergedTree = true)
            .performTextInput("Synth Club")
        assertEquals(listOf("Synth Club"), typed)
        rule.onNodeWithText(CommunityAddText.CREATE_SUBMIT).performClick()
        rule.onNodeWithText(CommunityAddText.BACK).performClick()
        assertEquals(1, created)
        assertEquals(1, back)
    }

    @Test
    fun aCheckedInviteJoinsOnlyOnThePress() {
        var joined = 0
        themed {
            CommunityAddSheet(
                CommunityAddState.Preview("abc", InviteCheck.Ready("priya", "3 of 10 uses")),
                CommunityAddActions(onJoin = { joined++ }),
            )
        }
        rule.onNodeWithText("Invited by priya").assertExists()
        rule.onNodeWithText("3 of 10 uses").assertExists()
        assertEquals(0, joined)
        rule.onNodeWithText(CommunityAddText.JOIN_SUBMIT).performClick()
        assertEquals(1, joined)
    }

    @Test
    fun alreadyAMemberOffersToOpenItAndNoJoin() {
        val opened = mutableListOf<String>()
        themed {
            CommunityAddSheet(
                CommunityAddState.Preview(
                    "abc",
                    InviteCheck.Ready(null, null),
                    outcome = JoinOutcome.AlreadyMember("c-1", "Lumen"),
                ),
                CommunityAddActions(onOpenCommunity = { opened += it }),
            )
        }
        rule.onNodeWithText(CommunityAddText.JOIN_SUBMIT).assertDoesNotExist()
        rule.onNodeWithText(CommunityAddText.alreadyIn("Lumen")).assertExists()
        rule.onNodeWithText(CommunityAddText.open("Lumen")).performClick()
        assertEquals(listOf("c-1"), opened)
    }

    @Test
    fun anInvalidInviteSaysWhyWithNoJoin() {
        themed {
            CommunityAddSheet(CommunityAddState.Preview("abc", InviteCheck.Invalid("This invite has expired")), CommunityAddActions())
        }
        rule.onNodeWithText("This invite has expired").assertExists()
        rule.onNodeWithText(CommunityAddText.JOIN_SUBMIT).assertDoesNotExist()
    }

    @Test
    fun theDockPlusTheSheetFootAndTheEmptyStateOpenIt() {
        val opened = mutableListOf<CommunityAddStart>()
        themed {
            LoungeScreen(
                Load.Ready(emptyList()), null, false, "", {}, {}, {}, {}, {}, {},
                onAddCommunity = { opened += it },
                canCreateCommunity = true,
            )
        }
        rule.onNodeWithContentDescription(CommunityAddText.ADD).performClick()
        rule.onNodeWithText(CommunityAddText.CREATE).performClick()
        rule.onNodeWithText(CommunityAddText.JOIN).performClick()
        assertEquals(listOf(CommunityAddStart.Choose, CommunityAddStart.Create, CommunityAddStart.Join), opened)
    }

    @Test
    fun withoutThePermissionTheEmptyStateOnlyJoins() {
        themed {
            LoungeScreen(
                Load.Ready(emptyList()), null, false, "", {}, {}, {}, {}, {}, {},
                onAddCommunity = {},
                canCreateCommunity = false,
            )
        }
        rule.onNodeWithText(LoungeText.NO_COMMUNITIES_JOIN).assertExists()
        rule.onNodeWithText(CommunityAddText.CREATE).assertDoesNotExist()
        rule.onNodeWithText(CommunityAddText.JOIN).assertExists()
    }

    @Test
    fun theAllCommunitiesSheetFootOpensIt() {
        val opened = mutableListOf<CommunityAddStart>()
        themed {
            LoungeScreen(
                Load.Ready(listOf(CommunitySummary("c-1", "Lumen"))), null, true, "", {}, {}, {}, {}, {}, {},
                onAddCommunity = { opened += it },
            )
        }
        rule.onNodeWithTag(LoungeTags.SHEET_ADD).performClick()
        assertEquals(listOf(CommunityAddStart.Choose), opened)
    }
}
