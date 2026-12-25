// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.screens.CallEndedModel
import app.semaphorechat.android.screens.CallNoticeModel
import app.semaphorechat.android.screens.VoiceCallModel
import uniffi.semaphore.CallNotice
import uniffi.semaphore.CallNoticeSeverity
import uniffi.semaphore.CoreException
import uniffi.semaphore.callEndedNotice
import uniffi.semaphore.joinFailedNotice
import uniffi.semaphore.joinFailureLabel
import uniffi.semaphore.VoiceEnded
import uniffi.semaphore.JoinFailure
import uniffi.semaphore.JoinFailureClass
import uniffi.semaphore.VoiceDiagnosticsView
import app.semaphorechat.android.screens.CallDetailsEvent
import app.semaphorechat.android.screens.CallDetailsModel
import app.semaphorechat.android.screens.CallMediaDetails
import app.semaphorechat.android.screens.FailedJoinDetails
import app.semaphorechat.android.screens.JoinFailureNotice
import app.semaphorechat.android.screens.serverHostShown

private fun CallNotice.toModel(): CallNoticeModel = CallNoticeModel(
    severity = when (severity) {
        CallNoticeSeverity.ERROR -> AlertSeverity.Danger
        CallNoticeSeverity.WARNING -> AlertSeverity.Warning
        CallNoticeSeverity.INFO -> AlertSeverity.Info
    },
    title = title,
    message = message,
    retry = retry,
)

/** The call that ended, as the notice draws it; the room's name is the one the app last knew. */
fun voiceEndedModel(ended: VoiceEnded, roomName: String): CallEndedModel =
    CallEndedModel(roomName = roomName, notice = callEndedNotice(ended.reason).toModel())

/** A failed join core gave no class: core's words for an unknown one, with [why] as the text. */
internal fun unclassifiedFailure(why: String): JoinFailureNotice =
    JoinFailureNotice(joinFailedNotice(JoinFailureClass.UNKNOWN).toModel().copy(message = why))

private const val JOIN_FAILED = "Couldn't join the call."

/** Core's word for a join that was given up: nothing failed, so nothing is said. */
internal fun leftWhileJoining(failure: Throwable): Boolean =
    failure.message?.contains("the call was left while joining") == true

/**
 * The alert for a join that threw [failure]. Core classifies a failed join and keeps it as
 * `last_failure`; one that changed since [before] (read just before the join) is this join's.
 * A join that failed before core got to it (or was superseded) keeps only its own words.
 */
fun joinFailureNotice(failure: Throwable, before: JoinFailure?, after: JoinFailure?): JoinFailureNotice =
    after?.takeIf { it != before }?.let { JoinFailureNotice(joinFailedNotice(it.`class`).toModel()) }
        ?: unclassifiedFailure((failure as? CoreException)?.let { failureText(it, JOIN_FAILED) } ?: failure.message ?: JOIN_FAILED)

/**
 * The call details sheet's model, from core's debug view and the call on screen. The last failed
 * join keeps only its class and timing: its message goes into the copied report, redacted.
 */
fun callDetailsModel(view: VoiceDiagnosticsView, call: VoiceCallModel?): CallDetailsModel = CallDetailsModel(
    call = call,
    status = callStatus(view.status),
    serverHost = serverHostShown(view.serverHost),
    media = view.media?.let { media ->
        CallMediaDetails(
            candidateTypes = media.candidateTypes,
            rttMs = media.rttMs?.toInt(),
            packetLossPct = media.packetLossPct,
            jitterMs = media.jitterMs?.toInt(),
            sending = media.sending?.let { Triple(it.width.toInt(), it.height.toInt(), it.fps.toInt()) },
            audioCodec = media.audioCodec,
            bitrateInKbps = media.bitrateInKbps?.toInt(),
            bitrateOutKbps = media.bitrateOutKbps?.toInt(),
        )
    },
    lastFailure = view.lastFailure?.let {
        FailedJoinDetails(joinFailureLabel(it.`class`), it.durationMs.toLong(), it.atMs.toLong())
    },
    events = view.events.map { CallDetailsEvent(it.atMs.toLong(), it.message) },
)
