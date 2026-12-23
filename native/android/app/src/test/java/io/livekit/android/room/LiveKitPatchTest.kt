// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.
//
// Ported from livekit/client-sdk-android#1091's PeerConnectionTransportCloseRaceTest (Apache-2.0,
// Copyright LiveKit, Inc.).

package io.livekit.android.room

import android.app.Application
import android.javax.sdp.SdpFactory
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.room.util.MediaConstraintKeys
import io.livekit.android.util.Either
import io.livekit.android.webrtc.peerconnection.RTCThreadToken
import java.lang.reflect.Proxy
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import livekit.org.webrtc.FakePeerConnection
import livekit.org.webrtc.FakePeerConnectionFactory
import livekit.org.webrtc.FakeWebRtc
import livekit.org.webrtc.IceCandidate
import livekit.org.webrtc.MediaConstraints
import livekit.org.webrtc.PeerConnection
import livekit.org.webrtc.SessionDescription
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * The LiveKit patch (native/android/livekit-patch, README.md "LiveKit patch"), on the SDK class
 * this module's build actually ships: PeerConnectionTransport.
 *
 * - #1258: a transport closed while libwebrtc is still applying a remote description must not
 *   touch its disposed PeerConnection when that finishes. Unpatched (livekit-android 2.31.0), it
 *   adds the candidates it queued, a native crash (livekit/client-sdk-android#1090), and an ICE
 *   restart's rollback creates an offer on it.
 * - #1303: a negotiation request must not cancel an offer that is already being set, and closing
 *   the transport meanwhile must still keep it from the disposed connection.
 *
 * `./gradlew :app:testDebugUnitTest -Psemaphore.livekitPatch=off --tests '*LiveKitPatchTest'`
 * runs them on the unpatched SDK, where the #1258 cases and
 * [aRequestWhileAnOfferIsBeingSetStillSendsThatOffer] fail. The other #1303 cases are controls
 * that pass either way: [twoRequestsWithinTheWaitSendOneOffer] and the two that close the
 * transport while an offer is being set.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class LiveKitPatchTest {
    private class RecordingListener : PeerConnectionTransport.Listener {
        val offers = mutableListOf<SessionDescription>()

        override fun onOffer(sd: SessionDescription, offerId: Int) {
            synchronized(offers) { offers.add(sd) }
        }
    }

    private val listener = RecordingListener()
    private lateinit var factory: FakePeerConnectionFactory
    private lateinit var transport: PeerConnectionTransport

    private val pc: FakePeerConnection
        get() = factory.created.single()

    @Before
    fun setUp() {
        // Robolectric only for the application context webrtc's factory insists on.
        FakeWebRtc.initialize(RuntimeEnvironment.getApplication())
        factory = FakePeerConnectionFactory()
        val observer = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(PeerConnection.Observer::class.java)) { _, _, _ -> null }
        transport = PeerConnectionTransport(
            config = PeerConnection.RTCConfiguration(emptyList()),
            pcObserver = observer as PeerConnection.Observer,
            listener = listener,
            ioDispatcher = Dispatchers.Unconfined,
            connectionFactory = factory,
            sdpFactory = SdpFactory.getInstance(),
            rtcThreadToken = object : RTCThreadToken {
                override val isDisposed = false
            },
        )
        pc.offerDescription = OFFER_SDP
    }

    private suspend fun awaitOffers(count: Int) {
        withTimeout(5_000) {
            while (synchronized(listener.offers) { listener.offers.size } < count) delay(10)
        }
    }

    private suspend fun awaitHeldDescription() {
        withTimeout(5_000) {
            while (pc.heldRemoteDescriptions == 0) delay(5)
        }
    }

    private suspend fun awaitHeldLocalDescription() {
        withTimeout(5_000) {
            while (pc.heldLocalDescriptions == 0) delay(5)
        }
    }

    private fun iceRestart() = MediaConstraints().apply {
        mandatory.add(MediaConstraints.KeyValuePair(MediaConstraintKeys.ICE_RESTART, MediaConstraintKeys.TRUE))
    }

    private fun offer(description: String) = SessionDescription(SessionDescription.Type.OFFER, description)

    private fun answer() = SessionDescription(SessionDescription.Type.ANSWER, "remote_answer")

    private fun candidate(index: Int) = IceCandidate("0", 0, "candidate:$index 1 udp 2130706431 10.0.2.2 7882 typ host")

    /** Closes the transport while [description] is being applied, then lets libwebrtc answer. */
    private fun closeWhileApplying(description: SessionDescription, offerId: Int) = runBlocking {
        pc.holdRemoteDescriptions = true
        val applying = async(Dispatchers.Default) { transport.setRemoteDescription(description, offerId) }
        awaitHeldDescription()
        transport.close()
        pc.completeHeldRemoteDescriptions()
        withTimeout(5_000) { applying.await() }
    }

    @Test
    fun aCloseDuringTheFirstNegotiationKeepsQueuedCandidatesOffTheDisposedConnection() {
        transport.addIceCandidate(candidate(1))

        closeWhileApplying(offer("remote_offer"), 1)

        assertEquals("candidates added to the disposed PeerConnection", 0, pc.candidatesAfterDispose)
    }

    @Test
    fun aCloseDuringAnIceRestartKeepsQueuedCandidatesOffTheDisposedConnection() {
        runBlocking { transport.setRemoteDescription(offer("remote_offer"), 1) }
        transport.prepareForIceRestart()
        transport.addIceCandidate(candidate(1))
        transport.addIceCandidate(candidate(2))

        closeWhileApplying(offer("remote_ice_restart_offer"), 2)

        assertEquals("candidates added to the disposed PeerConnection", 0, pc.candidatesAfterDispose)
    }

    /** A full reconnect's fresh publisher offers with IceRestart=true and queues until its answer. */
    @Test
    fun aCloseDuringAFreshPublishersAnswerKeepsQueuedCandidatesOffTheDisposedConnection() {
        runBlocking {
            transport.negotiate(iceRestart())
            awaitOffers(1)
        }
        transport.addIceCandidate(candidate(1))
        transport.addIceCandidate(candidate(2))

        closeWhileApplying(answer(), 1)

        assertEquals("candidates added to the disposed PeerConnection", 0, pc.candidatesAfterDispose)
    }

    @Test
    fun aCloseDuringAnIceRestartRollbackCreatesNoOfferOnTheDisposedConnection() = runBlocking {
        transport.negotiate(null)
        awaitOffers(1)
        transport.setRemoteDescription(answer(), 1)
        transport.negotiate(null)
        awaitOffers(2)

        pc.holdRemoteDescriptions = true
        transport.negotiate(iceRestart())
        awaitHeldDescription()
        transport.close()
        pc.completeHeldRemoteDescriptions()
        // The rollback's offer, if it comes, comes from the transport's own scope: give it time.
        delay(300)

        assertEquals("offers created on the disposed PeerConnection", 0, pc.offersAfterDispose)
    }

    /**
     * A second negotiation request while libwebrtc is still setting the first one's offer, as a
     * join makes (the data channels ask, then the join itself): the offer must still go out, and
     * the second one only after its answer. Unpatched, the request cancels the first one's job between
     * the two, and nothing this connection publishes ever reaches the server (#1303).
     */
    @Test
    fun aRequestWhileAnOfferIsBeingSetStillSendsThatOffer() = runBlocking {
        pc.holdLocalDescriptions = true
        transport.negotiate(null)
        awaitHeldLocalDescription()
        assertEquals(PeerConnection.SignalingState.HAVE_LOCAL_OFFER, pc.signalingState())

        transport.negotiate(null)
        // Past the second request's 20 ms wait, so it is queued behind the first offer. Nothing
        // outside the transport shows that, hence a fixed time.
        delay(100)
        pc.holdLocalDescriptions = false
        pc.completeHeldLocalDescriptions()

        awaitOffers(1)
        delay(100)
        assertEquals("offers sent before the answer", 1, synchronized(listener.offers) { listener.offers.size })
        val answered = transport.setRemoteDescription(answer(), 1)
        assertTrue("the answer was not applied: $answered", answered is Either.Left)
        awaitOffers(2)
    }

    /** The control: the same two requests, the second one inside the first one's 20 ms wait. */
    @Test
    fun twoRequestsWithinTheWaitSendOneOffer() = runBlocking {
        transport.negotiate(null)
        transport.negotiate(null)

        awaitOffers(1)
        delay(100)
        assertEquals("offers sent", 1, synchronized(listener.offers) { listener.offers.size })
    }

    @Test
    fun anOfferBeingSetWhenTheTransportClosesIsNotSent() = runBlocking {
        pc.holdLocalDescriptions = true
        transport.negotiate(null)
        awaitHeldLocalDescription()

        transport.close()
        pc.completeHeldLocalDescriptions()
        delay(300)

        assertEquals("offers sent from a closed transport", 0, synchronized(listener.offers) { listener.offers.size })
        assertEquals("descriptions set on the disposed PeerConnection", 0, pc.descriptionsAfterDispose)
    }

    /** A refused local description is retried with the unmodified offer: not after a close. */
    @Test
    fun anOfferRefusedAfterTheTransportClosedIsNotSetAgain() = runBlocking {
        pc.holdLocalDescriptions = true
        transport.negotiate(null)
        awaitHeldLocalDescription()

        transport.close()
        pc.failHeldLocalDescriptions()
        delay(300)

        assertEquals("descriptions set on the disposed PeerConnection", 0, pc.descriptionsAfterDispose)
        assertEquals("offers sent from a closed transport", 0, synchronized(listener.offers) { listener.offers.size })
    }

    private companion object {
        /** A publisher's offer the SDK's munging parses: a data channel and an Opus audio track. */
        const val OFFER_SDP = "v=0\n" +
            "o=- 3682890773448528616 3 IN IP4 127.0.0.1\n" +
            "s=-\n" +
            "t=0 0\n" +
            "a=group:BUNDLE 0 1\n" +
            "a=extmap-allow-mixed\n" +
            "a=msid-semantic: WMS PA_Qwqk4y9fcD3G\n" +
            "m=application 9 UDP/DTLS/SCTP webrtc-datachannel\n" +
            "c=IN IP4 0.0.0.0\n" +
            "a=ice-ufrag:+2SN\n" +
            "a=ice-pwd:cdmp3JptAqdOA9VRHrNsdKE9\n" +
            "a=ice-options:trickle renomination\n" +
            "a=fingerprint:sha-256 44:C7:59:DD:54:91:AC:EA:93:07:8E:4F:78:C5:A6:9B:FB:C3:16:2B:95:1C:9E:DB:3B:AE:8A:E5:76:37:6F:A2\n" +
            "a=setup:actpass\n" +
            "a=mid:0\n" +
            "a=sctp-port:5000\n" +
            "a=max-message-size:262144\n" +
            "m=audio 9 UDP/TLS/RTP/SAVPF 111\n" +
            "c=IN IP4 0.0.0.0\n" +
            "a=rtcp:9 IN IP4 0.0.0.0\n" +
            "a=ice-ufrag:+2SN\n" +
            "a=ice-pwd:cdmp3JptAqdOA9VRHrNsdKE9\n" +
            "a=ice-options:trickle renomination\n" +
            "a=fingerprint:sha-256 44:C7:59:DD:54:91:AC:EA:93:07:8E:4F:78:C5:A6:9B:FB:C3:16:2B:95:1C:9E:DB:3B:AE:8A:E5:76:37:6F:A2\n" +
            "a=setup:actpass\n" +
            "a=mid:1\n" +
            "a=sendonly\n" +
            "a=msid:PA_Qwqk4y9fcD3G 42dd9185-4ea2-4bf1-b964-1dc0eb739c6c\n" +
            "a=rtcp-mux\n" +
            "a=rtpmap:111 opus/48000/2\n" +
            "a=rtcp-fb:111 transport-cc\n" +
            "a=fmtp:111 minptime=10;useinbandfec=1\n"
    }
}
