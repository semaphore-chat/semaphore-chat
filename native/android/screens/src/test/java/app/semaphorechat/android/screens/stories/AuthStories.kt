// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.ForgotPasswordScreen
import app.semaphorechat.android.screens.ForgotState
import app.semaphorechat.android.screens.ForgotText
import app.semaphorechat.android.screens.RegisterField
import app.semaphorechat.android.screens.RegisterScreen
import app.semaphorechat.android.screens.RegisterState
import app.semaphorechat.android.screens.Registration
import app.semaphorechat.android.screens.ResetPasswordScreen
import app.semaphorechat.android.screens.ResetState
import app.semaphorechat.android.screens.ServerSummary

private val none: () -> Unit = {}
private val ignore: (String) -> Unit = {}

private val SERVER = ServerSummary("https://chat.lumen.studio", "Lumen Studio", canRegister = true, passwordReset = true)
private val PLAIN = ServerSummary("http://192.168.1.20:3000", null, canRegister = true, passwordReset = true)
private val LONG = SERVER.copy(
    name = "The Extremely Long Community Name That Never Ends, Really",
    url = "https://a-very-long-subdomain.of-a-long-domain.example.com",
)

private const val TARGET = "This will reset your password on chat.lumen.studio."

private fun register(state: RegisterState) = @androidx.compose.runtime.Composable {
    RegisterScreen(state, ignore, ignore, ignore, ignore, none, none)
}

private fun forgot(state: ForgotState) = @androidx.compose.runtime.Composable {
    ForgotPasswordScreen(state, ignore, none, none, ignore, none, none)
}

private fun reset(state: ResetState) = @androidx.compose.runtime.Composable {
    ResetPasswordScreen(state, ignore, ignore, none, none, none)
}

private val FILLED = RegisterState(
    SERVER,
    Registration.InviteOnly,
    username = "alexk",
    email = "alex@example.com",
    password = "correct-horse",
    inviteCode = "WELCOME1",
)

/** Create an account, Forgot password and Reset password: `screen-<screen>-<state>`. */
val AUTH_STORIES: List<Story> = listOf(
    Story("screen-register-open", register(RegisterState(SERVER, Registration.Open))),
    Story("screen-register-invite-only", register(RegisterState(SERVER, Registration.InviteOnly))),
    Story("screen-register-filled", register(FILLED)),
    Story(
        "screen-register-field-errors",
        register(
            RegisterState(
                SERVER,
                Registration.InviteOnly,
                username = "a!",
                email = "alex@",
                password = "short",
                fieldErrors = mapOf(
                    RegisterField.Username to "Username can only contain letters, numbers, underscores, and hyphens",
                    RegisterField.Email to "Enter a valid email address",
                    RegisterField.Password to "Password must be at least 8 characters",
                    RegisterField.InviteCode to "An invite code is required",
                ),
            ),
        ),
    ),
    Story("screen-register-busy", register(FILLED.copy(busy = true))),
    Story("screen-register-refused", register(FILLED.copy(password = "", error = "Username already exists"))),
    Story("screen-register-closed", register(RegisterState(SERVER, Registration.Closed))),
    Story("screen-register-insecure", register(RegisterState(PLAIN, Registration.Open))),
    Story("screen-register-long-name", register(RegisterState(LONG, Registration.Open))),
    Story("screen-forgot", forgot(ForgotState(SERVER))),
    Story("screen-forgot-busy", forgot(ForgotState(SERVER, email = "alex@example.com", busy = true))),
    Story("screen-forgot-failed", forgot(ForgotState(SERVER, email = "alex@example.com", error = ForgotText.FAILED))),
    Story("screen-forgot-have-link", forgot(ForgotState(SERVER, email = "alex@example.com", pasting = true))),
    Story("screen-forgot-sent", forgot(ForgotState(SERVER, email = "alex@example.com", sent = true))),
    Story(
        "screen-forgot-sent-pasted",
        forgot(
            ForgotState(
                SERVER,
                sent = true,
                resetLink = "https://chat.lumen.studio/reset-password?token=aB3x9Q2w",
            ),
        ),
    ),
    Story(
        "screen-forgot-other-server",
        forgot(
            ForgotState(
                SERVER,
                sent = true,
                resetLink = "https://chat.example.org/reset-password?token=aB3x9Q2w",
                linkError = "This reset link is for chat.example.org, but this app is using chat.lumen.studio. " +
                    "Switch the app to chat.example.org first, or open the link in a browser.",
            ),
        ),
    ),
    Story(
        "screen-forgot-bad-link",
        forgot(ForgotState(SERVER, pasting = true, resetLink = "hello there", linkError = ForgotText.NOT_A_LINK)),
    ),
    Story("screen-reset", reset(ResetState(SERVER, TARGET))),
    Story(
        "screen-reset-field-errors",
        reset(
            ResetState(
                SERVER,
                TARGET,
                password = "short",
                confirm = "shorter",
                passwordError = "Must be at least 8 characters",
                confirmError = "Passwords do not match",
            ),
        ),
    ),
    Story(
        "screen-reset-busy",
        reset(ResetState(SERVER, TARGET, password = "brand-new-pw", confirm = "brand-new-pw", canSubmit = true, busy = true)),
    ),
    Story(
        "screen-reset-refused",
        reset(
            ResetState(
                SERVER,
                TARGET,
                password = "brand-new-pw",
                confirm = "brand-new-pw",
                canSubmit = true,
                error = "Invalid or expired reset token",
            ),
        ),
    ),
    Story("screen-reset-done", reset(ResetState(SERVER, TARGET, done = true))),
)
