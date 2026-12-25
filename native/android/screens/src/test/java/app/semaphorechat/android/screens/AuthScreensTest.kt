// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.screens.BrowserSignInText
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Sign-in's account links, and Create an account, Forgot password and Reset password. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class AuthScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val server = ServerSummary("https://chat.example.com", "Example", canRegister = true, passwordReset = true)

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(palette = STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    @Test
    fun signInOffersTheServersWaysInAndNoWebNote() {
        var state by mutableStateOf(SignInState(server))
        val taps = mutableListOf<String>()
        show { SignInScreen(state, {}, {}, {}, {}, onForgot = { taps += "forgot" }, onRegister = { taps += "register" }) }

        rule.onNodeWithText(SignInText.FORGOT).performClick()
        rule.onNodeWithText(SignInText.REGISTER).performScrollTo().performClick()
        assertEquals(listOf("forgot", "register"), taps)
        rule.onNodeWithText("Accounts and password resets open in your web browser.").assertDoesNotExist()

        state = SignInState(server.copy(canRegister = false, passwordReset = false))
        rule.waitForIdle()
        rule.onNodeWithText(SignInText.FORGOT).assertDoesNotExist()
        rule.onNodeWithText(SignInText.REGISTER).assertDoesNotExist()
    }

    @Test
    fun aProviderNamesTheBrowserButtonAndPasswordsOffHidesThePasswordForm() {
        val older = server.copy(browserSignIn = true)
        var state by mutableStateOf(SignInState(older))
        var browser = 0
        show { SignInScreen(state, {}, {}, {}, {}, {}, {}, onBrowser = { browser++ }) }

        // An older server: the password form and the plain browser button.
        rule.onNodeWithText(SignInText.USERNAME).assertExists()
        rule.onNodeWithText(SignInText.PASSWORD).assertExists()
        rule.onNodeWithText(BrowserSignInText.BUTTON).assertExists()

        state = SignInState(older.copy(browserLabel = "Sign in with Acme"))
        rule.waitForIdle()
        rule.onNodeWithText(SignInText.PASSWORD).assertExists()
        rule.onNodeWithText(BrowserSignInText.BUTTON).assertDoesNotExist()
        rule.onNodeWithText("Sign in with Acme").assertExists()

        state = SignInState(
            older.copy(browserLabel = "Sign in with Acme", passwordSignIn = false, canRegister = false, passwordReset = false),
            error = "Passwords are off.",
        )
        rule.waitForIdle()
        rule.onNodeWithText(SignInText.USERNAME).assertDoesNotExist()
        rule.onNodeWithText(SignInText.PASSWORD).assertDoesNotExist()
        rule.onNodeWithText(SignInText.FORGOT).assertDoesNotExist()
        rule.onNodeWithText(SignInText.REGISTER).assertDoesNotExist()
        rule.onNodeWithText("Passwords are off.").assertExists()
        rule.onNodeWithText("Sign in with Acme").performScrollTo().performClick()
        assertEquals(1, browser)

        state = SignInState(older.copy(browserSignIn = false, passwordSignIn = false, noWayText = "No way in."))
        rule.waitForIdle()
        rule.onNodeWithText("No way in.").assertExists()
        rule.onNodeWithText(BrowserSignInText.BUTTON).assertDoesNotExist()
        rule.onNodeWithText(SignInText.PASSWORD).assertDoesNotExist()
    }

    @Test
    fun registerLabelsTheCodeByModeAndShowsFieldErrors() {
        var state by mutableStateOf(RegisterState(server, Registration.Open))
        var submitted = 0
        show { RegisterScreen(state, {}, {}, {}, {}, onSubmit = { submitted++ }, onBack = {}) }

        rule.onNodeWithText(RegisterText.CODE_OPTIONAL).assertExists()
        rule.onNodeWithText(RegisterText.EMAIL_HELP).assertExists()
        rule.onNodeWithText(RegisterText.SUBMIT).performScrollTo().performClick()
        assertEquals(1, submitted)

        state = RegisterState(
            server,
            Registration.InviteOnly,
            fieldErrors = mapOf(RegisterField.InviteCode to "An invite code is required"),
            error = "Username already exists",
        )
        rule.waitForIdle()
        rule.onNodeWithText(RegisterText.CODE_REQUIRED_HELP).assertDoesNotExist()
        rule.onNodeWithText("An invite code is required").performScrollTo().assertExists()
        rule.onNodeWithText("Username already exists").assertExists()

        state = RegisterState(server, Registration.Closed)
        rule.waitForIdle()
        rule.onNodeWithText(RegisterText.CLOSED).assertExists()
        rule.onNodeWithText(RegisterText.SUBMIT).assertDoesNotExist()
    }

    @Test
    fun forgotOffersThePasteStepBeforeAndAfterSending() {
        var state by mutableStateOf(ForgotState(server))
        val taps = mutableListOf<String>()
        show {
            ForgotPasswordScreen(
                state,
                {},
                onSend = { taps += "send" },
                onHaveLink = { taps += "have" },
                onResetLinkChange = {},
                onOpenLink = { taps += "open" },
                onBack = {},
            )
        }

        rule.onNodeWithText(ForgotText.SEND).assertIsNotEnabled()
        rule.onNodeWithText(ForgotText.LINK).assertDoesNotExist()
        rule.onNodeWithText(ForgotText.HAVE_LINK).performClick()
        assertEquals(listOf("have"), taps)

        state = ForgotState(server, email = "a@example.com", sent = true, resetLink = "tok")
        rule.waitForIdle()
        rule.onNodeWithText(ForgotText.SENT_TITLE).assertExists()
        rule.onNodeWithText(ForgotText.SENT).assertExists()
        rule.onNodeWithText(ForgotText.HAVE_LINK).assertDoesNotExist()
        rule.onNodeWithText(ForgotText.CONTINUE).performScrollTo().performClick()
        assertEquals(listOf("have", "open"), taps)

        state = state.copy(linkError = ForgotText.NOT_A_LINK)
        rule.waitForIdle()
        rule.onNodeWithText(ForgotText.NOT_A_LINK).assertExists()
    }

    @Test
    fun resetRunsOnlyWhenTheRulesPassAndOffersANewLinkOnRefusal() {
        var state by mutableStateOf(ResetState(server, "This will reset your password on chat.example.com."))
        val taps = mutableListOf<String>()
        show {
            ResetPasswordScreen(
                state,
                {},
                {},
                onSubmit = { taps += "submit" },
                onRequestNew = { taps += "new" },
                onSignIn = { taps += "sign-in" },
            )
        }

        rule.onNodeWithText("This will reset your password on chat.example.com.").assertExists()
        rule.onNode(hasText(ResetText.SUBMIT) and hasClickAction()).assertIsNotEnabled()

        state = state.copy(password = "brand-new-pw", confirm = "brand-new-pw", canSubmit = true, error = "Invalid or expired reset token")
        rule.waitForIdle()
        rule.onNode(hasText(ResetText.SUBMIT) and hasClickAction()).performScrollTo().performClick()
        rule.onNodeWithText(ResetText.REQUEST_NEW).performClick()
        assertEquals(listOf("submit", "new"), taps)

        state = state.copy(done = true)
        rule.waitForIdle()
        rule.onNodeWithText(ResetText.DONE).assertExists()
        rule.onNodeWithText(ResetText.SIGN_IN).performClick()
        assertEquals(listOf("submit", "new", "sign-in"), taps)
    }

    @Test
    fun aStartThatFailedOffersRetryAndAnotherServer() {
        var retried = 0
        var other = 0
        show { StartScreen(StartState.StartFailed("the secret store could not be read"), onRetry = { retried++ }, onOtherServer = { other++ }) }
        rule.onNodeWithText(StartText.FAILED_TITLE).assertExists()
        rule.onNodeWithText("the secret store could not be read").assertExists()
        rule.onNodeWithText(StartText.TRY_AGAIN).performClick()
        rule.onNodeWithText(StartText.OTHER_SERVER).performClick()
        assertEquals(1, retried)
        assertEquals(1, other)
    }

    @Test
    fun aStartThatCantReadTheStoreOffersToSignInAgain() {
        var other = 0
        var state by mutableStateOf(StartState.Unreachable(server.url, StartState.STORE_UNREADABLE, ""))
        show { StartScreen(state, onRetry = {}, onOtherServer = { other++ }) }
        rule.onNodeWithText(StartText.OTHER_SERVER).assertDoesNotExist()
        rule.onNodeWithText(StartText.SIGN_IN_AGAIN).performClick()
        assertEquals(1, other)
        state = StartState.Unreachable(server.url, "CLIENT_UNREACHABLE", "")
        rule.waitForIdle()
        rule.onNodeWithText(StartText.OTHER_SERVER).assertExists()
        rule.onNodeWithText(StartText.SIGN_IN_AGAIN).assertDoesNotExist()
    }

    @Test
    fun aServerTooOldOffersToTryAgainOrChangeServer() {
        var retried = 0
        var other = 0
        show {
            StartScreen(
                StartState.TooOld(server.url, "Title", "Why."),
                onRetry = { retried++ },
                onOtherServer = { other++ },
            )
        }
        rule.onNodeWithText("Title").assertExists()
        rule.onNodeWithText("Why.").assertExists()
        rule.onNodeWithText(StartText.TRY_AGAIN).performClick()
        rule.onNodeWithText(StartText.CHANGE_SERVER).performClick()
        assertEquals(1, retried)
        assertEquals(1, other)
    }

    private fun holds(label: String, type: ContentType) =
        rule.onNodeWithContentDescription(label).assert(SemanticsMatcher.expectValue(SemanticsProperties.ContentType, type))

    @Test
    fun signInFieldsTellAutofillWhatTheyHold() {
        show { SignInScreen(SignInState(server), {}, {}, {}, {}, {}, {}) }
        holds(SignInText.USERNAME, ContentType.Username)
        holds(SignInText.PASSWORD, ContentType.Password)
    }

    @Test
    fun registerFieldsTellAutofillANewPasswordIsBeingChosen() {
        show { RegisterScreen(RegisterState(server, Registration.InviteOnly), {}, {}, {}, {}, {}, {}) }
        holds(RegisterText.USERNAME, ContentType.Username)
        holds(RegisterText.EMAIL, ContentType.EmailAddress)
        holds(RegisterText.PASSWORD, ContentType.NewPassword)
        rule.onNodeWithContentDescription(RegisterText.CODE)
            .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.ContentType))
    }

    @Test
    fun forgotAndResetFieldsTellAutofillWhatTheyHold() {
        var reset by mutableStateOf(false)
        show {
            if (reset) {
                ResetPasswordScreen(ResetState(server, "target"), {}, {}, {}, {}, {})
            } else {
                ForgotPasswordScreen(ForgotState(server), {}, {}, {}, {}, {}, {})
            }
        }
        holds(ForgotText.EMAIL, ContentType.EmailAddress)
        reset = true
        rule.waitForIdle()
        holds(ResetText.PASSWORD, ContentType.NewPassword)
        holds(ResetText.CONFIRM, ContentType.NewPassword)
    }

    @Test
    fun browserSignInShowsOnlyWhereOfferedAndFollowsTheAttempt() {
        var state by mutableStateOf(SignInState(server))
        var browser by mutableStateOf<BrowserSignIn>(BrowserSignIn.Idle)
        val taps = mutableListOf<String>()
        show {
            SignInScreen(
                state, {}, {}, {}, {}, {}, {},
                browser = browser,
                onBrowser = { taps += "browser" },
                onCancelBrowser = { taps += "cancel" },
            )
        }
        rule.onNodeWithText(BrowserSignInText.BUTTON).assertDoesNotExist()

        state = SignInState(server.copy(browserSignIn = true))
        rule.onNodeWithText(BrowserSignInText.BUTTON).performScrollTo().performClick()
        rule.onNodeWithText(BrowserSignInText.HELP).assertExists()

        browser = BrowserSignIn.Waiting
        rule.onNodeWithText(BrowserSignInText.WAITING).assertExists()
        rule.onNodeWithText(BrowserSignInText.OPEN_AGAIN).performScrollTo().performClick()
        rule.onNodeWithText(BrowserSignInText.CANCEL).performScrollTo().performClick()
        assertEquals(listOf("browser", "browser", "cancel"), taps)
        // The password form stays usable while the browser is open.
        rule.onNode(hasText(SignInText.USERNAME)).assertExists()

        browser = BrowserSignIn.Redeeming
        rule.onNodeWithText(BrowserSignInText.SIGNING_IN).assertExists()
        rule.onNodeWithText(BrowserSignInText.BUTTON).assertDoesNotExist()
        // While core redeems the code, nothing else on the form can start.
        // (A disabled field has no SetText action: matched by its editable text.)
        val fields = SemanticsMatcher.keyIsDefined(SemanticsProperties.EditableText)
        rule.onAllNodes(fields).assertCountEquals(2)
        rule.onAllNodes(fields)[0].assertIsNotEnabled()
        rule.onAllNodes(fields)[1].assertIsNotEnabled()
        for (label in listOf(SignInText.SIGN_IN, SignInText.FORGOT, SignInText.REGISTER, SignInText.CHANGE_SERVER)) {
            rule.onNode(hasText(label) and hasClickAction()).assertIsNotEnabled()
        }

        browser = BrowserSignIn.Failed(BrowserSignInText.TIMED_OUT)
        rule.onNodeWithText(BrowserSignInText.TIMED_OUT).assertExists()
        rule.onNodeWithText(BrowserSignInText.BUTTON).assertExists()
    }
}
