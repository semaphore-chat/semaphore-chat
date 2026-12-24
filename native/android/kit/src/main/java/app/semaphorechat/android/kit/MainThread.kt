// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.collectAsState
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext

/**
 * Where a composition's coroutines continue after waiting on something that resumes them from
 * another thread: a flow the model writes from `Dispatchers.Default` or IO, a `withContext` that
 * returns from a worker. The main thread, without a hop when already there.
 *
 * Compose dispatches its own coroutines to the main thread in the app, but not under the test
 * rule: there they run unconfined (an `UnconfinedTestDispatcher`), so a collector resumed by a
 * worker carries on on the worker, sends the snapshot's apply notifications from it, and the
 * recomposer then recomposes and applies the frame on that worker. Views touched off the main
 * thread follow (`CalledFromWrongThreadException`, a SnapshotStateObserver seen on two threads;
 * #972). Naming the main thread here holds in both. An effect takes it as [UiEffect], a coroutine
 * of a composition's scope as `launch(UiDispatcher)`.
 */
val UiDispatcher: CoroutineDispatcher get() = Dispatchers.Main.immediate

/**
 * [collectAsState] with the collector on the main thread ([UiDispatcher]): the value a worker
 * set is written to the composition's state, and recomposed, there. Use it, not
 * `collectAsState()`, for every flow the UI reads.
 */
@Composable
fun <T> StateFlow<T>.collectOnMain(): State<T> = collectAsState(UiDispatcher)

/**
 * [LaunchedEffect] whose whole body runs on the main thread ([UiDispatcher]). Use it for an effect
 * that waits on a worker (a `withContext(Dispatchers.IO)`, a read of core, a flow a worker emits):
 * in a plain one the wait ends on the worker, and even an effect that writes no state sends the
 * snapshot's apply notifications from there (#1500).
 */
@Composable
fun UiEffect(vararg keys: Any?, block: suspend CoroutineScope.() -> Unit) {
    LaunchedEffect(*keys) { withContext(UiDispatcher, block) }
}
