// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.util.Log

/** The level of an [AppLog] line, mapped to the native logger's own level by [NativeLib]. */
enum class AppLogLevel { Debug, Info, Warn, Error }

private typealias AppLogSink = (AppLogLevel, String, String) -> Unit

/**
 * The app's own logging: lines go to logcat under their tag as before, and once [NativeLib.init]
 * has loaded the native library, the same lines go to the shared Rust logger (rotating files and,
 * in debug mode, the file's detail) through [sink]. Without a sink (JVM unit tests, before init)
 * only logcat runs; a log line never calls native code.
 */
object AppLog {
    @Volatile
    private var sink: AppLogSink? = null

    /** Installs the native sink (from [NativeLib.init]); null restores logcat only. */
    internal fun installSink(newSink: AppLogSink?) {
        sink = newSink
    }

    fun d(tag: String, message: String) {
        Log.d(tag, message)
        forward(AppLogLevel.Debug, tag, message, null)
    }

    fun i(tag: String, message: String) {
        Log.i(tag, message)
        forward(AppLogLevel.Info, tag, message, null)
    }

    fun w(tag: String, message: String, throwable: Throwable? = null) {
        if (throwable == null) Log.w(tag, message) else Log.w(tag, message, throwable)
        forward(AppLogLevel.Warn, tag, message, throwable)
    }

    fun e(tag: String, message: String, throwable: Throwable? = null) {
        if (throwable == null) Log.e(tag, message) else Log.e(tag, message, throwable)
        forward(AppLogLevel.Error, tag, message, throwable)
    }

    private fun forward(level: AppLogLevel, tag: String, message: String, throwable: Throwable?) {
        val current = sink ?: return
        val text = if (throwable == null) message else message + "\n" + Log.getStackTraceString(throwable)
        // A logger must never take the app down: the logcat line above already ran.
        try {
            current(level, tag, text)
        } catch (_: Throwable) {
        }
    }
}
