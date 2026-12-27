// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.ScanProblem
import app.semaphorechat.android.screens.ScanProblemText
import uniffi.semaphore.CodeSignInWords

/** Whether this phone has a camera to scan with: without one "Scan a code" is not shown. */
internal fun canScan(context: Context): Boolean =
    SemaphoreHost.cameraForTest != null ||
        context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)

/**
 * "Scan a code"'s press: asks for the camera (only here), then opens the scanner whatever the
 * answer, which says what to do about a refusal.
 */
@Composable
internal fun rememberScanTap(open: () -> Unit): () -> Unit {
    val context = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { open() }
    return {
        if (context.checkSelfPermission(CAMERA_PERMISSION) == PackageManager.PERMISSION_GRANTED) {
            open()
        } else {
            ask.launch(CAMERA_PERMISSION)
        }
    }
}

/**
 * The scanner's camera, for as long as its screen is composed: released when the screen is left or
 * the app is no longer visible, and while any call rings or runs. What it shows of the camera.
 */
@Composable
internal fun scanCamera(model: AppModel, words: CodeSignInWords): Pair<ScanView, ScanProblemText?> {
    val context = LocalContext.current
    val app = context.applicationContext
    val scanner = remember(model) {
        CodeScanner(
            SemaphoreHost.cameraForTest?.invoke() ?: AndroidCameraSource(app),
            onText = model.codeSignIn::onScanned,
            busy = { model.voice?.room?.value != null || model.ringing.value != null || phoneInCall(app) },
        )
    }
    val room by (model.voice?.room ?: NO_ROOM).collectOnMain()
    val ringing by model.ringing.collectOnMain()
    var phone by remember { mutableStateOf(phoneInCall(app)) }
    PhoneModeEffect(scanner) { phone = it }
    val ourCall by rememberUpdatedState(room != null || ringing != null)
    fun granted() = context.checkSelfPermission(CAMERA_PERMISSION) == PackageManager.PERMISSION_GRANTED
    var allowed by remember { mutableStateOf(granted()) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    fun update(onScreen: Boolean) = scanner.update(onScreen, allowed, ourCall || phone)
    // Read again on each return: a permission given in settings, and a phone call that ended, which
    // nothing tells us of below Android 12. A camera that failed is tried again too.
    fun returned() {
        allowed = granted()
        phone = phoneInCall(app)
        update(onScreen = true)
    }
    // Released in the effect itself: nothing recomposes while the app is off screen.
    LifecycleStartEffect(scanner) {
        returned()
        onStopOrDispose { scanner.stop() }
    }
    // Back from the settings page, a permission dialog, or the other half of a split screen.
    LifecycleResumeEffect(scanner) {
        returned()
        onPauseOrDispose {}
    }
    val inCall = room != null || ringing != null || phone
    LaunchedEffect(scanner, inCall, allowed) { update(lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) }
    DisposableEffect(scanner) { onDispose { scanner.stop() } }
    val view by scanner.state.collectOnMain()
    val problem = view.problem?.let {
        ScanProblemText(
            it,
            when (it) {
                ScanProblem.Denied -> words.cameraNeeded
                ScanProblem.Busy -> words.cameraInCall
                ScanProblem.Failed -> words.cameraFailed
            },
        )
    }
    return view to problem
}
