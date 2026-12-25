// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.os.Build
import androidx.core.content.ContextCompat
import java.io.File

/** What Android said about an install session. */
sealed interface InstallResult {
    data object Installed : InstallResult

    /** Android wants the user to confirm; the confirmation intent was started. */
    data object AwaitingUser : InstallResult
    data class Failed(val message: String) : InstallResult
}

/**
 * Installs a verified APK through Android's PackageInstaller (the Signal-website-APK way: no
 * store, no installer app). On API 31+ the session asks for no user action, so an update after
 * the one-time "install unknown apps" grant installs without a tap; older releases show their
 * confirmation.
 *
 * The status broadcast is registered for the session only and unregistered once the outcome is
 * final. The downloaded file is the cache's, already copied into the session, so it is removed
 * as soon as the session is committed.
 */
class UpdateInstaller(
    private val context: Context,
    /** Starts Android's confirmation dialog ([PackageInstaller.EXTRA_INTENT]) on the UI thread. */
    private val launchConfirmation: (Intent) -> Unit,
    private val onResult: (InstallResult) -> Unit,
) {
    private var receiver: BroadcastReceiver? = null

    /** The committed session, and whether Android asked the reader to confirm it. */
    @Volatile
    private var session: Int? = null

    @Volatile
    private var asked = false

    /**
     * Whether this install has come to nothing without a status saying so: its session is gone, or
     * sits idle waiting for a confirmation (dismissed, never answered, or never shown). Before
     * Android 14 a confirmed session may stay idle while it installs, so there only a session that
     * is gone counts.
     */
    fun stalled(): Boolean {
        val id = session ?: return false
        val info = context.packageManager.packageInstaller.getSessionInfo(id) ?: return true
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE && asked && !info.isActive
    }

    /**
     * Gives this install up: no status of its session is heard any more. One Android is working on
     * is left to finish.
     */
    fun discard() {
        stopWatching()
        val installer = context.packageManager.packageInstaller
        session?.let { id ->
            runCatching { if (installer.getSessionInfo(id)?.isActive == false) installer.abandonSession(id) }
        }
        session = null
    }

    fun install(apk: File) {
        var session: PackageInstaller.Session? = null
        try {
            val installer = context.packageManager.packageInstaller
            val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                setAppPackageName(context.packageName)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                }
            }
            val sessionId = installer.createSession(params)
            val opened = installer.openSession(sessionId)
            session = opened
            opened.openWrite("base.apk", 0, apk.length()).use { output ->
                apk.inputStream().use { input -> input.copyTo(output) }
                opened.fsync(output)
            }
            val intent = Intent(ACTION_INSTALL_STATUS).setPackage(context.packageName)
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
            val pending = PendingIntent.getBroadcast(context, sessionId, intent, flags)
            watch(sessionId)
            opened.commit(pending.intentSender)
        } catch (failure: Throwable) {
            runCatching { session?.abandon() }
            stopWatching()
            onResult(InstallResult.Failed(failure.message ?: "The install session couldn't start."))
        } finally {
            runCatching { session?.close() }
            apk.delete()
        }
    }

    internal fun watch(sessionId: Int) {
        stopWatching()
        session = sessionId
        asked = false
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(source: Context, intent: Intent) {
                if (intent.action != ACTION_INSTALL_STATUS) return
                if (intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1) != sessionId) return
                when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
                    PackageInstaller.STATUS_SUCCESS -> {
                        stopWatching()
                        onResult(InstallResult.Installed)
                    }
                    PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                        @Suppress("DEPRECATION")
                        val confirm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                            intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                        } else {
                            intent.getParcelableExtra(Intent.EXTRA_INTENT)
                        }
                        if (confirm != null) {
                            asked = true
                            launchConfirmation(confirm)
                            onResult(InstallResult.AwaitingUser)
                        } else {
                            stopWatching()
                            onResult(InstallResult.Failed("Android didn't say how to confirm the install."))
                        }
                    }
                    else -> {
                        stopWatching()
                        onResult(
                            InstallResult.Failed(
                                installFailureMessage(
                                    status,
                                    intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE),
                                ),
                            ),
                        )
                    }
                }
            }
        }
        receiver.also { this.receiver = it }
        val filter = IntentFilter(ACTION_INSTALL_STATUS)
        // Only this app's own status reaches it. Below API 33 ContextCompat does that with a
        // signature permission, which this app holds: the installer sends our PendingIntent as us.
        ContextCompat.registerReceiver(context, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    private fun stopWatching() {
        receiver?.let { runCatching { context.unregisterReceiver(it) } }
        receiver = null
    }

    companion object {
        const val ACTION_INSTALL_STATUS = "app.semaphorechat.android.UPDATE_INSTALL_STATUS"

        /** Whether this app may install packages yet (`canRequestPackageInstalls`, API 26+). */
        fun canInstall(context: Context): Boolean = context.packageManager.canRequestPackageInstalls()

        /** What a refused session says, with the signature mismatch called out plainly. */
        fun installFailureMessage(status: Int, message: String?): String {
            val detail = message.orEmpty()
            if (
                status == PackageInstaller.STATUS_FAILURE_INCOMPATIBLE ||
                detail.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") ||
                detail.contains("signatures do not match", ignoreCase = true)
            ) {
                return "The update isn't signed with the same key as the installed app. " +
                    "Uninstall this app and install the new version from the release page."
            }
            return when (status) {
                PackageInstaller.STATUS_FAILURE_ABORTED -> "The install was cancelled."
                PackageInstaller.STATUS_FAILURE_BLOCKED -> "Android blocked the install."
                PackageInstaller.STATUS_FAILURE_CONFLICT -> "The update conflicts with the installed app."
                PackageInstaller.STATUS_FAILURE_INVALID -> "Android says the downloaded APK isn't valid."
                PackageInstaller.STATUS_FAILURE_STORAGE -> "There isn't enough storage to install the update."
                else -> detail.ifBlank { "Android couldn't install the update." }
            }
        }
    }
}
