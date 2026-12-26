// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import io.livekit.android.events.RoomEvent
import io.livekit.android.room.participant.Participant
import io.livekit.android.room.track.LocalAudioTrack
import io.livekit.android.room.track.Track
import uniffi.semaphore.voiceBitrateBps

/**
 * The rate the call's mic is sent at: the channel's own, else the preset's. A published mic is put
 * on it in place, with no republish; also after a publish and a reconnect, as a republish goes by
 * the options the mic was first published with. A call that never had a channel rate is left as
 * the SDK published it.
 */
internal class MicBitrate(
    /** The published mic, or null. */
    private val mic: () -> LocalAudioTrack?,
    private val presetBps: () -> Int,
    private val failed: (Throwable) -> Unit,
) {
    @Volatile private var channelKbps: UInt? = null

    /** Whether this call has had a channel rate, which the sender may still be on. */
    @Volatile private var rated = false

    fun set(kbps: UInt?) {
        channelKbps = kbps
        if (kbps != null) rated = true
        apply()
    }

    /** A connect: the rate set for it is in place already. */
    fun newCall() {
        rated = channelKbps != null
    }

    fun bps(): Int = voiceBitrateBps(channelKbps, presetBps().toULong()).toInt()

    fun apply() {
        if (!rated) return
        val track = mic() ?: return
        MicSender.setMaxBitrate(track, { bps() }, { failed(it) })
    }

    /** A reconnect, or [local] publishing its mic. */
    fun onEvent(event: RoomEvent, local: () -> Participant) {
        val published = event is RoomEvent.TrackPublished &&
            event.publication.source == Track.Source.MICROPHONE &&
            event.participant === local()
        if (published || event is RoomEvent.Reconnected) apply()
    }
}
