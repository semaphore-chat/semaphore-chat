// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.ValueSource
import org.gradle.api.provider.ValueSourceParameters
import java.io.ByteArrayOutputStream
import java.security.MessageDigest
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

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
        // Puts the device tests' shared fake server back after every test.
        testInstrumentationRunnerArguments["listener"] = "app.semaphorechat.android.FakeServerResetListener"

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

    // The device tests' fake-server control request, so a JVM test reaches it too (FakeControlTest).
    sourceSets.getByName("test") {
        java.srcDir("src/androidTest/java/app/semaphorechat/android/fakecontrol")
    }
}

/**
 * The notices the bundled dependencies must travel with, as one text asset
 * (`assets/open_source_licences.txt`): the fonts' SIL Open Font License (design/fonts), the
 * icons' licence (design/icons), and the Apache-2.0 libraries the Android build bundles (the
 * UnifiedPush connector, Tink, LiveKit, Accompanist's drawable painter and ZXing, in src/main/licences). An "Open source licences"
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
                file.name.startsWith("zxing") -> "ZXing (Apache-2.0)"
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
        layout.projectDirectory.file("src/main/licences/zxing-license.txt"),
    )
    output.set(layout.buildDirectory.file("generated/licenceAssets/open_source_licences.txt"))
}
tasks.named("preBuild") { dependsOn(openSourceLicences) }

// The JVM test (src/test): the generated bindings over a host build of libsemaphore_mobile.so,
// against semaphore-fake-server. native/scripts/android.sh passes where both are; without them the
// test is skipped, and android.sh fails a run that skipped it.
android.testOptions.unitTests.all { test ->
    // Core's grouping cases (RowFactsJvmTest).
    test.systemProperty("semaphore.rowVectors", layout.projectDirectory.file("../../fixtures/rows/grouping.json").asFile.absolutePath)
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
    // One copy of the bindings per JVM. A Robolectric sandbox loads every class again, and a second
    // `uniffi.*` registers its callback tables with the one native library, which then calls the
    // sandbox's handle maps: later tests fail with "Invalid handle", by class order (#1623). The
    // property reaches every Robolectric runner; a custom runner can't, as the sandbox cache ignores
    // package lists and the first class at an SDK decides.
    test.systemProperty("org.robolectric.packagesToNotAcquire", "uniffi.,com.sun.jna.")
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
    // DM calls through the phone's call system (#1008): CallsManager over Telecom, with a backport
    // ConnectionService below Android 14 (merged from its own manifest).
    implementation("androidx.core:core-telecom:1.0.0")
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
    // Reading a sign-in QR code off the camera's frames (CodeScanner). The decoder alone: no
    // Google Play services, no camera code of its own.
    implementation("com.google.zxing:core:3.5.4")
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
    // LiveKitPatchTest hands the SDK's PeerConnectionTransport its SDP parser, a runtime-only
    // dependency of livekit-android (the same version).
    testImplementation("javax.sip:android-jain-sip-ri:1.3.0-91")
    // LocalParticipantPatchTest builds a real Room and LocalParticipant over the SDK's own mocks
    // (its signal socket, PeerConnectionFactory and Dagger test component), as the SDK's tests do.
    // Same version as livekit-android above.
    testImplementation("io.livekit:livekit-android-test:2.31.0") {
        exclude(group = "net.java.dev.jna")
    }
    // MicBitrateTest's fake sender is a mock. The version livekit-android-test runs with.
    testImplementation("org.mockito:mockito-core:4.11.0")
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

// ---------------------------------------------------------------------------------------------
// The LiveKit patch (README.md, "LiveKit patch"): livekit-android's PeerConnectionTransport,
// LocalParticipant and RemoteTrackPublication, from ../livekit-patch, swapped into the SDK's AAR by an artifact transform on
// every configuration this module resolves, so the APK, the unit tests and the instrumented tests
// all run it. `-Psemaphore.livekitPatch=off` turns the swap off for debug, unit-test and
// instrumented-test builds only, to show the patch's tests failing
// without it: a release build always has the patch,
// and one asked for with the switch off fails.

/** Whether an AAR has been through [LiveKitPatch] (true) or not yet (false). */
val liveKitPatched: Attribute<Boolean> = Attribute.of("semaphore.livekitPatched", Boolean::class.javaObjectType)
val patchedLiveKitVersion: String = providers.gradleProperty("semaphore.livekitPatchedVersion").get()
/** Each patched file's main class (LiveKitPatch.FILES) to the sha256 of the SDK's own. */
val patchedLiveKitClassSha256s: Map<String, String> = LiveKitPatch.FILES.associate { file ->
    file.mainClass to providers.gradleProperty(file.shaProperty).get()
}
val liveKitPatchOn = providers.gradleProperty("semaphore.livekitPatch").getOrElse("on") != "off"

