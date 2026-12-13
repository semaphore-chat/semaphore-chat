// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import java.math.BigInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.semaphore.SendingVideo

/**
 * [StatsSummary]: the call details numbers from WebRTC stats, worked out as the desktop engine
 * does; and the engine's [LiveKitMediaEngine.diagnostics] over it.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class StatsSummaryTest {
    private fun stat(id: String, type: String, vararg members: Pair<String, Any?>) = RtcStat(id, type, mapOf(*members))

    /** A connection whose transport picked `pair`, from a `local` to a `remote` candidate. */
    private fun connection(
        local: String,
        remote: String,
        rtt: Double? = 0.04,
        bytesIn: Long = 0,
        bytesOut: Long = 0,
        extra: List<RtcStat> = emptyList(),
    ) = listOf(
        stat(
            "T1", "transport",
            "selectedCandidatePairId" to "P1",
            "bytesReceived" to BigInteger.valueOf(bytesIn),
            "bytesSent" to BigInteger.valueOf(bytesOut),
        ),
        stat("P0", "candidate-pair", "localCandidateId" to "Lx", "remoteCandidateId" to "Rx", "currentRoundTripTime" to 0.9),
        stat("P1", "candidate-pair", "localCandidateId" to "L1", "remoteCandidateId" to "R1", "currentRoundTripTime" to rtt),
        stat("L1", "local-candidate", "candidateType" to local, "address" to "192.168.1.5", "port" to 5000),
        stat("R1", "remote-candidate", "candidateType" to remote, "address" to "203.0.113.9", "port" to 7882),
        stat("Lx", "local-candidate", "candidateType" to "prflx"),
    ) + extra

    @Test
    fun candidateTypesAndRttComeFromTheSelectedPairOnly() {
        val (summary, _) = StatsSummary.summarize(
            connection("host", "srflx", rtt = 0.0415),
            connection("relay", "srflx", rtt = 0.2),
            previous = null,
            nowMs = 1_000,
        )
        assertEquals(listOf("host", "relay", "srflx"), summary.candidateTypes)
        assertEquals("the publisher's RTT", 42u, summary.rttMs)
        // Never an address: only the type reaches the summary.
        assertEquals(false, summary.toString().contains("192.168"))
    }

    @Test
    fun withoutASelectedPairANominatedSucceededOneCounts() {
        val stats = listOf(
            stat("P", "candidate-pair", "localCandidateId" to "L", "remoteCandidateId" to "R", "nominated" to true,
                "state" to "succeeded", "totalRoundTripTime" to 0.3, "responsesReceived" to BigInteger.valueOf(3)),
            stat("L", "local-candidate", "candidateType" to "host"),
            stat("R", "remote-candidate", "candidateType" to "nonsense"),
        )
        val (summary, _) = StatsSummary.summarize(stats, emptyList(), null, 0)
        assertEquals("an unknown type is dropped", listOf("host"), summary.candidateTypes)
        assertEquals("the average while no current RTT", 100u, summary.rttMs)
    }

    @Test
    fun nothingMeasuredYetIsNullNotZero() {
        val (summary, totals) = StatsSummary.summarize(emptyList(), emptyList(), null, 5)
        assertEquals(emptyList<String>(), summary.candidateTypes)
        assertNull(summary.rttMs)
        assertNull(summary.packetLossPct)
        assertNull(summary.jitterMs)
        assertNull(summary.sending)
        assertNull(summary.audioCodec)
        assertNull(summary.bitrateInKbps)
        assertEquals(StatsTotals(5, 0, 0), totals)
    }

    @Test
    fun lossJitterAndCodecFromTheAudioWeReceive() {
        val subscriber = connection(
            "host", "host",
            extra = listOf(
                stat("I1", "inbound-rtp", "kind" to "audio", "packetsReceived" to 950L, "packetsLost" to 50,
                    "jitter" to 0.012, "codecId" to "C1"),
                stat("I2", "inbound-rtp", "kind" to "audio", "packetsReceived" to 0L, "packetsLost" to -3, "jitter" to 0.5),
                stat("I3", "inbound-rtp", "kind" to "video", "packetsReceived" to 10_000L, "packetsLost" to 9_000),
                stat("C1", "codec", "mimeType" to "audio/OPUS"),
            ),
        )
        val (summary, _) = StatsSummary.summarize(emptyList(), subscriber, null, 0)
        assertEquals(5f, summary.packetLossPct!!, 0.001f)
        assertEquals("a stream that received nothing has no jitter", 12u, summary.jitterMs)
        assertEquals("opus", summary.audioCodec)
    }

    @Test
    fun lossFallsBackToWhatTheServerSaysItLostOfOurs() {
        val publisher = listOf(stat("RI", "remote-inbound-rtp", "kind" to "audio", "fractionLost" to 0.02))
        val (summary, _) = StatsSummary.summarize(publisher, emptyList(), null, 0)
        assertEquals(2f, summary.packetLossPct!!, 0.001f)
    }

    @Test
    fun sendingIsTheLargestVideoLayerAndOurCodecWins() {
        val publisher = listOf(
            stat("O1", "outbound-rtp", "kind" to "video", "frameWidth" to 320L, "frameHeight" to 180L, "framesPerSecond" to 15.0),
            stat("O2", "outbound-rtp", "kind" to "video", "frameWidth" to 1280L, "frameHeight" to 720L, "framesPerSecond" to 29.6),
            stat("O3", "outbound-rtp", "kind" to "video", "frameWidth" to 0L, "frameHeight" to 0L),
            stat("OA", "outbound-rtp", "kind" to "audio", "codecId" to "CA"),
            stat("CA", "codec", "mimeType" to "audio/red"),
        )
        val subscriber = listOf(
            stat("I1", "inbound-rtp", "kind" to "audio", "packetsReceived" to 1L, "codecId" to "C1"),
            stat("C1", "codec", "mimeType" to "audio/opus"),
        )
        val (summary, _) = StatsSummary.summarize(publisher, subscriber, null, 0)
        assertEquals(SendingVideo(1280u, 720u, 30u), summary.sending)
        assertEquals("red", summary.audioCodec)
    }

    @Test
    fun bitratesAreBytesSinceTheLastSummary() {
        val first = StatsSummary.summarize(
            connection("host", "host", bytesIn = 1_000, bytesOut = 500),
            connection("host", "host", bytesIn = 3_000, bytesOut = 0),
            null,
            10_000,
        )
        assertNull("the first has nothing to compare with", first.first.bitrateInKbps)
        assertEquals(StatsTotals(10_000, 4_000, 500), first.second)
        val second = StatsSummary.summarize(
            connection("host", "host", bytesIn = 126_000, bytesOut = 63_000),
            connection("host", "host", bytesIn = 3_000, bytesOut = 0),
            first.second,
            11_000,
        )
        // 125,000 bytes in and 62,500 out over one second.
        assertEquals(1_000u, second.first.bitrateInKbps)
        assertEquals(500u, second.first.bitrateOutKbps)
        val restarted = StatsSummary.summarize(emptyList(), emptyList(), second.second, 12_000)
        assertNull("counters that went back are a new call", restarted.first.bitrateInKbps)
    }

    @Test
    fun theEngineMeasuresOnlyAConnectedCall() = runTest {
        val gateway = FakeRoomGateway()
        var now = 1_000L
        val log = mutableListOf<String>()
        val engine = LiveKitMediaEngine(gateway, FakeCore(), backgroundScope, { message, _ -> log += message }) { now }
        runCurrent()
        gateway.nextStats = RoomGateway.Stats(connection("host", "relay", bytesIn = 0), emptyList())
        assertNull("no call", engine.diagnostics())

        engine.connect("wss://livekit.example", "token", 1u)
        val first = engine.diagnostics()!!
        assertEquals(listOf("host", "relay"), first.candidateTypes)
        assertNull(first.bitrateInKbps)
        now = 2_000
        gateway.nextStats = RoomGateway.Stats(connection("host", "relay", bytesIn = 1_000), emptyList())
        assertEquals(8u, engine.diagnostics()!!.bitrateInKbps)

        gateway.statsFailure = IllegalStateException("closed")
        assertNull("a failed read is no numbers", engine.diagnostics())
        assertEquals(listOf("the call's stats could not be read"), log)
        gateway.statsFailure = null

        engine.disconnect()
        assertNull("the call is over", engine.diagnostics())
        engine.connect("wss://livekit.example", "token", 2u)
        assertNull("a new call starts its bitrates again", engine.diagnostics()!!.bitrateInKbps)
    }

    @Test
    fun aStatsReadAcrossADisconnectIsDiscarded() = runTest {
        val gateway = FakeRoomGateway()
        var now = 1_000L
        val engine = LiveKitMediaEngine(gateway, FakeCore(), backgroundScope, { _, _ -> }) { now }
        runCurrent()
        gateway.nextStats = RoomGateway.Stats(connection("host", "relay", bytesIn = 1_000), emptyList())
        engine.connect("wss://livekit.example", "token", 1u)
        assertNull(engine.diagnostics()!!.bitrateInKbps)

        // The old call's read is in the gateway when the call ends and another starts.
        now = 2_000
        gateway.nextStats = RoomGateway.Stats(connection("host", "relay", bytesIn = 3_000), emptyList())
        val gate = CompletableDeferred<Unit>()
        gateway.statsGate = gate
        val oldRead = async { engine.diagnostics() }
        runCurrent()
        engine.disconnect()
        engine.connect("wss://livekit.example", "token", 2u)
        now = 3_000
        gateway.statsGate = null
        gate.complete(Unit)
        assertNull("the ended call's stats are not the new call's", oldRead.await())

        now = 4_000
        gateway.nextStats = RoomGateway.Stats(connection("host", "relay", bytesIn = 6_000), emptyList())
        assertNull("the new call's totals were not overwritten", engine.diagnostics()!!.bitrateInKbps)
    }
}
