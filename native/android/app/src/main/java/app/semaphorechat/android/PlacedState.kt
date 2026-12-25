// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import app.semaphorechat.android.screens.Route

/**
 * A value that belongs to the page it was set on ([page]) and survives process death. A new process
 * shows the start screen before it opens the saved page again, so unlike `rememberSaveable(page)`
 * the value is kept through that: it reads null there, and is dropped only when another page is
 * shown.
 */
@Composable
internal fun rememberPlacedState(page: Route): MutableState<String?> {
    val kept = rememberSaveable { mutableStateOf<String?>(null) }
    val setOn = rememberSaveable { mutableStateOf<String?>(null) }
    val here = page.toString()
    // The start of the app, not a page anyone went to.
    val starting = page == Route.Start || page == Route.Community(null)
    SideEffect {
        if (!starting && setOn.value != here) kept.value = null
    }
    return object : MutableState<String?> {
        override var value: String?
            get() = kept.value.takeIf { setOn.value == here }
            set(new) {
                setOn.value = here
                kept.value = new
            }

        override fun component1() = this.value
        override fun component2(): (String?) -> Unit = { this.value = it }
    }
}