/**
 * Rewrites livekit-android's AAR: in its classes.jar, the classes ../livekit-patch compiled
 * replace the SDK's own from each patched file ([FILES]: the class, its nested classes, lambdas
 * and the file facade). Every other AAR passes through. It fails the build when:
 * - livekit-android is not the version the patch was taken from, or a patched file's main class
 *   is not the class that version shipped (a version bumped without porting the source);
 * - a field or method of the SDK's replaced named classes, other than a private or synthetic
 *   one, is missing from the patched classes (a call from the rest of the SDK would not link);
 * - a named class of a patched file (not a lambda, an anonymous or a synthetic class) has no
 *   patched counterpart (`$DefaultImpls`, say, that another SDK class calls);
 * - a named class the name rule takes for a patched file's was compiled from another source file,
 *   or the patch compiles a class of no patched file;
 * - a reference from any class of the output jar to a patched file's class, synthetic members
 *   and anonymous classes included, does not resolve ([LiveKitReferences]).
 *
 * A patched file's other top-level classes (PeerConnectionTransport.kt's TrackBitrateInfo) are
 * replaced when the patch compiles them, and stay the SDK's when it leaves them out (the trimmed
 * LocalParticipant.kt's publish options).
 */
abstract class LiveKitPatch : TransformAction<LiveKitPatch.Parameters> {
    interface Parameters : TransformParameters {
        @get:InputFiles
        @get:PathSensitive(PathSensitivity.RELATIVE)
        val patchClasses: ConfigurableFileCollection

        @get:Input
        val patchedVersion: Property<String>

        /** Each patched file's main class (a jar path) to the sha256 of [patchedVersion]'s own. */
        @get:Input
        val patchedClassSha256s: MapProperty<String, String>
    }

    @get:InputArtifact
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val inputArtifact: Provider<FileSystemLocation>

    override fun transform(outputs: TransformOutputs) {
        val aar = inputArtifact.get().asFile
        val version = Regex("""livekit-android-(\d+\.\d+\.\d+\S*)\.aar""").matchEntire(aar.name)?.groupValues?.get(1)
        if (version == null) {
            outputs.file(inputArtifact)
            return
        }
        refusal(version, parameters.patchedVersion.get())?.let { throw GradleException(it) }
        // The compiled classes, by their path in the jar; Kotlin's module file stays the SDK's.
        val replacements = sortedMapOf<String, ByteArray>()
        for (root in parameters.patchClasses.files) {
            root.walkTopDown().filter { it.isFile && it.name.endsWith(".class") }.forEach {
                replacements[it.relativeTo(root).invariantSeparatorsPath] = it.readBytes()
            }
        }
        for (file in FILES) {
            if (file.mainClass !in replacements) {
                throw GradleException("the LiveKit patch compiled no ${file.mainClass} (${parameters.patchClasses.files})")
            }
        }

        val out = outputs.file(aar.name)
        ZipFile(aar).use { zip ->
            ZipOutputStream(out.outputStream()).use { writer ->
                for (entry in zip.entries()) {
                    writer.putNextEntry(ZipEntry(entry.name).apply { time = entry.time })
                    if (entry.name == "classes.jar") {
                        writer.write(patchJar(zip.getInputStream(entry).readBytes(), replacements))
                    } else {
                        zip.getInputStream(entry).use { it.copyTo(writer) }
                    }
                    writer.closeEntry()
                }
            }
        }
    }

    /**
     * The SDK's classes from the patched file that the patch's compile no longer makes (a renamed
     * lambda) go too. Dagger's generated factory is not from that file and stays.
     */
    private fun fromPatchedFile(name: String) = patchedFileOf(name) != null

