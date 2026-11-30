// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The UI collects the model's flows on the main thread (#972): CoreStore, AppModel and the
 * stores write them from `Dispatchers.Default` or IO, and a plain `collectAsState()` lets a
 * worker run the frame under the Compose test rule. kit's `collectOnMain` is the one place that
 * calls it (MainThreadTest covers what it does).
 */
class UiThreadRulesTest {
    /** The modules' main sources: Gradle runs a module's tests in its own directory. */
    private val sources = listOf("src/main", "../kit/src/main", "../screens/src/main").map(::File)

    @Test
    fun noComposableCollectsAFlowOffTheMainThread() {
        sources.forEach { assertTrue("$it exists (tests run in native/android/app)", it.isDirectory) }
        val plain = sources.flatMap { root ->
            root.walk().filter { it.extension == "kt" && it.name != "MainThread.kt" }.flatMap { file ->
                file.readLines().mapIndexedNotNull { index, line ->
                    "${file.path}:${index + 1}".takeIf { ".collectAsState(" in line && !line.trimStart().startsWith("//") }
                }
            }
        }
        assertEquals("use collectOnMain() (kit/MainThread.kt), not collectAsState()", emptyList<String>(), plain)
    }
}
