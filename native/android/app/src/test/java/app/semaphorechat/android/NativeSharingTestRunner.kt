// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import org.junit.runners.model.FrameworkMethod
import org.robolectric.RobolectricTestRunner
import org.robolectric.internal.bytecode.InstrumentationConfiguration

/**
 * Robolectric for a test that calls into libsemaphore_mobile (the push parsers): the generated
 * bindings and JNA load once, in the JVM's own class loader, shared with the JVM tests.
 *
 * Robolectric's sandbox loads every class again by default. A second copy of `uniffi.*` registers
 * its callback tables with the one native library again, and the library then calls the sandbox's
 * handle maps: every later JVM test in the same JVM fails with "UniffiHandleMap.get: Invalid
 * handle" (its WallClock, CoreListener or SecretStore), depending on the order the classes run in.
 *
 * Use it for every Robolectric test in this module, even one that never touches native code.
 * Robolectric caches one sandbox per SDK (and config) and its cache key ignores
 * `doNotAcquirePackage` (`InstrumentationConfiguration.equals` in 4.18 leaves the package lists
 * out), so the first test class at an SDK decides for all the later ones: a plain
 * `RobolectricTestRunner` class that runs first makes a sandbox that loads its own `uniffi.*`,
 * and the tests here that use this runner reuse that sandbox.
 */
class NativeSharingTestRunner(testClass: Class<*>) : RobolectricTestRunner(testClass) {
    override fun createClassLoaderConfig(method: FrameworkMethod): InstrumentationConfiguration =
        InstrumentationConfiguration.Builder(super.createClassLoaderConfig(method))
            .doNotAcquirePackage("uniffi.")
            .doNotAcquirePackage("com.sun.jna.")
            .build()
}