    private fun patchedFileOf(name: String) = FILES.firstOrNull { it.owns(name) }

    /** Whether [bytes] (the class [name]) was compiled from one of the patched files. */
    private fun compiledFromPatchedFile(name: String, bytes: ByteArray): Boolean {
        val source = sourceOf(bytes)
        return FILES.any { it.sourceFile == source && it.stem.substringBeforeLast('/') == name.substringBeforeLast('/') }
    }

    private fun sourceOf(bytes: ByteArray): String? {
        var source: String? = null
        org.objectweb.asm.ClassReader(bytes).accept(
            object : org.objectweb.asm.ClassVisitor(org.objectweb.asm.Opcodes.ASM9) {
                override fun visitSource(file: String?, debug: String?) {
                    source = file
                }
            },
            org.objectweb.asm.ClassReader.SKIP_CODE,
        )
        return source
    }

    private fun patchJar(jar: ByteArray, replacements: Map<String, ByteArray>): ByteArray {
        val bytes = ByteArrayOutputStream()
        val seen = mutableSetOf<String>()
        val missing = mutableListOf<String>()
        val dropped = mutableListOf<String>()
        ZipInputStream(jar.inputStream()).use { input ->
            ZipOutputStream(bytes).use { writer ->
                while (true) {
                    val entry = input.nextEntry ?: break
                    val name = entry.name
                    seen += name
                    val replacement = replacements[name]
                    val file = patchedFileOf(name)
                    if (file != null) {
                        val original = input.readBytes()
                        // An anonymous class inlined from another file names that file as its source.
                        val anonymous = droppable(original)
                        if (!anonymous) checkSource(name, original, file)
                        if (replacement == null) {
                            if (!anonymous) dropped += name
                            continue
                        }
                        writer.putNextEntry(ZipEntry(name).apply { time = entry.time })
                        if (name == file.mainClass) checkOriginal(name, original)
                        // Only the file's own code reaches an anonymous class (a lambda's captures
                        // shape its constructor), so only named classes must keep their members.
                        if (!anonymous) {
                            (members(original) - members(replacement)).mapTo(missing) { "${name.removeSuffix(".class")}: $it" }
                        }
                        writer.write(replacement)
                        writer.closeEntry()
                        continue
                    }
                    writer.putNextEntry(ZipEntry(name).apply { time = entry.time })
                    if (replacement == null) {
                        // Not a patched file's, or one of its top-level classes the patch left out.
                        input.copyTo(writer)
                    } else {
                        // Another top-level class of a patched file (PeerConnectionTransport.kt's
                        // TrackBitrateInfo): only a patched file's classes are replaced.
                        if (!compiledFromPatchedFile(name, replacement)) {
                            throw GradleException("the LiveKit patch compiles $name, which is in no patched file")
                        }
                        val original = input.readBytes()
                        (members(original) - members(replacement)).mapTo(missing) { "${name.removeSuffix(".class")}: $it" }
                        writer.write(replacement)
                    }
                    writer.closeEntry()
                }
                for ((name, replacement) in replacements) {
                    if (name in seen) continue
                    // Only the patched file's own new classes may be added, nothing else of the SDK's.
                    if (!fromPatchedFile(name) && !compiledFromPatchedFile(name, replacement)) {
                        throw GradleException("the LiveKit patch adds $name, which the SDK does not have")
                    }
                    writer.putNextEntry(ZipEntry(name).apply { time = 0L })
                    writer.write(replacement)
                    writer.closeEntry()
                }
            }
        }
        if (dropped.isNotEmpty()) {
            throw GradleException(
                "the LiveKit patch compiled no counterpart for named classes of a patched file, which the rest of " +
                    "the SDK may use (a nested class renamed, or DefaultImpls no longer generated?):\n  " +
                    dropped.joinToString("\n  "),
            )
        }
        if (missing.isNotEmpty()) {
            throw GradleException(
                "the LiveKit patch's classes lack members the SDK's have, which the rest of the SDK may call " +
                    "(an internal name mangled for another module?):\n  " + missing.joinToString("\n  "),
            )
        }
        // What the member by member check above exempts (a `$default` method, an anonymous object
        // of an inline function) is still used from other files: every reference must resolve.
        val output = linkedMapOf<String, ByteArray>()
        ZipInputStream(bytes.toByteArray().inputStream()).use { input ->
            while (true) {
                val entry = input.nextEntry ?: break
                if (entry.name.endsWith(".class")) output[entry.name.removeSuffix(".class")] = input.readBytes()
            }
        }
        val patched = (seen.filter { fromPatchedFile(it) } + replacements.keys)
            .filter { it.endsWith(".class") }.map { it.removeSuffix(".class") }.toSet()
        val broken = LiveKitReferences.broken(output, patched)
        if (broken.isNotEmpty()) {
            throw GradleException(
                "the patched livekit-android has references into the patched files that do not resolve, which " +
                    "would fail in the running app:\n  " + broken.joinToString("\n  "),
            )
        }
        return bytes.toByteArray()
    }

