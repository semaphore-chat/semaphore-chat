// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.PrivateText
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class CodeSignInScreenTest {
    @get:Rule
    val compose = createComposeRule()

    private val calls = mutableListOf<String>()
    private val actions = CodeSignInActions(
        onLettersChange = { calls += "letters" },
        onSubmit = { calls += "submit" },
        onConfirm = { calls += "confirm" },
        onRetry = { calls += "retry" },
        onPassword = { calls += "password" },
        onCancel = { calls += "cancel" },
    )

    @Composable
    private fun themed(content: @Composable () -> Unit) = SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }

    private fun show(state: CodeSignInScreenState) = compose.setContent { themed { CodeSignInScreen(state, actions) } }

    private fun button(label: String) = compose.onNode(hasText(label) and hasClickAction())

    private fun press(label: String) = button(label).performScrollTo().performClick()

    private fun exists(label: String) = compose.onAllNodes(hasText(label) and hasClickAction()).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun typingContinuesOnlyWithAllEightLettersAndGoesBack() {
        var letters by mutableStateOf("KXRT-WMP")
        compose.setContent {
            themed {
                CodeSignInScreen(
                    CodeSignInScreenState.Typing("Type the code", "Enter it.", PrivateText(letters), error = "No."),
                    actions,
                )
            }
        }
        compose.onNode(hasText("No.")).assertExists()
        button(ConnectText.CONTINUE).assertIsNotEnabled()
        letters = "KXRT-WMPB"
        compose.waitForIdle()
        button(ConnectText.CONTINUE).assertIsEnabled()
        press(ConnectText.CONTINUE)
        press(CodeSignInText.BACK)
        assertEquals(listOf("submit", "cancel"), calls)
    }

    /** The dash is drawn: typing the letters one at a time keeps them in order. */
    @Test
    fun lettersTypedOneAtATimeStayInOrderPastTheDash() {
        var letters by mutableStateOf("")
        compose.setContent {
            themed {
                CodeSignInScreen(
                    CodeSignInScreenState.Typing("Type the code", "Enter it.", PrivateText(letters)),
                    CodeSignInActions(onLettersChange = { typed ->
                        val clean = typed.uppercase().filter(Char::isLetter).take(8)
                        letters = clean.chunked(4).joinToString("-")
                    }),
                )
            }
        }
        for (letter in "kxrtwmpb") compose.onNode(hasSetTextAction()).performTextInput(letter.toString())
        compose.waitForIdle()
        assertEquals("KXRT-WMPB", letters)
        compose.onNode(hasSetTextAction()).assertTextContains("KXRT-WMPB")
    }

    @Test
    fun aQuestionAsksWithItsOwnButtonsAndWarnsOnPlainHttp() {
        show(CodeSignInScreenState.Question("Sign in to x?", "From another app.", insecure = true, confirm = "Sign in"))
        compose.onNode(hasText(INSECURE_NOTICE)).assertExists()
        press("Sign in")
        press(CodeSignInText.CANCEL)
        assertEquals(listOf("confirm", "cancel"), calls)
    }

    @Test
    fun theDigitsAreReadOneByOne() {
        show(CodeSignInScreenState.Waiting("Approve", "Same number.", PrivateText("482 913"), "chat.example.com", "Can't reach it."))
        compose.onNode(hasContentDescription("4 8 2 9 1 3")).assertExists()
        compose.onNode(hasText("482 913")).assertDoesNotExist()
        compose.onNode(hasText("chat.example.com")).assertExists()
        compose.onNode(hasText("Can't reach it.")).assertExists()
        press(CodeSignInText.CANCEL)
        assertEquals(listOf("cancel"), calls)
    }

    @Test
    fun progressCanOnlyBeCancelled() {
        show(CodeSignInScreenState.Progress("Connecting to x"))
        press(CodeSignInText.CANCEL)
        assertEquals(listOf("cancel"), calls)
    }

    @Test
    fun aFailureOffersOnlyItsButtons() {
        var state by mutableStateOf(CodeSignInScreenState.Failed("Refused.", "Server: x", retry = "Type the code", password = "Use a password"))
        compose.setContent { themed { CodeSignInScreen(state, actions) } }
        press("Type the code")
        press("Use a password")
        press(CodeSignInText.BACK)
        assertEquals(listOf("retry", "password", "cancel"), calls)
        state = CodeSignInScreenState.Failed("Too new.", "")
        compose.waitForIdle()
        assertFalse(exists("Type the code"))
        assertFalse(exists("Use a password"))
        button(CodeSignInText.BACK).assertExists()
    }

    @Test
    fun aDigitsStateDoesNotPrintThem() {
        val state = CodeSignInScreenState.Waiting("Approve", "Same.", PrivateText("482 913"), "x")
        assertFalse(state.toString().contains("482"))
        val typing = CodeSignInScreenState.Typing("Type", "Enter.", PrivateText("KXRT-WMPB"))
        assertFalse(typing.toString().contains("KXRT"))
    }

    @Test
    fun signInOffersTypingTheCodeOnlyWhereTheServerDoes() {
        var label by mutableStateOf<String?>(null)
        compose.setContent {
            themed {
                SignInScreen(
                    SignInState(ServerSummary("https://x", null, canRegister = false, passwordReset = false, codeLabel = label)),
                    {}, {}, {}, {}, {}, {},
                    onTypeCode = { calls += "code" },
                )
            }
        }
        assertFalse(exists("Type the code"))
        label = "Type the code"
        compose.waitForIdle()
        press("Type the code")
        assertEquals(listOf("code"), calls)
    }

    @Test
    fun theAdminSwitchAsksForTheOtherValueAndIsAbsentWithoutTheFeature() {
        var switch by mutableStateOf<CodeSwitchModel?>(null)
        compose.setContent {
            themed {
                InstanceSignInScreen(
                    InstanceSignInModel("Caption", "Change", "https://x", "Failed", Load.Ready(emptyList()), codeSwitch = switch),
                    onOpen = {}, onRetry = {}, onBack = {},
                    onCodeSignIn = { calls += "switch $it" },
                )
            }
        }
        assertFalse(exists("Sign in with a code"))
        switch = CodeSwitchModel("Sign in with a code", "Hint", on = true)
        compose.waitForIdle()
        compose.onNode(isToggleable()).performClick()
        assertEquals(listOf("switch false"), calls)
    }
}

