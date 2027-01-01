// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.
//
// The app's screens, drawn with the kit and fed plain Kotlin models: no core, no bindings, no
// native library. The app module turns core's views into these models (CoreStore), so the
// screens render under Robolectric for the stories and the UI review without a Rust build.

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "app.semaphorechat.android.screens"
    compileSdk = 35
    buildToolsVersion = "35.0.0"

    defaultConfig {
        minSdk = 26
    }

    buildFeatures {
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // The kit's story palettes, sizes and `Story` (kit/src/storyShared).
    sourceSets.getByName("test") {
        java.srcDir("../kit/src/storyShared/java")
    }

    testOptions {
        unitTests {
            isIncludeAndroidResources = true
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

// The screen stories (src/test/.../stories), as the kit's: android-ui-review.sh passes
// `-Psemaphore.shotsDir=<dir>`; without it they render to build/outputs/stories.
android.testOptions.unitTests.all { test ->
    test.systemProperty(
        "semaphore.colourVectors",
        layout.projectDirectory.file("../../../design/vectors/colour.json").asFile.absolutePath,
    )
    // Read by path (the vectors) or the machine the tests run on (the image's Dockerfiles: JDK,
    // system libraries, environment): declared here, so that a change to them runs the tests
    // again instead of taking their results from the build cache.
    test.inputs.files(
        layout.projectDirectory.file("../../../design/vectors/colour.json"),
        layout.projectDirectory.file("../../docker/Dockerfile.android"),
        layout.projectDirectory.file("../../docker/Dockerfile.build"),
    ).withPropertyName("vectorsAndImage").withPathSensitivity(PathSensitivity.RELATIVE)
    test.systemProperty("roborazzi.test.record", "true")
    // Every story renders in one JVM, and the wide sizes' pictures are large: the default heap is too small.
    test.maxHeapSize = "2g"
    providers.gradleProperty("semaphore.shotsDir").orNull?.let {
        test.systemProperty("semaphore.shotsDir", it)
        test.outputs.upToDateWhen { false }
    }
    providers.gradleProperty("semaphore.stories").orNull?.let {
        test.systemProperty("semaphore.stories", it)
    }
    // See kit/build.gradle.kts: the image's user has no home of its own.
    System.getenv("ANDROID_SDK_HOME")?.let { test.systemProperty("user.home", it) }
    // The story suite renders every story in four themes at two sizes; 2g ran out once the
    // instance admin's pages joined it.
    test.maxHeapSize = "3g"
    test.testLogging {
        events("failed", "skipped")
        exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
    }
}

dependencies {
    api(project(":kit"))
    implementation(platform("androidx.compose:compose-bom:2025.04.01"))
    implementation("androidx.compose.foundation:foundation")
    // BackHandler: the system Back closes the top overlay first (design/behaviour, rule 20).
    implementation("androidx.activity:activity-compose:1.9.3")
    // The navigator's StateFlow.
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.9.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.18.1")
    // The video tile stories hand in a VideoSurface, whose renderer type is LiveKit's.
    testImplementation("io.livekit:livekit-android:2.31.0") {
        exclude(group = "net.java.dev.jna")
    }
    testImplementation("io.github.takahirom.roborazzi:roborazzi:1.60.0")
    testImplementation("io.github.takahirom.roborazzi:roborazzi-compose:1.60.0")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