    private fun checkOriginal(name: String, original: ByteArray) {
        val sha256 = MessageDigest.getInstance("SHA-256").digest(original).joinToString("") { "%02x".format(it) }
        val expected = parameters.patchedClassSha256s.get().getValue(name)
        if (sha256 != expected) {
            val property = FILES.first { it.mainClass == name }.shaProperty
            throw GradleException(
                "livekit-android's $name is not the one native/android/livekit-patch was taken from " +
                    "(sha256 $sha256, $property says $expected): " +
                    "port the patch to this version's source (native/android/README.md, \"LiveKit patch\").",
            )
        }
    }

    /** The name rule ([PatchedFile.owns]) must only take classes compiled from the patched file. */
    private fun checkSource(name: String, bytes: ByteArray, file: PatchedFile) {
        val source = sourceOf(bytes)
        if (source != file.sourceFile) {
            throw GradleException("the LiveKit patch would replace $name, compiled from $source, not ${file.sourceFile}")
        }
    }

    /**
     * Whether an SDK class of a patched file may go without a patched counterpart: only the
     * file's own code reaches a lambda, an anonymous class (a coroutine's continuation) or a
     * synthetic one (`$WhenMappings`), and the patch's compile may name them differently.
     */
    private fun droppable(bytes: ByteArray): Boolean {
        val reader = org.objectweb.asm.ClassReader(bytes)
        if (reader.access and org.objectweb.asm.Opcodes.ACC_SYNTHETIC != 0) return true
        var anonymous = false
        reader.accept(
            object : org.objectweb.asm.ClassVisitor(org.objectweb.asm.Opcodes.ASM9) {
                override fun visitInnerClass(name: String, outerName: String?, innerName: String?, access: Int) {
                    if (name == reader.className && innerName == null) anonymous = true
                }
            },
            org.objectweb.asm.ClassReader.SKIP_CODE,
        )
        return anonymous
    }

    /** A class's fields and methods that other classes can reach: not private, not synthetic. */
    private fun members(bytes: ByteArray): Set<String> {
        val found = mutableSetOf<String>()
        fun reachable(access: Int, name: String) =
            access and org.objectweb.asm.Opcodes.ACC_PRIVATE == 0 &&
                access and org.objectweb.asm.Opcodes.ACC_SYNTHETIC == 0 &&
                !name.startsWith("access$")
        org.objectweb.asm.ClassReader(bytes).accept(
            object : org.objectweb.asm.ClassVisitor(org.objectweb.asm.Opcodes.ASM9) {
                override fun visitField(access: Int, name: String, descriptor: String, signature: String?, value: Any?) =
                    null.also { if (reachable(access, name)) found += "field $name $descriptor" }

                override fun visitMethod(access: Int, name: String, descriptor: String, signature: String?, exceptions: Array<String>?) =
                    null.also { if (reachable(access, name)) found += "method $name$descriptor" }
            },
            org.objectweb.asm.ClassReader.SKIP_CODE,
        )
        return found
    }

    /**
     * A patched source file: the classes whose jar path starts with [stem] are its (the class,
     * its nested classes and lambdas, and the `Kt` facade), except Dagger's generated
     * `_Factory`s, which are not from the file and stay the SDK's.
     */
    class PatchedFile(val stem: String, val shaProperty: String) {
        val mainClass = "$stem.class"
        val sourceFile = stem.substringAfterLast('/') + ".kt"

        fun owns(name: String) = name.startsWith(stem) && !name.startsWith("${stem}_Factory")
    }

