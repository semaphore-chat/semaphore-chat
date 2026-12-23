// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.
//
// After livekit-android-test's MockPeerConnection and MockPeerConnectionFactory (Apache-2.0,
// Copyright LiveKit, Inc.), with livekit/client-sdk-android#1091's held remote descriptions.

package livekit.org.webrtc

/**
 * A PeerConnection with no native side, for LiveKitPatchTest: it records what reaches it after
 * [dispose], where the real one would crash (#1258), and can hold back a remote description's
 * answer until the test lets it go, as libwebrtc does while it applies one.
 */
class FakePeerConnection : PeerConnection(NativePeerConnectionFactory { 0L }) {
    @Volatile
    var disposed = false
        private set

    @Volatile
    var candidatesAfterDispose = 0
        private set

    @Volatile
    var offersAfterDispose = 0
        private set

    /** [setLocalDescription] and [setRemoteDescription] calls. */
    @Volatile
    var descriptionsAfterDispose = 0
        private set

    /** What every [createOffer] returns. */
    var offerDescription = "local_offer"

    /** While set, [setRemoteDescription] keeps its observer until [completeHeldRemoteDescriptions]. */
    @Volatile
    var holdRemoteDescriptions = false
    private val held = mutableListOf<SdpObserver>()

    val heldRemoteDescriptions: Int
        get() = synchronized(held) { held.size }

    fun completeHeldRemoteDescriptions() {
        val observers = synchronized(held) { held.toList().also { held.clear() } }
        observers.forEach { it.onSetSuccess() }
    }

    /** While set, [setLocalDescription] keeps its observer until [completeHeldLocalDescriptions]. */
    @Volatile
    var holdLocalDescriptions = false
    private val heldLocal = mutableListOf<SdpObserver>()

    val heldLocalDescriptions: Int
        get() = synchronized(heldLocal) { heldLocal.size }

    fun completeHeldLocalDescriptions() {
        val observers = synchronized(heldLocal) { heldLocal.toList().also { heldLocal.clear() } }
        observers.forEach { it.onSetSuccess() }
    }

    fun failHeldLocalDescriptions() {
        val observers = synchronized(heldLocal) { heldLocal.toList().also { heldLocal.clear() } }
        observers.forEach { it.onSetFailure("refused") }
    }

    private var local: SessionDescription? = null
    private var remote: SessionDescription? = null
    private var state = SignalingState.STABLE

    override fun getLocalDescription(): SessionDescription? = local

    override fun getRemoteDescription(): SessionDescription? = remote

    override fun signalingState(): SignalingState = state

    override fun setLocalDescription(observer: SdpObserver, sdp: SessionDescription) {
        if (disposed) descriptionsAfterDispose++
        local = sdp
        state = next(state, sdp.type, remote = false)
        if (holdLocalDescriptions) synchronized(heldLocal) { heldLocal += observer } else observer.onSetSuccess()
    }

    override fun setRemoteDescription(observer: SdpObserver, sdp: SessionDescription) {
        if (disposed) descriptionsAfterDispose++
        remote = sdp
        state = next(state, sdp.type, remote = true)
        if (holdRemoteDescriptions) synchronized(held) { held += observer } else observer.onSetSuccess()
    }

    override fun createOffer(observer: SdpObserver?, constraints: MediaConstraints?) {
        if (disposed) offersAfterDispose++
        observer?.onCreateSuccess(SessionDescription(SessionDescription.Type.OFFER, offerDescription))
    }

    override fun createAnswer(observer: SdpObserver?, constraints: MediaConstraints?) {
        observer?.onCreateSuccess(SessionDescription(SessionDescription.Type.ANSWER, "local_answer"))
    }

    override fun addIceCandidate(candidate: IceCandidate?): Boolean {
        if (disposed) candidatesAfterDispose++
        return true
    }

    override fun getTransceivers(): List<RtpTransceiver> = emptyList()

    override fun getSenders(): List<RtpSender> = emptyList()

    override fun getReceivers(): List<RtpReceiver> = emptyList()

    override fun setConfiguration(config: RTCConfiguration): Boolean = true

    override fun close() = dispose()

    override fun dispose() {
        disposed = true
        state = SignalingState.CLOSED
    }

    override fun getNativePeerConnection(): Long = 0L

    /** The signalling states an offer and its answer move through (no pranswer, no rollback). */
    private fun next(from: SignalingState, type: SessionDescription.Type, remote: Boolean): SignalingState = when {
        from == SignalingState.CLOSED -> from
        type == SessionDescription.Type.OFFER -> if (remote) SignalingState.HAVE_REMOTE_OFFER else SignalingState.HAVE_LOCAL_OFFER
        else -> SignalingState.STABLE
    }
}

/** Makes [FakePeerConnection]s (the factory's constructor is package-private, hence this package). */
class FakePeerConnectionFactory : PeerConnectionFactory(1L) {
    val created = mutableListOf<FakePeerConnection>()

    override fun createPeerConnection(rtcConfig: PeerConnection.RTCConfiguration, observer: PeerConnection.Observer?): PeerConnection =
        FakePeerConnection().also { created += it }
}

/**
 * What PeerConnectionFactory's constructor checks for, with no native library: an application
 * context, and the library marked loaded (livekit-android-test's WebRTCInitializer does the same).
 */
object FakeWebRtc {
    fun initialize(context: android.content.Context) {
        ContextUtils.initialize(context)
        if (!NativeLibrary.isLoaded()) NativeLibrary.initialize({ true }, "")
    }
}
