// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelLevel
import app.semaphorechat.android.screens.ChannelLevelModel
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.ChannelNotifyLevelView
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.NotifyLevel
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** Core's level as the screens name it (core's `Muted` is "Nothing"). */
fun channelLevel(level: NotifyLevel): ChannelLevel = when (level) {
    NotifyLevel.ALL -> ChannelLevel.All
    NotifyLevel.MENTIONS -> ChannelLevel.Mentions
    NotifyLevel.MUTED -> ChannelLevel.Nothing
}

/** The screens' level as core's. */
fun notifyLevel(level: ChannelLevel): NotifyLevel = when (level) {
    ChannelLevel.All -> NotifyLevel.ALL
    ChannelLevel.Mentions -> NotifyLevel.MENTIONS
    ChannelLevel.Nothing -> NotifyLevel.MUTED
}

/** The calls the channel sheet makes on core; a fake in the unit tests. */
interface ChannelMenuBackend {
    fun level(channelId: String): ChannelNotifyLevelView
    /** The reader's default level for channels. */
    fun defaultLevel(): NotifyLevel
    suspend fun setLevel(channelId: String, level: NotifyLevel?)
    /** True when something was unread. */
    suspend fun markRead(channelId: String): Boolean
}

/** [ChannelMenuBackend] over core. */
class CoreChannelMenu(private val core: SemaphoreCoreInterface) : ChannelMenuBackend {
    override fun level(channelId: String) = core.channelNotifyLevel(channelId)
    override fun defaultLevel() = core.notificationSettings().settings.defaultLevel
    override suspend fun setLevel(channelId: String, level: NotifyLevel?) = core.setChannelNotifyLevel(channelId, level)
    override suspend fun markRead(channelId: String) = core.markConversationRead(Conversation.Channel(channelId))
}

/** What the sheet's store holds: the level (null while it loads) and the two requests' state. */
data class ChannelMenuState(
    val level: ChannelLevelModel? = null,
    /** The level couldn't be loaded (core's retry, then a refresh, reads it again). */
    val levelLoadFailed: Boolean = false,
    val levelFailed: Boolean = false,
    val markingRead: Boolean = false,
    val markFailed: Boolean = false,
)

/**
 * One channel's sheet: its notification level, read from core and again whenever core says the
 * level or the default changed ([refresh], from [CoreStore]'s collector); changing it (core shows
 * the change at once and puts it back if the server refuses, which this reports); and Mark as read.
 */
class ChannelMenuStore(
    val channelId: String,
    private val backend: ChannelMenuBackend,
    private val scope: CoroutineScope,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(ChannelMenuState())

    val model: StateFlow<ChannelMenuState> = state

    /** Reads the level now (and asks core to load it, the first time). */
    fun read() {
        synchronized(readLock) {
            val view = backend.level(channelId)
            // A failed load is said, not guessed: without a load, core's level is the default's.
            val level = when (view.state) {
                LoadState.Ready -> ChannelLevelModel(view.level?.let(::channelLevel), channelLevel(backend.defaultLevel()))
                else -> null
            }
            state.update { it.copy(level = level, levelLoadFailed = view.state is LoadState.Failed) }
        }
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any { it is ViewKey.ChannelNotifyLevel && it.channelId == channelId }
        if (requested || mine || ViewKey.NotificationSettings in views) read()
    }

    /** Numbers the level changes: only the newest one's refusal is reported. */
    private val changes = AtomicLong()

    /**
     * A level for the channel, or null: follow the default. Picks can overlap; core keeps the
     * newest, and a refusal of an older one (already replaced) says nothing.
     */
    fun setLevel(level: ChannelLevel?) {
        val change = changes.incrementAndGet()
        state.update { it.copy(levelFailed = false) }
        scope.launch {
            try {
                backend.setLevel(channelId, level?.let(::notifyLevel))
            } catch (_: CoreException) {
                if (changes.get() == change) state.update { it.copy(levelFailed = true) }
            }
            read()
        }
    }

    /** Mark as read: [onDone] runs once the server has it; a failure stays to be read. */
    fun markRead(onDone: () -> Unit) {
        if (state.value.markingRead) return
        state.update { it.copy(markingRead = true, markFailed = false) }
        scope.launch {
            val ok = try {
                backend.markRead(channelId)
                true
            } catch (_: CoreException) {
                false
            }
            state.update { it.copy(markingRead = false, markFailed = !ok) }
            if (ok) onDone()
        }
    }

    fun dismissError() = state.update { it.copy(levelFailed = false, markFailed = false) }
}
