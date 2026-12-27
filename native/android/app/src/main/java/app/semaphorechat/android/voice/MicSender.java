// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice;

import io.livekit.android.room.track.LocalAudioTrack;
import io.livekit.android.webrtc.peerconnection.RTCThreadUtilsKt;
import java.util.function.Consumer;
import java.util.function.IntSupplier;
import kotlin.Unit;
import livekit.org.webrtc.RtpParameters;
import livekit.org.webrtc.RtpSender;

/**
 * Changes what a published mic is sent at. The SDK keeps the track's sender internal to its Kotlin
 * module, which Java can still call; an SDK bump that moves it fails the build.
 */
final class MicSender {
    private MicSender() {}

    /**
     * Queues the change on LiveKit's RTC thread, where the SDK disposes tracks and senders, and
     * returns at once: the caller never waits. The sender is fetched, read and set there, and the
     * rate is asked for there too, so that of several queued changes the newest lands last.
     */
    static void setMaxBitrate(LocalAudioTrack track, IntSupplier bitsPerSecond, Consumer<Throwable> failed) {
        RTCThreadUtilsKt.executeOnRTCThread(track.getRtcThreadToken(), () -> {
            try {
                if (!track.isDisposed$livekit_android_sdk_release()) {
                    set(track.getSender$livekit_android_sdk_release(), bitsPerSecond.getAsInt());
                }
            } catch (RuntimeException e) {
                failed.accept(e);
            }
            return Unit.INSTANCE;
        });
    }

    private static void set(RtpSender sender, int bitsPerSecond) {
        if (sender == null) {
            return;
        }
        // The sender says what is really being sent.
        RtpParameters parameters = sender.getParameters();
        if (parameters.encodings.stream()
                .allMatch(e -> e.maxBitrateBps != null && e.maxBitrateBps == bitsPerSecond)) {
            return;
        }
        for (RtpParameters.Encoding encoding : parameters.encodings) {
            encoding.maxBitrateBps = bitsPerSecond;
        }
        if (!sender.setParameters(parameters)) {
            throw new IllegalStateException("the sender refused the bitrate");
        }
    }
}
