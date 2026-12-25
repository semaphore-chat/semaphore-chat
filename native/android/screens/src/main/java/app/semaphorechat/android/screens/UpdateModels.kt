// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * A newer release the signed feed names for this device (semaphore-update's answer through
 * `checkForUpdate`). Plain data: the state machine below and its tests need no Android.
 */
data class UpdateInfo(
    val version: String,
    val url: String,
    val sha256: String,
    val size: Long,
    val notesUrl: String?,
)

/**
 * The update as the banner and Settings > Updates draw it. The app moves it with [UpdateMachine]:
 * a feed answer is Available or UpToDate; installing goes Available -> Downloading -> Verifying ->
 * Installing, or to NeedsPermission when Android's "install unknown apps" grant is missing, or to
 * Failed at any step. Nothing here installs anything.
 */
sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState

    /** The feed has no newer APK for this device. */
    data object UpToDate : UpdateState
    data class Available(val update: UpdateInfo) : UpdateState
    data class Downloading(val update: UpdateInfo, val received: Long, val total: Long) : UpdateState
    data class Verifying(val update: UpdateInfo) : UpdateState

    /** The APK is downloaded and checked; Android is installing it. */
    data class Installing(val update: UpdateInfo) : UpdateState

    /** Downloaded and checked, but this app may not install packages yet. */
    data class NeedsPermission(val update: UpdateInfo) : UpdateState
    data class Failed(val update: UpdateInfo?, val message: String) : UpdateState
}

/** The update state machine. Every transition is here, so the JVM test covers them all. */
class UpdateMachine(initial: UpdateState = UpdateState.Idle) {
    var state: UpdateState = initial
        private set

    /** A download or an install, waiting or running: a check leaves it alone. */
    private val underWay: Boolean
        get() = state is UpdateState.Downloading || state is UpdateState.Verifying ||
            state is UpdateState.Installing || state is UpdateState.NeedsPermission

    /**
     * A scheduled or asked-for check starts. A release already offered stays as it is while it is
     * checked again, so its row doesn't go and come back.
     */
    fun checkStarted() {
        if (underWay || state is UpdateState.Available) return
        state = UpdateState.Checking
    }

    /** The feed's answer: a newer release, or none. */
    fun checked(update: UpdateInfo?) {
        if (underWay) return
        state = if (update != null) UpdateState.Available(update) else UpdateState.UpToDate
    }

    /** The check didn't answer: a release already offered stays offered. */
    fun checkFailed(message: String) {
        if (underWay || state is UpdateState.Available) return
        state = UpdateState.Failed(null, message)
    }

    /** The row was closed while the install permission was missing: nothing is waiting now. */
    fun stopWaiting() {
        val waiting = state as? UpdateState.NeedsPermission ?: return
        state = UpdateState.Available(waiting.update)
    }

    /** The install waits for the reader's answer: the release stays offered. */
    fun heldBack(update: UpdateInfo) {
        state = UpdateState.Available(update)
    }

    fun downloadStarted(update: UpdateInfo) {
        state = UpdateState.Downloading(update, 0, update.size)
    }

    fun downloadProgress(update: UpdateInfo, received: Long, total: Long) {
        state = UpdateState.Downloading(update, received.coerceAtLeast(0), total.coerceAtLeast(0))
    }

    /** All bytes are on disk and the SHA-256 and size check is next. */
    fun downloaded(update: UpdateInfo) {
        state = UpdateState.Verifying(update)
    }

    /** The hash and size matched: the APK may be handed to Android. */
    fun verified(update: UpdateInfo) {
        state = UpdateState.Installing(update)
    }

    /** Android's "install unknown apps" grant is missing for this app. */
    fun needsPermission(update: UpdateInfo) {
        state = UpdateState.NeedsPermission(update)
    }

    fun failed(update: UpdateInfo?, message: String) {
        state = UpdateState.Failed(update, message)
    }

    fun idle() {
        state = UpdateState.Idle
    }
}

/** The words of the update banner and Settings > Updates. */
object UpdateText {
    const val TITLE = "General"
    const val CHECK_RELEASE_PAGE = "Check the release page for the new version."
    const val CHECK_NOW = "Check now"
    const val CHECKING = "Checking for updates…"
    const val UP_TO_DATE = "You're on the latest version."
    const val AUTOMATIC_DESCRIPTION =
        "Looks for a new version when the app opens and every few hours."
    const val INSTALL_PERMISSION =
        "To install updates, allow Semaphore to install apps. Android asks only once."

    fun available(version: String): String = "Update available ($version)"

    fun downloading(received: Long, total: Long): String = if (total > 0) {
        "Downloading update… ${(received.coerceIn(0, total) * 100 / total)}%"
    } else {
        "Downloading update…"
    }

    const val VERIFYING = "Checking the downloaded update…"
    const val INSTALLING = "Installing update…"
    const val UPDATE = "Update"
    const val RETRY = "Try again"
    const val OPEN_SETTINGS = "Open settings"

    const val FAILED = "The update failed"

    /** The desktop's words for the same refusal, about installing rather than restarting. */
    const val LEAVE_CALL = "Leave the call first: installing now would end it. Try again afterwards."
    const val INSTALL_TITLE = "Install update?"
    const val UPLOAD_RUNNING = "An upload is still running."
    const val INSTALL = "Install"

    fun failed(message: String): String = "$FAILED. $message"
}

/**
 * Whether a check is due: automatic updates are on, the app is allowed to check (not a debug
 * build), and the last check is older than [INTERVAL_MS]. A clock that went backwards counts as
 * due rather than waiting forever.
 */
fun updateCheckDue(automatic: Boolean, enabled: Boolean, lastChecked: Long, now: Long): Boolean {
    if (!automatic || !enabled) return false
    if (lastChecked <= 0L) return true
    if (now < lastChecked) return true
    return now - lastChecked >= UPDATE_CHECK_INTERVAL_MS
}

/** Six hours, the desktop updater's mobile-sized stand-in for its hourly check. */
const val UPDATE_CHECK_INTERVAL_MS: Long = 6 * 60 * 60 * 1000L

/** Words of the update settings and the call's options that core writes for both apps. */
data class DeviceWords(
    val automaticUpdateChecks: String,
    val updateNotChecked: String,
    val onlyShowSharing: String,
    val voiceAndVideoSettings: String,
)

/** Settings > Updates as drawn: the automatic switch and the current update state. */
data class UpdateSettingsModel(
    val automatic: Boolean = true,
    val state: UpdateState = UpdateState.Idle,
)

/** Settings > Updates' actions. Install and the Android permission page need the host's activity. */
class UpdateSettingsActions(
    val onAutomatic: (Boolean) -> Unit = {},
    val onCheckNow: () -> Unit = {},
    val onInstall: (UpdateInfo) -> Unit = {},
    val onOpenSettings: () -> Unit = {},
    val onRetry: () -> Unit = {},
)
