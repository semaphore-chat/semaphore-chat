// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

// Plain copies of core's `call_controls` (this module can't see the FFI): the app's adapter fills
// them, and core decides every state, name and reason.

/** `ControlState`. */
enum class ControlState { Off, On, Busy, Failed, Blocked }

/** `ControlAction`: what a press does. [None] is a disabled button. */
enum class ControlAction { None, TurnOn, TurnOff, Hold, AskPermission, Resume }

/**
 * `CallControl`: one button. [label] is its accessible name and [reason] its `reason_text`.
 * [pressSays] is what a press says while it does something too.
 */
data class ControlModel(
    val state: ControlState,
    val action: ControlAction,
    val label: String,
    val reason: String? = null,
    val pressSays: String? = null,
) {
    val enabled: Boolean get() = action != ControlAction.None

    /** What a press on the button says: why it can't be used, or [pressSays]. */
    val says: String? get() = if (enabled) pressSays else reason
}

/** `CallControls`, without the screen share: a phone never shares its screen. */
data class CallControlsModel(
    val mic: ControlModel = ControlModel(ControlState.On, ControlAction.TurnOff, "Mute"),
    val deafen: ControlModel = ControlModel(ControlState.Off, ControlAction.TurnOn, "Deafen"),
    val camera: ControlModel = ControlModel(ControlState.Off, ControlAction.TurnOn, "Turn on camera"),
    /** Why the camera is off, when it failed. */
    val failure: String? = null,
)
