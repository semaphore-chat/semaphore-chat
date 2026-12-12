// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.ValueSource
import org.gradle.api.provider.ValueSourceParameters

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "app.semaphorechat.android"
    compileSdk = 35
    // Pinned to what the image installs: AGP's own default (34.0.0) would try to download itself
    // into the read-only SDK inside the image.
    buildToolsVersion = "35.0.0"

    defaultConfig {
        applicationId = "app.semaphorechat.android"
        minSdk = 26
        targetSdk = 35
        // A release build (native/scripts/android.sh --release X.Y.Z) passes both: the version, and
        // the code native/scripts/android-version-code.sh derives from it. A debug build keeps 1 and
        // 0.0.0.
        versionCode = providers.gradleProperty("semaphore.versionCode").map { it.toInt() }.getOrElse(1)
        versionName = providers.gradleProperty("semaphore.versionName").getOrElse("0.0.0")

        // The instrumented test (src/androidTest) runs on the emulator
        // (native/scripts/android-device-test.sh).
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        // The signed feed the Android updater reads (semaphore-update's DEFAULT_FEED_URL). A
        // release build gets the fixed feed; a debug build gets the same URL but only checks when
        // UPDATE_CHECKS_IN_DEBUG is on (see native/docs/android-update-test.md). Both can be
        // overridden with -Psemaphore.updateFeedUrl / -Psemaphore.updatePublicKey.
        val updateFeedUrl = providers.gradleProperty("semaphore.updateFeedUrl")
            .getOrElse("https://github.com/semaphore-chat/semaphore-chat/releases/download/native-preview-feed/latest.json")
        buildConfigField("String", "UPDATE_FEED_URL", "\"$updateFeedUrl\"")
        val updatePublicKey = providers.gradleProperty("semaphore.updatePublicKey").getOrElse("")
        buildConfigField("String", "UPDATE_PUBLIC_KEY", "\"$updatePublicKey\"")
        val updateChecksInDebug = providers.gradleProperty("semaphore.updateChecksInDebug").getOrElse("false")
        buildConfigField("boolean", "UPDATE_CHECKS_IN_DEBUG", updateChecksInDebug)

        // Only the ABIs native/scripts/android.sh built, which it passes as `-Psemaphore.abis`.
        // Its default is arm64-v8a alone: cargo-ndk is asked for that, and the image carries the
        // Rust targets it needs (x86_64-linux-android for the emulator as well).
        val abis = providers.gradleProperty("semaphore.abis").getOrElse("arm64-v8a")
        ndk {
            abiFilters += abis.split(',').map { it.trim() }.filter { it.isNotEmpty() }
        }
    }

    buildTypes {
        release {
            // No R8: JNA, the UniFFI bindings and LiveKit reach classes by reflection, and keeping
            // them is a rules project of its own. The APK is larger, and it works.
            isMinifyEnabled = false
            isShrinkResources = false
            // Unsigned: native/scripts/android.sh signs the APK afterwards with apksigner, in a
            // container of its own without network, so no key or password is ever in this build.
            signingConfig = null
        }
    }

    buildFeatures {
        compose = true
        // BuildConfig carries the update feed URL, its optional test key, and whether a debug
        // build may check (native/docs/android-update-test.md).
        buildConfig = true
    }

    testOptions {
        unitTests {
            // Robolectric reads the merged manifest (the FileProvider) and resources.
            isIncludeAndroidResources = true
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets.getByName("main") {
        // Both are written by native/scripts/android.sh before Gradle starts, and both live under
        // app/build/ so nothing generated is source: the uniffi Kotlin bindings, and the cargo-ndk
        // library (libsemaphore_mobile.so) in jniLibs/<abi>/.
        java.srcDir(layout.buildDirectory.dir("generated/uniffi"))
        jniLibs.srcDir(layout.buildDirectory.dir("rustJniLibs"))
        // open_source_licences.txt, written by openSourceLicences below.
        assets.srcDir(layout.buildDirectory.dir("generated/licenceAssets"))
    }
}

/**
 * The notices the bundled dependencies must travel with, as one text asset
 * (`assets/open_source_licences.txt`): the fonts' SIL Open Font License (design/fonts), the
 * icons' licence (design/icons), and the Apache-2.0 libraries the Android build bundles (the
 * UnifiedPush connector, Tink, LiveKit and Accompanist's drawable painter, in src/main/licences). An "Open source licences"
 * screen can show it later.
 */
abstract class OpenSourceLicences : DefaultTask() {
    @get:InputFiles
    abstract val notices: ConfigurableFileCollection

    @get:OutputFile
    abstract val output: RegularFileProperty

    @TaskAction
    fun write() {
        val text = notices.files.sortedBy { it.path }.joinToString("\n\n") { file ->
            val title = when {
                file.parentFile.name == "fonts" -> "Fonts: Figtree and Bricolage Grotesque"
                file.parentFile.name == "icons" -> "Icons: Lucide"
                file.name.startsWith("unifiedpush") -> "UnifiedPush connector and Tink (Apache-2.0)"
                file.name.startsWith("livekit") -> "LiveKit Android SDK (Apache-2.0)"
                file.name.startsWith("accompanist") -> "Accompanist Drawable Painter (Apache-2.0)"
                else -> file.parentFile.name
            }
            "$title\n${"=".repeat(title.length)}\n\n${file.readText().trim()}"
        }
        output.get().asFile.apply { parentFile.mkdirs() }.writeText(text + "\n")
    }
}

val openSourceLicences by tasks.registering(OpenSourceLicences::class) {
    // This is the app module, so ../../../ is the repository root.
    notices.from(
        layout.projectDirectory.file("../../../design/fonts/LICENSE-OFL.txt"),
        layout.projectDirectory.file("../../../design/icons/LICENSE"),
        layout.projectDirectory.file("src/main/licences/unifiedpush-connector-and-tink-license.txt"),
        layout.projectDirectory.file("src/main/licences/livekit-license.txt"),
        layout.projectDirectory.file("src/main/licences/accompanist-license.txt"),
    )
    output.set(layout.buildDirectory.file("generated/licenceAssets/open_source_licences.txt"))
}
tasks.named("preBuild") { dependsOn(openSourceLicences) }

// The JVM test (src/test): the generated bindings over a host build of libsemaphore_mobile.so,
// against semaphore-fake-server. native/scripts/android.sh passes where both are; without them the
// test is skipped, and android.sh fails a run that skipped it.
android.testOptions.unitTests.all { test ->
    for (name in listOf("hostLibDir", "fakeServer", "channelId", "authorId")) {
        providers.gradleProperty("semaphore.$name").orNull?.let {
            test.systemProperty("semaphore.$name", it)
        }
    }
    providers.gradleProperty("semaphore.hostLibDir").orNull?.let {
        test.systemProperty("jna.library.path", it)
    }
    // The image's user has no passwd entry, so the JVM's user.home is "?" and Robolectric would put
    // its android-all jars in a "?" directory here; the image's home is ANDROID_SDK_HOME (as the
    // kit's tests say).
    System.getenv("ANDROID_SDK_HOME")?.let { test.systemProperty("user.home", it) }
    test.maxHeapSize = "2g"
    test.testLogging {
        events("passed", "skipped", "failed")
        exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

/**
 * The Kotlin component of rustls-platform-verifier ships as an AAR versioned by its
 * `rustls-platform-verifier-android` crate, not by the Rust crate. Read that version from the
 * workspace's Cargo.lock so the two can never disagree: the crate's README warns that a
 * mismatch can crash at run time.
 */
abstract class RustlsAndroidVersion : ValueSource<String, RustlsAndroidVersion.Params> {
    interface Params : ValueSourceParameters {
        val lockFile: RegularFileProperty
    }

    override fun obtain(): String {
        val lines = parameters.lockFile.get().asFile.readLines()
        val name = lines.indexOfFirst { it.trim() == "name = \"rustls-platform-verifier-android\"" }
        check(name >= 0) { "rustls-platform-verifier-android is not in Cargo.lock" }
        return lines.drop(name + 1)
            .firstOrNull { it.trimStart().startsWith("version = ") }
            ?.substringAfter('"', "")
            ?.substringBefore('"', "")
            ?.takeIf { it.isNotEmpty() }
            ?: error("rustls-platform-verifier-android has no version in Cargo.lock")
    }
}

// This is the app module, so ../../ is native/.
val rustlsAndroidVersion = providers.of(RustlsAndroidVersion::class.java) {
    parameters.lockFile.set(layout.projectDirectory.file("../../Cargo.lock"))
}

dependencies {
    // The Compose kit: the theme, the density, the fonts and the components (native/android/kit).
    implementation(project(":kit"))
    // The screens, fed plain models by CoreStore (native/android/screens).
    implementation(project(":screens"))
    implementation(platform("androidx.compose:compose-bom:2025.04.01"))
    implementation("androidx.activity:activity-compose:1.9.3")
    // FileProvider, which hands an opened attachment to another app (FileOpener). activity-compose
    // already brings this version in; declared because the app uses it directly.
    implementation("androidx.core:core:1.13.1")
    // Custom Tabs: a message's web link opens in the user's browser over the app, as Discord's
    // do (#1177); the plain browser when none supports them.
    implementation("androidx.browser:browser:1.8.0")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    // The UniFFI Kotlin bindings call the Rust library through JNA; the @aar variant is the one
    // that ships Android's own JNA .so with the app. It is also the version LiveKit's FFI module
    // asks for; its own JNA is excluded from the LiveKit dependency below so this one is what
    // ships.
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    // LiveKit: the room, the WebRTC tracks and the audio routing of a voice call. Its manifest
    // adds CAMERA for video, which AndroidManifest.xml removes until video lands.
    implementation("io.livekit:livekit-android:2.31.0") {
        exclude(group = "net.java.dev.jna")
    }
    // The generated bindings' `suspend` functions (SemaphoreCore.drive and the async commands)
    // are written against kotlinx.coroutines. Compose brings it in transitively; declared here
    // because the bindings need it.
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    // UnifiedPush (D8): the distributor protocol, the Web Push key pair and the aes128gcm
    // (RFC 8291) decryption, so a push arrives without Play Services or the socket. The connector
    // names the JVM tink in its POM; the Android build uses tink-android, the same API without
    // protobuf (and the connector already bundles the fixed_webpush classes it calls).
    implementation("org.unifiedpush.android:connector:3.0.10") {
        exclude(group = "com.google.crypto.tink", module = "tink")
    }
    implementation("com.google.crypto.tink:tink-android:1.17.0")
    // The JVM half of rustls-platform-verifier: SemaphoreApp (through NativeLib) hands it to the Rust TLS verifier
    // through libsemaphore_mobile.so's nativeInit. Version from Cargo.lock, as above.
    implementation("org.rustls:rustls-platform-verifier:${rustlsAndroidVersion.get()}")

    // The JVM test: JUnit, and JNA's plain jar, which carries the desktop libjnidispatch the @aar
    // above leaves out. Robolectric runs FileOpener and AttachmentLoader against Android's own
    // FileProvider, Intent and LruCache (same version as the kit's tests).
    testImplementation("junit:junit:4.13.2")
    testImplementation("net.java.dev.jna:jna:5.19.1")
    // The voice engine's tests drive their own dispatcher and clock.
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.9.0")
    testImplementation("org.robolectric:robolectric:4.18.1")
    // The hosts' tests: their sheets as a reader presses them (the same rule as the kit's tests).
    testImplementation(platform("androidx.compose:compose-bom:2025.04.01"))
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")

    // The instrumented test (src/androidTest): JUnit on the device, and the runner that gives it
    // InstrumentationRegistry (its arguments come from `adb shell am instrument -e`).
    androidTestImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    // The device flow test drives the real screens through Compose's test rule.
    androidTestImplementation(platform("androidx.compose:compose-bom:2025.04.01"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
}