    companion object {
        /** The patched files: livekit-patch/src/main/kotlin has exactly these. */
        val FILES = listOf(
            PatchedFile("io/livekit/android/room/PeerConnectionTransport", "semaphore.livekitPatchedClassSha256"),
            PatchedFile(
                "io/livekit/android/room/participant/LocalParticipant",
                "semaphore.livekitPatchedLocalParticipantSha256",
            ),
            PatchedFile(
                "io/livekit/android/room/track/RemoteTrackPublication",
                "semaphore.livekitPatchedRemoteTrackPublicationSha256",
            ),
        )

        /** Why a livekit-android of [version] cannot take the patch, or null if it can. */
        fun refusal(version: String, patched: String): String? =
            if (version == patched) {
                null
            } else {
                "livekit-android is $version, but native/android/livekit-patch patches $patched. " +
                    "Port the patch to $version, or drop each patched file whose fix $version has " +
                    "(livekit/client-sdk-android#1091 and #1097, #1296, a paused video left blank): native/android/README.md, \"LiveKit patch\"."
            }
    }
}

/**
 * The linker's check, done at build time: every class, field and method that [classes] (a jar's,
 * by internal name) use of the classes named in `targets` must be there, synthetic ones too. A
 * member inherited from a class outside the jar is taken to be there.
 */
object LiveKitReferences {
    private class Shape(val supers: List<String>, val methods: Map<String, Boolean>, val fields: Map<String, Boolean>)

    private val objectMethods =
        setOf("<init>", "clone", "equals", "finalize", "getClass", "hashCode", "notify", "notifyAll", "toString", "wait")

    /** One line per reference that does not resolve, naming what uses what. */
    fun broken(classes: Map<String, ByteArray>, targets: Set<String>): List<String> {
        val shapes = classes.mapValues { shape(it.value) }
        val found = sortedSetOf<String>()

        // Whether `owner`, or a supertype, has the member: static as the instruction expects.
        fun resolves(owner: String, key: String, method: Boolean, static: Boolean): Boolean {
            val shape = shapes[owner]
                ?: return owner != "java/lang/Object" || (method && key.substringBefore('(') in objectMethods)
            val declared = (if (method) shape.methods else shape.fields)[key]
            if (declared != null) return declared == static
            if (key.startsWith("<init>")) return false
            return shape.supers.any { resolves(it, key, method, static) }
        }

        for ((from, bytes) in classes) {
            fun type(name: String) {
                val element = if (name.startsWith("[")) org.objectweb.asm.Type.getType(name).elementType else null
                if (element != null && element.sort != org.objectweb.asm.Type.OBJECT) return
                val owner = element?.internalName ?: name
                if (owner in targets && owner !in shapes) found += "$from uses $owner: no such class"
            }

            fun member(owner: String, name: String, descriptor: String, method: Boolean, static: Boolean) {
                type(owner)
                if (owner !in targets || owner !in shapes) return
                val key = if (method) "$name$descriptor" else "$name $descriptor"
                if (!resolves(owner, key, method, static)) {
                    val kind = (if (static) "static " else "") + (if (method) "method" else "field")
                    found += "$from uses $owner.$key: no such $kind"
                }
            }

            fun constant(value: Any?) {
                when (value) {
                    is org.objectweb.asm.Type ->
                        if (value.sort == org.objectweb.asm.Type.OBJECT || value.sort == org.objectweb.asm.Type.ARRAY) {
                            type(value.internalName)
                        }
                    is org.objectweb.asm.Handle -> member(
                        value.owner,
                        value.name,
                        value.desc,
                        value.tag > org.objectweb.asm.Opcodes.H_PUTSTATIC,
                        value.tag == org.objectweb.asm.Opcodes.H_GETSTATIC ||
                            value.tag == org.objectweb.asm.Opcodes.H_PUTSTATIC ||
                            value.tag == org.objectweb.asm.Opcodes.H_INVOKESTATIC,
                    )
                }
            }

            val code = object : org.objectweb.asm.MethodVisitor(org.objectweb.asm.Opcodes.ASM9) {
                override fun visitMethodInsn(opcode: Int, owner: String, name: String, descriptor: String, isInterface: Boolean) =
                    member(owner, name, descriptor, true, opcode == org.objectweb.asm.Opcodes.INVOKESTATIC)

                override fun visitFieldInsn(opcode: Int, owner: String, name: String, descriptor: String) = member(
                    owner,
                    name,
                    descriptor,
                    false,
                    opcode == org.objectweb.asm.Opcodes.GETSTATIC || opcode == org.objectweb.asm.Opcodes.PUTSTATIC,
                )

                override fun visitTypeInsn(opcode: Int, name: String) = type(name)

                override fun visitMultiANewArrayInsn(descriptor: String, dimensions: Int) = type(descriptor)

                override fun visitLdcInsn(value: Any?) = constant(value)

                override fun visitInvokeDynamicInsn(
                    name: String,
                    descriptor: String,
                    bootstrap: org.objectweb.asm.Handle,
                    vararg arguments: Any?,
                ) {
                    constant(bootstrap)
                    arguments.forEach { constant(it) }
                }
            }
            shapes.getValue(from).supers.forEach { type(it) }
            org.objectweb.asm.ClassReader(bytes).accept(
                object : org.objectweb.asm.ClassVisitor(org.objectweb.asm.Opcodes.ASM9) {
                    override fun visitMethod(access: Int, name: String, descriptor: String, signature: String?, exceptions: Array<String>?) =
                        code
                },
                org.objectweb.asm.ClassReader.SKIP_DEBUG or org.objectweb.asm.ClassReader.SKIP_FRAMES,
            )
        }
        return found.toList()
    }

