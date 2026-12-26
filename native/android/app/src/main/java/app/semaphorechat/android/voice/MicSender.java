// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice;

import io.livekit.android.room.track.LocalAudioTrack;
import livekit.org.webrtc.RtpParameters;
import livekit.org.webrtc.RtpSender;

/**
 * Changes what a published mic is sent at. The SDK keeps the track's sender internal to its Kotlin
 * module, which Java can still call; an SDK bump that moves it fails the build.
 */
final class MicSender {
    private MicSender() {}

    static void setMaxBitrate(LocalAudioTrack track, int bitsPerSecond) {
        RtpSender sender = track.getSender$livekit_android_sdk_release();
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
