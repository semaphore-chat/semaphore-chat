// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import com.sun.jna.Memory
import com.sun.jna.NativeLibrary
import uniffi.semaphore_mobile.MobileHost

/**
 * `MobileHost.allow_private_media_for_tests` for the JVM tests (the fake server is on 127.0.0.1).
 * The bindings are made from the library the APK ships, which doesn't have it (the `test-support`
 * feature is off there), so this calls the host build's export straight through JNA.
 */
internal fun MobileHost.allowPrivateMediaThroughJna() {
    val function = NativeLibrary.getInstance("semaphore_mobile")
        .getFunction("uniffi_semaphore_mobile_fn_method_mobilehost_allow_private_media_for_tests")
    // UniFFI's RustCallStatus: a code byte and a RustBuffer, zeroed.
    val status = Memory(64).apply { clear() }
    // The method takes its own reference to the host, as the generated calls do.
    function.invokeVoid(arrayOf<Any>(uniffiCloneHandle(), status))
    check(status.getByte(0) == 0.toByte()) { "allow_private_media_for_tests failed: ${status.getByte(0)}" }
}