    private fun shape(bytes: ByteArray): Shape {
        val reader = org.objectweb.asm.ClassReader(bytes)
        val methods = mutableMapOf<String, Boolean>()
        val fields = mutableMapOf<String, Boolean>()
        reader.accept(
            object : org.objectweb.asm.ClassVisitor(org.objectweb.asm.Opcodes.ASM9) {
                private fun static(access: Int) = access and org.objectweb.asm.Opcodes.ACC_STATIC != 0

                override fun visitField(access: Int, name: String, descriptor: String, signature: String?, value: Any?) =
                    null.also { fields["$name $descriptor"] = static(access) }

                override fun visitMethod(access: Int, name: String, descriptor: String, signature: String?, exceptions: Array<String>?) =
                    null.also { methods["$name$descriptor"] = static(access) }
            },
            org.objectweb.asm.ClassReader.SKIP_CODE,
        )
        return Shape(listOfNotNull(reader.superName) + reader.interfaces, methods, fields)
    }
}

/**
 * [LiveKitReferences]'s test, on two made-up classes: what a caller uses and the patched class
 * lacks (a `$default` method, a field, an inline function's anonymous object) is reported by name,
 * and what it has, or inherits from outside the jar, is not.
 */
val testLiveKitReferenceCheck by tasks.registering {
    doLast {
        fun clazz(name: String, body: org.objectweb.asm.ClassWriter.() -> Unit): ByteArray {
            val writer = org.objectweb.asm.ClassWriter(0)
            writer.visit(
                org.objectweb.asm.Opcodes.V1_8, org.objectweb.asm.Opcodes.ACC_PUBLIC, name, null, "java/lang/Object", null,
            )
            writer.body()
            writer.visitEnd()
            return writer.toByteArray()
        }
        val patched = clazz("Patched") { visitMethod(org.objectweb.asm.Opcodes.ACC_PUBLIC, "kept", "()V", null, null).visitEnd() }
        val caller = clazz("Caller") {
            val code = visitMethod(org.objectweb.asm.Opcodes.ACC_PUBLIC, "call", "()V", null, null)
            code.visitCode()
            for (name in listOf("kept", "hashCode")) {
                val descriptor = if (name == "kept") "()V" else "()I"
                code.visitMethodInsn(org.objectweb.asm.Opcodes.INVOKEVIRTUAL, "Patched", name, descriptor, false)
            }
            code.visitMethodInsn(org.objectweb.asm.Opcodes.INVOKESTATIC, "Patched", "send\$default", "(I)V", false)
            code.visitFieldInsn(org.objectweb.asm.Opcodes.GETFIELD, "Patched", "gone", "I")
            code.visitTypeInsn(org.objectweb.asm.Opcodes.NEW, "Patched\$inlined\$1")
            code.visitEnd()
        }
        val found = LiveKitReferences.broken(
            mapOf("Patched" to patched, "Caller" to caller),
            setOf("Patched", "Patched\$inlined\$1"),
        )
        val expected = listOf(
            "Caller uses Patched\$inlined\$1: no such class",
            "Caller uses Patched.gone I: no such field",
            "Caller uses Patched.send\$default(I)V: no such static method",
        )
        if (found.sorted() != expected.sorted()) {
            throw GradleException("LiveKitReferences reported $found, expected $expected")
        }
    }
}

