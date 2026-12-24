// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

/**
 * The labels the kit's own controls say, shared with the tests: a busy button, a required field,
 * an alert's Dismiss and a sheet's Back and Close.
 */
object KitText {
    /** A control at work: its state description. */
    const val BUSY = "Busy"

    /** A field the form needs: its state description. */
    const val REQUIRED = "Required"

    const val DISMISS = "Dismiss"
    const val BACK = "Back"
    const val CLOSE = "Close"

    /** A push-to-talk button's double tap, with a screen reader: "Double-tap to start talking". */
    const val START_TALKING = "start talking"
    const val STOP_TALKING = "stop talking"
}
