// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import app.semaphorechat.android.screens.UPDATE_CHECK_INTERVAL_MS
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.UpdateMachine
import app.semaphorechat.android.screens.UpdateState
import app.semaphorechat.android.screens.UpdateText
import app.semaphorechat.android.screens.offered
import app.semaphorechat.android.screens.updateCheckDue
import uniffi.semaphore_mobile.checkForUpdate

/**
 * The Android client's updates: check the signed feed (semaphore-mobile's `checkForUpdate`),
 * download and check the APK, and install it through [UpdateInstaller]. Process-wide, so a
 * rotation during a download or an install loses neither.
 *
 * The check runs at launch and then at most every [UPDATE_CHECK_INTERVAL_MS] while the process is
 * alive; Settings > Updates turns the automatic part off and checks on demand. A debug build
 * checks only when built with `-Psemaphore.updateChecksInDebug=true`, so a development install
 * never tries to replace itself with a release.
 */
class UpdateController(
    private val context: Context,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
    private val storage: UpdateStorage = PrefsUpdateStorage(context),
    /** Whether this build may check at all: release, or a debug build that opted in. */
    val enabled: Boolean = !BuildConfig.DEBUG || BuildConfig.UPDATE_CHECKS_IN_DEBUG,
    private val feedUrl: String = BuildConfig.UPDATE_FEED_URL,
    private val publicKey: String? = BuildConfig.UPDATE_PUBLIC_KEY.ifBlank { null },
    private val check: suspend (String, String?, String, String, String) -> UpdateInfo? = ::checkWithCore,
    private val downloader: UpdateDownloader = UpdateDownloader(context),
    /** A running call, as the update row sees it: installing ends the process, and the call with it. */
    private val inCall: () -> Boolean = { SemaphoreHost.servers().any { it.voice.call.value != null } },
    private val uploading: () -> Boolean = { SemaphoreHost.servers().any { it.uploads.uploading() } },
    private val fetch: suspend (UpdateInfo, String, (Long, Long) -> Unit) -> File = downloader::download,
    private val verify: (File, UpdateInfo) -> String? = UpdateFiles::problem,
    private val handOver: suspend (UpdateInstaller, File) -> Unit = { installer, file ->
        withContext(Dispatchers.IO) { installer.install(file) }
    },
    /** How long a confirmed install gets to start before it counts as given up on. */
    private val settleMs: Long = 2_000,
) {
    val machine = UpdateMachine()

    private val _state = MutableStateFlow(machine.state)
    val state: StateFlow<UpdateState> = _state.asStateFlow()

    private val _automatic = MutableStateFlow(storage.automatic)
    val automatic: StateFlow<Boolean> = _automatic.asStateFlow()

    private val _dismissed = MutableStateFlow(storage.dismissedVersion)

    /** The version whose row was closed: Settings > Updates still offers it. */
    val dismissed: StateFlow<String?> = _dismissed.asStateFlow()

    private val _uploadQuestion = MutableStateFlow(false)

    /** An install waits for [confirmInstall] or [cancelInstall], because an upload is running. */
    val uploadQuestion: StateFlow<Boolean> = _uploadQuestion.asStateFlow()

    /** What the question holds: the release, and its checked APK if it is already downloaded. */
    private var held: Pair<UpdateInfo, File?>? = null

    /** The row's close button. A failed check names no version, so it is just cleared. */
    fun dismiss() {
        val version = machine.state.offered?.version
        if (version == null) {
            machine.idle()
            publish()
        } else {
            rememberDismissed(version)
            // Else checks stay blocked, and a grant given later installs the closed version.
            machine.stopWaiting()
            publish()
        }
    }

    private fun rememberDismissed(version: String?) {
        storage.dismissedVersion = version
        _dismissed.value = version
    }

    /** One install at a time: the session's broadcast receiver lives here. */
    private var installer: UpdateInstaller? = null
    private var download: kotlinx.coroutines.Job? = null

    /** The running version (`versionName`), or `0.0.0` when the system won't say. */
    val runningVersion: String by lazy {
        runCatching {
            @Suppress("DEPRECATION")
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull().orEmpty().ifBlank { "0.0.0" }
    }

    /** `arm64-v8a` is the feed's `arm64`; the emulator's `x86_64` is the other. */
    private val arch: String? = Build.SUPPORTED_ABIS.firstNotNullOfOrNull { abi ->
        when (abi) {
            "arm64-v8a", "aarch64" -> "arm64"
            "x86_64" -> "x86_64"
            else -> null
        }
    }

    private val userAgent: String
        get() = "Semaphore-Android/$runningVersion (Android ${Build.VERSION.RELEASE})"

    /** Checks if automatic updates are on and six hours have passed. Called at launch and on a timer. */
    fun maybeCheck() {
        if (!enabled || arch == null || feedUrl.isBlank()) return
        if (!updateCheckDue(_automatic.value, enabled, storage.lastChecked, System.currentTimeMillis())) return
        checkNow()
    }

    /** Settings > Updates' "Check now", and [maybeCheck]'s work. */
    fun checkNow() {
        if (!enabled || arch == null || feedUrl.isBlank()) return
        val current = machine.state
        if (current is UpdateState.Downloading ||
            current is UpdateState.Verifying ||
            current is UpdateState.Installing ||
            current is UpdateState.NeedsPermission
        ) {
            return
        }
        machine.checkStarted()
        publish()
        val abi = arch ?: return
        scope.launch {
            val result = runCatching { check(feedUrl, publicKey, runningVersion, abi, userAgent) }
            storage.lastChecked = System.currentTimeMillis()
            result.onSuccess { update ->
                machine.checked(update)
            }.onFailure { failure ->
                machine.checkFailed(failure.message ?: "The update check failed.")
            }
            publish()
        }
    }

    fun setAutomatic(on: Boolean) {
        _automatic.value = on
        storage.automatic = on
        if (on) maybeCheck()
    }

    /**
     * The banner's or Settings' Update action: download, verify and install [update]. Without
     * Android's "install unknown apps" grant the state says so and the app's Settings page opens;
     * [onPermissionResult] continues when the user returns.
     */
    fun beginInstall(activity: Activity, update: UpdateInfo) {
        if (download?.isActive == true) return
        // Asked for from Settings after the row was closed: the row follows it again.
        rememberDismissed(null)
        if (!UpdateInstaller.canInstall(context)) {
            machine.needsPermission(update)
            publish()
            openInstallPermission(activity)
            return
        }
        startInstall(activity, update)
    }

    /** Back from the "install unknown apps" page: carry on with the download that was waiting. */
    fun onPermissionResult(activity: Activity) {
        val waiting = machine.state as? UpdateState.NeedsPermission ?: return
        if (UpdateInstaller.canInstall(context)) {
            startInstall(activity, waiting.update)
        }
    }

    /** The question's Install: what the upload is worth was said, so only a call still stops it. */
    fun confirmInstall(activity: Activity) {
        val (update, file) = held ?: return
        cancelInstall()
        if (download?.isActive == true) return
        when {
            inCall() -> refuseInCall(update)
            file == null -> downloadAndInstall(activity, update, confirmed = true)
            else -> download = scope.launch { install(activity, update, file) }
        }
    }

    fun cancelInstall() {
        held = null
        _uploadQuestion.value = false
    }

    private fun startInstall(activity: Activity, update: UpdateInfo) {
        cancelInstall()
        when {
            inCall() -> refuseInCall(update)
            uploading() -> ask(update, null)
            else -> downloadAndInstall(activity, update, confirmed = false)
        }
    }

    /** As the desktop's "Restart to update" during a call: a failure that says why, with Try again. */
    private fun refuseInCall(update: UpdateInfo) {
        machine.failed(update, UpdateText.LEAVE_CALL)
        publish()
    }

    private fun ask(update: UpdateInfo, file: File?) {
        held = update to file
        machine.heldBack(update)
        publish()
        _uploadQuestion.value = true
    }

    private fun downloadAndInstall(activity: Activity, update: UpdateInfo, confirmed: Boolean) {
        download?.cancel()
        download = scope.launch {
            machine.downloadStarted(update)
            publish()
            val file = try {
                fetch(update, userAgent) { received, total ->
                    machine.downloadProgress(update, received, total)
                    publish()
                }
            } catch (failure: Throwable) {
                machine.failed(update, failure.message ?: "The update couldn't be downloaded.")
                publish()
                return@launch
            }
            machine.downloaded(update)
            publish()
            val problem = withContext(Dispatchers.IO) { verify(file, update) }
            if (problem != null) {
                file.delete()
                machine.failed(update, problem)
                publish()
                return@launch
            }
            // A call or an upload may have started during the download.
            when {
                inCall() -> refuseInCall(update)
                !confirmed && uploading() -> ask(update, file)
                else -> install(activity, update, file)
            }
        }
    }

    private suspend fun install(activity: Activity, update: UpdateInfo, file: File) {
        machine.verified(update)
        publish()
        // The grant can be taken away between the check and now.
        if (!UpdateInstaller.canInstall(context)) {
            machine.needsPermission(update)
            publish()
            openInstallPermission(activity)
            return
        }
        // A prompt given up on may still have its session.
        installer?.discard()
        val installing = UpdateInstaller(
            context = context,
            launchConfirmation = { confirm ->
                runCatching { activity.startActivity(confirm) }
            },
            onResult = { result ->
                scope.launch {
                    // A late word from an install that was given up on.
                    if (machine.state !is UpdateState.Installing) return@launch
                    when (result) {
                        InstallResult.Installed -> {
                            machine.idle()
                            installer = null
                        }
                        // Android's confirmation is open; the status broadcast resumes us.
                        InstallResult.AwaitingUser -> Unit
                        is InstallResult.Failed -> {
                            machine.failed(update, result.message)
                            installer = null
                        }
                    }
                    publish()
                }
            },
        )
        installer = installing
        runCatching { handOver(installing, file) }.onFailure { failure ->
            machine.failed(update, failure.message ?: "Android couldn't start the install.")
            publish()
        }
    }

    /**
     * The app has the screen again. An install Android is no longer working on is offered again:
     * only the reader starts it. Looked at twice: an install just confirmed takes a moment to start.
     */
    fun onBackInFront() {
        val attempt = installer?.takeIf { it.stalled() } ?: return
        scope.launch {
            delay(settleMs)
            val installing = machine.state as? UpdateState.Installing ?: return@launch
            if (installer !== attempt || !attempt.stalled()) return@launch
            machine.heldBack(installing.update)
            publish()
        }
    }

    /** Settings > Updates' "Open settings": the same page [beginInstall] opens when needed. */
    fun requestInstallPermission(activity: Activity) = openInstallPermission(activity)

    private fun openInstallPermission(activity: Activity) {
        try {
            activity.startActivity(
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", context.packageName, null)),
            )
        } catch (_: ActivityNotFoundException) {
            // No Settings page: the banner keeps saying the grant is missing.
        }
    }

    private fun publish() {
        _state.value = machine.state
    }

    companion object {
        /**
         * semaphore-mobile's `checkForUpdate`. It blocks on a thread and runtime of its own (the
         * feed fetch uses reqwest), so it runs on IO, never the UI thread.
         */
        suspend fun checkWithCore(
            feedUrl: String,
            publicKey: String?,
            runningVersion: String,
            arch: String,
            userAgent: String,
        ): UpdateInfo? = withContext(Dispatchers.IO) {
            checkForUpdate(feedUrl, publicKey, runningVersion, arch, userAgent)?.let {
                UpdateInfo(
                    version = it.version,
                    url = it.url,
                    sha256 = it.sha256,
                    size = it.size.toLong(),
                    notesUrl = it.notesUrl,
                )
            }
        }
    }
}

/** The process's one [UpdateController]. */
object UpdateHost {
    @Volatile
    private var controller: UpdateController? = null

    fun get(context: Context): UpdateController = controller ?: synchronized(this) {
        controller ?: UpdateController(context.applicationContext).also { controller = it }
    }
}