val liveKitPatchClasses by configurations.creating {
    isCanBeConsumed = false
    isCanBeResolved = true
    attributes {
        attribute(Usage.USAGE_ATTRIBUTE, objects.named("semaphore-livekit-patch-classes"))
    }
}

dependencies {
    liveKitPatchClasses(project(":livekit-patch"))
    attributesSchema { attribute(liveKitPatched) }
    artifactTypes.maybeCreate("aar").attributes.attribute(liveKitPatched, false)
    registerTransform(LiveKitPatch::class) {
        from.attribute(liveKitPatched, false).attribute(ArtifactTypeDefinition.ARTIFACT_TYPE_ATTRIBUTE, "aar")
        to.attribute(liveKitPatched, true).attribute(ArtifactTypeDefinition.ARTIFACT_TYPE_ATTRIBUTE, "aar")
        parameters {
            patchClasses.from(liveKitPatchClasses)
            patchedVersion.set(patchedLiveKitVersion)
            patchedClassSha256s.set(patchedLiveKitClassSha256s)
        }
    }
}

/**
 * The version check, whatever the switch says: livekit-android as this module resolves it must be
 * the version the patch was taken from (the transform checks the class itself where it runs).
 */
val checkLiveKitPatchVersion by tasks.registering {
    val graph = configurations.named("releaseRuntimeClasspath").flatMap { it.incoming.resolutionResult.rootComponent }
    val patched = patchedLiveKitVersion
    doLast {
        val found = mutableSetOf<String>()
        fun walk(component: org.gradle.api.artifacts.result.ResolvedComponentResult, seen: MutableSet<Any>) {
            if (!seen.add(component.id)) return
            val module = component.moduleVersion
            if (module != null && module.group == "io.livekit" && module.name == "livekit-android") found += module.version
            component.dependencies.filterIsInstance<org.gradle.api.artifacts.result.ResolvedDependencyResult>()
                .forEach { walk(it.selected, seen) }
        }
        walk(graph.get(), mutableSetOf())
        if (found.isEmpty()) throw GradleException("livekit-android is not in the release runtime classpath")
        found.forEach { version -> LiveKitPatch.refusal(version, patched)?.let { throw GradleException(it) } }
    }
}

// The transform's patch classes are built by ../livekit-patch first. Gradle does not schedule the
// tasks behind a transform parameter on its own, and every variant task here follows preBuild.
tasks.named("preBuild") { dependsOn(liveKitPatchClasses, checkLiveKitPatchVersion, testLiveKitReferenceCheck) }

configurations.configureEach {
    // The switch never reaches a release configuration: a release always carries the patch.
    val switchedOff = !liveKitPatchOn && !name.contains("release", ignoreCase = true)
    if (isCanBeResolved && name != liveKitPatchClasses.name && !switchedOff) attributes.attribute(liveKitPatched, true)
}

if (!liveKitPatchOn) {
    gradle.taskGraph.whenReady {
        val release = allTasks.filter { it.project == project && it.name.contains("release", ignoreCase = true) }
        if (release.isNotEmpty()) {
            throw GradleException(
                "semaphore.livekitPatch=off is for debug and test builds; a release build always carries the " +
                    "LiveKit patch (asked for: ${release.take(3).joinToString { it.path }}, ${release.size} release tasks in all)",
            )
        }
    }
}

// LiveKitPatchTest builds the SDK's `internal` PeerConnectionTransport, and LocalParticipantPatchTest
// calls LocalParticipant's internal publishTracksInfo, as the SDK's own tests do:
// the unit tests (only) see livekit-android's internals.
tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>().configureEach {
    if (name.endsWith("UnitTestKotlin")) {
        friendPaths.from(libraries.filter { it.path.contains("livekit-android-$patchedLiveKitVersion") })
    }
}
