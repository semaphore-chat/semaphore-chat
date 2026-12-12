// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/** The server's registration mode (core's `RegistrationMode`). */
enum class Registration { Open, InviteOnly, Closed }

/** A registration form field, for the error under it. */
enum class RegisterField { Username, Email, Password, InviteCode }

/**
 * Create an account: the form, its field errors (from core's rules, shown once Register was
 * pressed), and how the last try went. Registering signs in; the session then opens the Lounge.
 */
data class RegisterState(
    val server: ServerSummary,
    val registration: Registration,
    val username: String = "",
    val email: String = "",
    val password: String = "",
    val inviteCode: String = "",
    val fieldErrors: Map<RegisterField, String> = emptyMap(),
    val busy: Boolean = false,
    /** The server's refusal (a taken name, an unusable code), or the generic failure. */
    val error: String? = null,
)

/**
 * Forgot password: the email to send a reset link to, then "check your email". The paste step
 * takes the mail's link (or its token) back into the app; it shows after sending, or at once
 * from "Already have a reset link?".
 */
data class ForgotState(
    val server: ServerSummary,
    val email: String = "",
    val busy: Boolean = false,
    val sent: Boolean = false,
    val error: String? = null,
    val pasting: Boolean = false,
    val resetLink: String = "",
    /** Why the pasted text isn't a reset link for this server. */
    val linkError: String? = null,
)

/** Reset password: a new password, twice, for the pasted token; then "Password changed". */
data class ResetState(
    val server: ServerSummary,
    /** "This will reset your password on chat.example.com." */
    val target: String,
    val password: String = "",
    val confirm: String = "",
    /** Under the password: too short or too long, once something is typed. */
    val passwordError: String? = null,
    /** Under the confirmation: they don't match, once something is in it. */
    val confirmError: String? = null,
    /** The rules pass: the button runs. */
    val canSubmit: Boolean = false,
    val busy: Boolean = false,
    /** The server's refusal ("Invalid or expired reset token"), with a way to ask for a new link. */
    val error: String? = null,
    val done: Boolean = false,
)
