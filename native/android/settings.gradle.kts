pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
        // The Kotlin half of rustls-platform-verifier, which the TLS verifier in
        // libsemaphore_mobile.so calls into. The crate publishes it from this branch of its own
        // repository, not to Maven Central (its README, "Android"). app/build.gradle.kts pins the
        // version from native/Cargo.lock. Exclusive: org.rustls comes only from here, and nothing
        // else does.
        exclusiveContent {
            forRepository {
                maven {
                    url = uri("https://github.com/rustls/rustls-platform-verifier/raw/maven-archive/android-release-support/maven/")
                }
            }
            filter {
                includeGroup("org.rustls")
            }
        }
        // LiveKit's audio device handling (audioswitch, a fork of Twilio's) is published only on
        // JitPack, by commit. Exclusive: com.github.davidliu comes only from here.
        exclusiveContent {
            forRepository {
                maven { url = uri("https://jitpack.io") }
            }
            filter {
                includeGroup("com.github.davidliu")
            }
        }
    }
}

rootProject.name = "SemaphoreChatAndroid"
include(":app")
// The Compose kit: theme, density, fonts and components. Core-free, so its screenshot stories
// render on the JVM without the Rust library (native/scripts/android-ui-review.sh).
include(":kit")
include(":screens")
include(":livekit-patch")
