// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect

/** What releases the test: the page going (or recreated), the app leaving the screen, and a call. */
@Composable
internal fun DeviceTestEffects(test: DeviceTest, inCall: Boolean) {
    DisposableEffect(test) { onDispose { test.stop() } }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { test.stop() }
    LaunchedEffect(test, inCall) { if (inCall) test.stop() }
    PhoneModeEffect(test) { inCall -> if (inCall) test.stop() }
}

/** A cellular call changes the phone's audio mode without anything of ours hearing (Android 12 on). */
@Composable
internal fun PhoneModeEffect(key: Any, onMode: (inCall: Boolean) -> Unit) {
    val context = LocalContext.current.applicationContext
    val current by rememberUpdatedState(onMode)
    DisposableEffect(key, context) {
        val audio = context.getSystemService(AudioManager::class.java)
        if (Build.VERSION.SDK_INT < 31 || audio == null) return@DisposableEffect onDispose {}
        val listener = AudioManager.OnModeChangedListener { current(it != AudioManager.MODE_NORMAL) }
        audio.addOnModeChangedListener(context.mainExecutor, listener)
        onDispose { audio.removeOnModeChangedListener(listener) }
    }
}

/** A Test button's two steps: stop a running test, else ask for [permission] (only now) and start. */
@Composable
internal fun rememberTestToggle(
    permission: String,
    running: () -> Boolean,
    start: () -> Unit,
    stop: () -> Unit,
    denied: () -> Unit,
): () -> Unit {
    val context: Context = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) start() else denied()
    }
    return {
        when {
            running() -> stop()
            context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED -> start()
            else -> ask.launch(permission)
        }
    }
}

internal const val MIC_PERMISSION = Manifest.permission.RECORD_AUDIO
internal const val CAMERA_PERMISSION = Manifest.permission.CAMERA
