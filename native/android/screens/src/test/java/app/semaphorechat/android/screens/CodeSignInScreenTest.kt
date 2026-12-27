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
import android.text.InputType
import android.view.inputmethod.EditorInfo
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.performTextInputSelection
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.text.TextRange
import kotlinx.coroutines.awaitCancellation
import org.junit.Assert.assertTrue
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextVariant
import org.robolectric.annotation.GraphicsMode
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
        onType = { calls += "type" },
        onSettings = { calls += "settings" },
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

    /** TalkBack hears the screen change, and the digits arrive. */
    @Test
    fun theWaitAndEveryEndOfItAreSaid() {
        var state by mutableStateOf<CodeSignInScreenState>(CodeSignInScreenState.Progress("Connecting to x"))
        compose.setContent { themed { CodeSignInScreen(state, actions) } }
        fun pane(title: String) = compose.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, title)).assertExists()
        pane("Connecting to x")
        state = CodeSignInScreenState.Waiting("Approve", "Same", PrivateText("482 913"), "x")
        compose.waitForIdle()
        pane("Approve")
        compose.onNode(
            hasContentDescription("4 8 2 9 1 3") and
                SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite),
        ).assertExists()
        for (title in listOf("The sign-in was refused.", "This code has expired.", "This code was already used.")) {
            state = CodeSignInScreenState.Failed(title, "")
            compose.waitForIdle()
            pane(title)
        }
    }

    /** A letter core drops, or one typed in the middle, leaves the cursor where it was. */
    @OptIn(ExperimentalTestApi::class)
    @Test
    fun theCursorStaysWhereItIsTyped() {
        var letters by mutableStateOf("KXRT-WMP")
        val format = { typed: String ->
            typed.uppercase().filter { it in "BCDFGHJKLMNPQRSTVWXZ" }.take(8).chunked(4).joinToString("-")
        }
        compose.setContent {
            themed {
                CodeSignInScreen(
                    CodeSignInScreenState.Typing("Type the code", "Enter it.", PrivateText(letters)),
                    CodeSignInActions(onLettersChange = { letters = format(it) }, clean = format),
                )
            }
        }
        val field = compose.onNode(hasSetTextAction())
        field.performClick()
        field.performTextInputSelection(TextRange(2))
        for (letter in "abd") field.performTextInput(letter.toString())
        compose.waitForIdle()
        assertEquals("KXBD-RTWM", letters)
    }

    @OptIn(ExperimentalComposeUiApi::class)
    @Test
    fun theKeyboardNeitherSuggestsNorLearnsTheLetters() {
        var info: EditorInfo? = null
        compose.setContent {
            themed {
                InterceptPlatformTextInput({ request, _ ->
                    info = EditorInfo().also { request.createInputConnection(it) }
                    awaitCancellation()
                }) {
                    CodeSignInScreen(CodeSignInScreenState.Typing("T", "B", PrivateText("")), actions)
                }
            }
        }
        compose.onNode(hasSetTextAction()).performClick()
        compose.waitForIdle()
        val asked = info!!
        assertTrue(asked.inputType and InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS != 0)
        assertTrue(asked.imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING != 0)
        assertTrue(asked.inputType and InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS != 0)
    }

    @Test
    fun theStartScreenSaysALinkIsWaiting() {
        var waiting by mutableStateOf(false)
        compose.setContent {
            themed { StartScreen(StartState.Unreachable("https://x", "CLIENT_UNREACHABLE", ""), {}, {}, linkWaiting = waiting) }
        }
        val said = hasText("To use the sign-in link you opened, choose \"Use another server\".")
        compose.onNode(said).assertDoesNotExist()
        waiting = true
        compose.waitForIdle()
        compose.onNode(said).assertExists()
    }

    /** A 320dp phone leaves the island about 260dp; the digits stay whole, on one line. */
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test
    fun theDigitsStayOnOneLineOnANarrowPhoneWithLargeText() {
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, 2f)) {
                themed { Text("482 913", Modifier.width(240.dp), variant = TextVariant.Digits) }
            }
        }
        val layouts = mutableListOf<TextLayoutResult>()
        compose.onNode(hasText("482 913")).performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(layouts) }
        val laid = layouts.single()
        assertEquals(1, laid.lineCount)
        assertFalse(laid.didOverflowWidth)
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

    private val scanning = CodeSignInScreenState.Scanning("Scan a code", "Point your phone.", "Type the code")

    @Test
    fun theScannerSaysWhatToDoAndOffersTheTypedWay() {
        show(scanning.copy(hint = "That isn't a Semaphore Chat code."))
        compose.onNode(hasText("Point your phone.")).assertExists()
        compose.onNode(hasText("That isn't a Semaphore Chat code.")).assertExists()
        assertFalse(exists(VoiceCallText.OPEN_SETTINGS))
        press("Type the code")
        press(CodeSignInText.BACK)
        assertEquals(listOf("type", "cancel"), calls)
    }

    @Test
    fun aRefusedCameraOffersTypingAndTheSettings() {
        show(scanning.copy(problem = ScanProblemText(ScanProblem.Denied, "Needs the camera.")))
        compose.onNode(hasText("Needs the camera.")).assertExists()
        compose.onNode(hasText("Point your phone.")).assertDoesNotExist()
        press("Type the code")
        press(VoiceCallText.OPEN_SETTINGS)
        assertEquals(listOf("type", "settings"), calls)
    }

    @Test
    fun aCallHasNoSettingsButton() {
        show(scanning.copy(problem = ScanProblemText(ScanProblem.Busy, "In a call.")))
        assertTrue(exists("Type the code"))
        assertFalse(exists(VoiceCallText.OPEN_SETTINGS))
    }

    @Test
    fun scanACodeShowsOnlyWithACameraAndWhereCodesAreOffered() {
        var scan by mutableStateOf<ScanEntry?>(ScanEntry("Scan a code", "Open Sessions there.") { calls += "scan" })
        var code by mutableStateOf<String?>("Type the code")
        compose.setContent {
            themed {
                SignInScreen(
                    SignInState(ServerSummary("https://x", "X", canRegister = false, passwordReset = false, codeLabel = code)),
                    {}, {}, {}, {}, {}, {},
                    scan = scan,
                )
            }
        }
        press("Scan a code")
        assertEquals(listOf("scan"), calls)
        code = null
        compose.waitForIdle()
        assertFalse(exists("Scan a code"))
        code = "Type the code"
        scan = null
        compose.waitForIdle()
        assertFalse(exists("Scan a code"))
        assertTrue(exists("Type the code"))
    }
}
