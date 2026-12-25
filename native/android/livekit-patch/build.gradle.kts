// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.
//
// Three source files of the LiveKit Android SDK, patched, from its v2.31.0 tag:
// - io.livekit.android.room.PeerConnectionTransport with livekit/client-sdk-android#1091 applied
//   (livekit-pr-1091.patch). Without it the SDK can add a queued ICE candidate to a PeerConnection
//   it has already disposed (#1258, livekit/client-sdk-android#1090). Then the
//   PeerConnectionTransport part of #1097 (livekit-pr-1097.patch): without it an offer can be set
//   and never sent, and nothing published reaches the server (#1303, client-sdk-android#1088).
// - io.livekit.android.room.participant.LocalParticipant, trimmed to the class and the file's
//   top-level functions, with a track's id read on the RTC thread (livekit-local-participant.patch).
//   Without it a room closing mid-publish can free the track under the read (#1296).
// - io.livekit.android.room.track.RemoteTrackPublication, never stopping a paused video track in
//   libwebrtc (livekit-remote-track-publication.patch). Without it a video that is paused while its
//   packets still arrive can stay blank for good.
// #1258 and #1296 are native crashes that take the whole app down.
//
// This module only compiles those files against the SDK they patch. Nothing depends on it as a
// library: app/build.gradle.kts swaps the compiled classes into the SDK's AAR with an artifact
// transform (the "LiveKit patch" section of native/android/README.md).

import org.jetbrains.kotlin.gradle.tasks.KotlinCompile

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

/**
 * The LiveKit version the patched source was taken from (gradle.properties). The transform in
 * app/build.gradle.kts refuses any other version of the SDK.
 */
val patchedLiveKitVersion = providers.gradleProperty("semaphore.livekitPatchedVersion").get()

android {
    namespace = "app.semaphorechat.android.livekitpatch"
    compileSdk = 35
    buildToolsVersion = "35.0.0"

    defaultConfig {
        minSdk = 26
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        // The SDK's own module name, so the patched class's `internal` members keep the mangled
        // JVM names the rest of the SDK calls (getPeerConnection$livekit_android_sdk_release): the
        // Kotlin Android plugin appends the variant, `_release`, itself. The transform in
        // app/build.gradle.kts fails if any member of the SDK's classes is missing from these.
        moduleName.set("livekit-android-sdk")
    }
}

// The patched files use the SDK's `internal` declarations (the RTC thread helpers, the SDP
// extensions), as they do inside the SDK: the SDK's classes are a friend module of this one.
tasks.withType<KotlinCompile>().configureEach {
    friendPaths.from(libraries.filter { it.path.contains("livekit-android-$patchedLiveKitVersion") })
}

dependencies {
    compileOnly("io.livekit:livekit-android:$patchedLiveKitVersion")
    // What the file imports that the SDK's POM lists as runtime only: at the versions the SDK
    // asks for, except coroutines, at the app's (app/build.gradle.kts).
    compileOnly("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    compileOnly("com.google.dagger:dagger:2.46")
    compileOnly("javax.sip:android-jain-sip-ri:1.3.0-91")
    compileOnly("androidx.annotation:annotation:1.7.1")
    compileOnly("com.google.protobuf:protobuf-javalite:3.25.9")
}

// The compiled classes of the release build, for app/build.gradle.kts's transform.
val patchClasses by configurations.creating {
    isCanBeConsumed = true
    isCanBeResolved = false
    attributes {
        attribute(Usage.USAGE_ATTRIBUTE, objects.named("semaphore-livekit-patch-classes"))
    }
    // Kotlin's output directory for the release variant; AGP registers the task after this script.
    outgoing.artifact(layout.buildDirectory.dir("tmp/kotlin-classes/release")) {
        type = "directory"
        builtBy(tasks.matching { it.name == "compileReleaseKotlin" })
    }
}
