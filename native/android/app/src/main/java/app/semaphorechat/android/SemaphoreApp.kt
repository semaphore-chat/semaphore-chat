// SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.
package app.semaphorechat.android

import android.app.Application
import app.semaphorechat.android.telecom.TelecomRuntime
import io.livekit.android.LiveKit
import io.livekit.android.util.LoggingLevel

/**
 * The process's [Application]: it runs before any activity, service or receiver, so TLS is ready
 * whichever component starts the process (a push, a share target, a deep link), not only
 * [MainActivity].
 */
private const val TAG = "SemaphoreApp"

class SemaphoreApp : Application() {
    override fun onCreate() {
        super.onCreate()
        // rustls-platform-verifier reads Android's trust store through the JVM, and needs an
        // application Context to do it. semaphore-net refuses to build a TLS client until this
        // has run, and a JNI failure throws here. NativeLib.init is idempotent and loads
        // libsemaphore_mobile.so. It doesn't check that the Kotlin half
        // (org.rustls.platformverifier) is present: a stripped one shows up at the first handshake.
        NativeLib.init(this)
        AppLog.d(TAG, "process start")
        // The phone's call system, once for the process: a refusal leaves DM calls on the path they
        // had before Telecom (#1008).
        TelecomRuntime.init(this)
        // The LiveKit SDK logs nothing by default, so a failed negotiation (an answer it refused
        // or dropped, an offer it could not send) left no trace in the device tests' logcat
        // (#1303). Debug builds, which the device tests run, log it under the SDK's own tags.
        if (BuildConfig.DEBUG) LiveKit.loggingLevel = LoggingLevel.DEBUG
    }
}
