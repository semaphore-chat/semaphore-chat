// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice;

import io.livekit.android.room.ConnectionState;
import io.livekit.android.room.RTCEngine;
import io.livekit.android.room.Room;
import io.livekit.android.room.participant.LocalParticipant;

/**
 * What only the SDK's engine knows, which is internal to the SDK. Java can read it under the names
 * Kotlin compiles it to, so a LiveKit bump that moves it fails the build.
 */
public final class LiveKitConnection {
    private LiveKitConnection() {}

    /** Whether the connection is up. A quick reconnect leaves the room CONNECTED and posts nothing. */
    public static boolean isUp(LocalParticipant local) {
        return local.getEngine$livekit_android_sdk_release().getConnectionState() == ConnectionState.CONNECTED;
    }

    /**
     * Waits until the room's connections are closed: Room.disconnect() can return before that, when
     * the SDK is already ending the call on another thread. True once they are, false after
     * {@code timeoutMs}. Not for the SDK's RTC thread, which does the closing.
     */
    public static boolean awaitClosed(Room room, long timeoutMs) throws InterruptedException {
        RTCEngine engine = room.getEngine$livekit_android_sdk_release();
        long deadline = System.nanoTime() + timeoutMs * 1_000_000;
        while (engine.getTransport$livekit_android_sdk_release() != null) {
            if (System.nanoTime() - deadline >= 0) return false;
            Thread.sleep(2);
        }
        return true;
    }
}
