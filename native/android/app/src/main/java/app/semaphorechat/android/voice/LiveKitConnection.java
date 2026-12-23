// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice;

import io.livekit.android.room.ConnectionState;
import io.livekit.android.room.participant.LocalParticipant;

/**
 * Whether the SDK's connection is up. A quick reconnect leaves the room CONNECTED and posts
 * nothing: only the SDK's engine knows of it, which is internal to the SDK. Java can read it under
 * the names Kotlin compiles it to, so a LiveKit bump that moves it fails the build.
 */
public final class LiveKitConnection {
    private LiveKitConnection() {}

    public static boolean isUp(LocalParticipant local) {
        return local.getEngine$livekit_android_sdk_release().getConnectionState() == ConnectionState.CONNECTED;
    }
}
