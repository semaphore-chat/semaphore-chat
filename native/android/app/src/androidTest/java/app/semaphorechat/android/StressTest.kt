// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

/**
 * An opt-in stress loop. native/scripts/android-device-test.sh leaves these out of its default run
 * (the runner's `notAnnotation`), because that run fails on any skipped test. Name the class in
 * `ANDROID_TEST_CLASS`, or add `stress=true` to `ANDROID_TEST_ARGS`, to run them.
 */
@Retention(AnnotationRetention.RUNTIME)
@Target(AnnotationTarget.CLASS, AnnotationTarget.FUNCTION)
annotation class StressTest
