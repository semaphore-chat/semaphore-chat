// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import uniffi.semaphore.MediaDiagnostics
import uniffi.semaphore.SendingVideo
import kotlin.math.roundToInt

/**
 * One WebRTC stats entry, as `RTCStats` gives it: its id, its type (`candidate-pair`,
 * `inbound-rtp`, ...) and its members. Values are `Number`, `Boolean` or `String`.
 */
data class RtcStat(val id: String, val type: String, val members: Map<String, Any?>) {
    fun number(name: String): Double? = (members[name] as? Number)?.toDouble()
    fun long(name: String): Long = (members[name] as? Number)?.toLong() ?: 0L
    fun text(name: String): String? = members[name] as? String
    fun flag(name: String): Boolean = members[name] as? Boolean ?: false
}

/** Byte totals at a moment, for the next summary's bitrates. */
data class StatsTotals(val atMs: Long, val received: Long, val sent: Long)

/**
 * What the call details sheet shows about the call (`MediaEngineHost.diagnostics`), from the two
 * peer connections' stats (publisher and subscriber). The same numbers, worked out the same way,
 * as the desktop engine's (`semaphore-media-livekit/src/diagnostics.rs`, `summarize`):
 *
 * - Candidate types: the selected pair's local and remote ICE candidate types, on each connection.
 *   Only the type: never the address.
 * - RTT: the publisher's selected pair (the subscriber's when not publishing).
 * - Loss: what we receive, lost / (received + lost) over the call, else what the SFU says it lost
 *   of ours (remote-inbound `fractionLost`).
 * - Jitter: the audio we receive, the worst stream's.
 * - Sending: the largest video layer we send.
 * - Codec: what our audio goes out as, else what audio comes in as (`opus`, not `audio/opus`).
 * - Bitrates: transport bytes since [previous], so the first summary has none.
 */
object StatsSummary {
    fun summarize(
        publisher: List<RtcStat>,
        subscriber: List<RtcStat>,
        previous: StatsTotals?,
        nowMs: Long,
    ): Pair<MediaDiagnostics, StatsTotals> {
        val (publisherKinds, publisherRtt) = selected(publisher)
        val (subscriberKinds, subscriberRtt) = selected(subscriber)
        val candidateTypes = (publisherKinds + subscriberKinds).toSortedSet().toList()

        var received = 0L
        var lost = 0L
        var jitter: Double? = null
        var inboundCodec: String? = null
        for (stat in subscriber) {
            if (stat.type != "inbound-rtp" || stat.text("kind") != "audio") continue
            val packets = stat.long("packetsReceived")
            received += packets
            lost += stat.long("packetsLost").coerceAtLeast(0)
            if (packets > 0) jitter = maxOf(jitter ?: 0.0, stat.number("jitter") ?: 0.0)
            inboundCodec = inboundCodec ?: codecOf(subscriber, stat.text("codecId"))
        }
        val packetLossPct = if (received + lost > 0) {
            lost.toFloat() / (received + lost).toFloat() * 100f
        } else {
            publisher.firstOrNull { it.type == "remote-inbound-rtp" && it.text("kind") == "audio" }
                ?.number("fractionLost")?.let { (it * 100.0).toFloat() }
        }
        val sending = publisher
            .filter { it.type == "outbound-rtp" && it.text("kind") == "video" }
            .mapNotNull { stat ->
                val width = stat.long("frameWidth")
                val height = stat.long("frameHeight")
                if (width <= 0 || height <= 0) return@mapNotNull null
                val fps = (stat.number("framesPerSecond") ?: 0.0).roundToInt()
                SendingVideo(width.toUInt(), height.toUInt(), fps.coerceAtLeast(0).toUInt())
            }
            .maxWithOrNull(compareBy<SendingVideo>({ it.width * it.height }, { it.fps }))
        val outboundCodec = publisher
            .firstOrNull { it.type == "outbound-rtp" && it.text("kind") == "audio" }
            ?.let { codecOf(publisher, it.text("codecId")) }

        val (publisherIn, publisherOut) = transportBytes(publisher)
        val (subscriberIn, subscriberOut) = transportBytes(subscriber)
        val totals = StatsTotals(nowMs, publisherIn + subscriberIn, publisherOut + subscriberOut)
        fun rate(nowBytes: Long, thenBytes: Long, thenMs: Long): UInt? {
            val ms = nowMs - thenMs
            // A new call starts the counters again: no rate across that.
            return if (ms > 0 && nowBytes >= thenBytes) ((nowBytes - thenBytes) * 8 / ms).toUInt() else null
        }
        val bitrateIn = previous?.let { rate(totals.received, it.received, it.atMs) }
        val bitrateOut = previous?.let { rate(totals.sent, it.sent, it.atMs) }
        return MediaDiagnostics(
            candidateTypes = candidateTypes,
            rttMs = publisherRtt ?: subscriberRtt,
            packetLossPct = packetLossPct,
            jitterMs = jitter?.let { (it * 1000.0).roundToInt().toUInt() },
            sending = sending,
            audioCodec = outboundCodec ?: inboundCodec,
            bitrateInKbps = bitrateIn,
            bitrateOutKbps = bitrateOut,
        ) to totals
    }

    /** The transport's selected candidate pair, else a nominated pair that succeeded. */
    private fun selectedPair(stats: List<RtcStat>): RtcStat? {
        val chosen = stats
            .filter { it.type == "transport" }
            .mapNotNull { it.text("selectedCandidatePairId")?.takeIf(String::isNotEmpty) }
        return stats.firstOrNull { stat ->
            stat.type == "candidate-pair" &&
                (stat.id in chosen || (chosen.isEmpty() && stat.flag("nominated") && stat.text("state") == "succeeded"))
        }
    }

    /** The selected pair's candidate types and RTT in ms. */
    private fun selected(stats: List<RtcStat>): Pair<List<String>, UInt?> {
        val pair = selectedPair(stats) ?: return emptyList<String>() to null
        val local = pair.text("localCandidateId")
        val remote = pair.text("remoteCandidateId")
        val kinds = stats
            .filter {
                (it.type == "local-candidate" && it.id == local) ||
                    (it.type == "remote-candidate" && it.id == remote)
            }
            .mapNotNull { it.text("candidateType")?.takeIf { type -> type in CANDIDATE_TYPES } }
        // The latest measurement; early in a call only the average over the responses so far.
        val current = pair.number("currentRoundTripTime") ?: 0.0
        val responses = pair.long("responsesReceived")
        val seconds = when {
            current > 0.0 -> current
            responses > 0 -> (pair.number("totalRoundTripTime") ?: 0.0) / responses
            else -> 0.0
        }
        return kinds to if (seconds > 0.0) (seconds * 1000.0).roundToInt().toUInt() else null
    }

    private fun codecOf(stats: List<RtcStat>, codecId: String?): String? {
        codecId ?: return null
        val mime = stats.firstOrNull { it.type == "codec" && it.id == codecId }?.text("mimeType") ?: return null
        return mime.substringAfter('/').lowercase()
    }

    private fun transportBytes(stats: List<RtcStat>): Pair<Long, Long> =
        stats.filter { it.type == "transport" }
            .fold(0L to 0L) { (received, sent), stat ->
                (received + stat.long("bytesReceived")) to (sent + stat.long("bytesSent"))
            }

    /** The only values a candidate type may take: anything else is not shown. */
    private val CANDIDATE_TYPES = setOf("host", "srflx", "prflx", "relay")
}
