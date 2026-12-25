// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

/**
 * A device test a JVM test already covers, named beside each use: pushes to main run it, a pull
 * request does not (native/scripts/android-device-test.sh, SEMAPHORE_PR_DEVICE_TESTS). Leave a test
 * unmarked, so it runs on pull requests, unless its whole behaviour has such a test: what only a
 * device has (real media, the system's services and apps, the Keystore) does not.
 */
@Retention(AnnotationRetention.RUNTIME)
@Target(AnnotationTarget.CLASS, AnnotationTarget.FUNCTION)
annotation class MainOnly
