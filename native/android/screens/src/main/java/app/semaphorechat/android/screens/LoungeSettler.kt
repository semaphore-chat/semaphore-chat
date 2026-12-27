// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.layout.WidthRange
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map

/**
 * Runs the Lounge's settle rule as the stack, the window's width and the community's channel list
 * change. It also keeps what settle needs across those changes: the last channel viewed in each
 * community and the channels known to have been removed.
 *
 * At Compact and Wide a bare list root opens its default detail (the last channel viewed, else
 * the first; Friends for the inbox). A removed channel is never settled back, and a channel that
 * was in the list and no longer is leaves the stack so settle can pick another one. A phone never settles,
 * so its stack is unchanged.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class LoungeSettler(
    private val navigator: Navigator,
    private val widthRange: StateFlow<WidthRange>,
    private val channels: (String) -> StateFlow<Load<CommunityChannels>>,
) {
    private val lastViewed = ConcurrentHashMap<String, String>()
    private val removedChannels = ConcurrentHashMap.newKeySet<String>()

    /** Every channel a Ready list has shown. Only [run]'s collector touches it. */
    private val listedChannels = HashSet<String>()

    /** [channelId] went away: never settle it again, and forget it as the community's last viewed. */
    fun channelRemoved(communityId: String, channelId: String) {
        removedChannels += channelId
        if (lastViewed[communityId] == channelId) lastViewed.remove(communityId, channelId)
    }

    /**
     * Observes the stack, width and channel list until cancelled. Recording the top channel and
     * settling run on the same collected value, so a channel opened and left quickly is still
     * remembered as last viewed.
     * It follows [Navigator.revisions], not the stack itself: a channel opened and closed again before
     * this ran once leaves the stack equal to the last one seen, and would never be settled.
     */
    suspend fun run() {
        combine(navigator.revisions, widthRange) { _, range -> navigator.stack.value to range }
            .flatMapLatest { (stack, range) ->
                val id = communityToWatch(stack, range)
                if (id == null) {
                    flowOf(Triple(stack, range, emptyMap<String, Load<CommunityChannels>>()))
                } else {
                    channels(id).map { Triple(stack, range, mapOf(id to it)) }
                }
            }
            .collect { (stack, range, loads) ->
                record(stack)
                val top = stack.lastOrNull()
                loads.values.forEach { load -> if (load is Load.Ready) listedChannels += load.value.ids() }
                // Read with a width the window no longer has: a phone would get a channel nobody
                // opened. The new width settles on its own turn.
                if (widthRange.value != range) return@collect
                // A top channel the list had and no longer has is gone: leave it, then settle can
                // pick the community's default again. One the list never had is only ahead of it (a
                // channel just created opens before the list is read again), so it stays. Phones
                // never close a screen on a list change.
                if (range != WidthRange.Phone && top is Route.Channel && top.channelId in listedChannels) {
                    val load = loads[top.communityId]
                    if (load is Load.Ready && top.channelId !in load.value.ids()) {
                        navigator.closeChannel(top.channelId)
                        return@collect
                    }
                }
                if (frameOf(stack) !is Frame.Lounge) return@collect
                val next = settle(
                    stack,
                    range,
                    SettleDefaults(
                        channels = loads.mapValues { (_, load) -> load.withoutRemoved() },
                        lastViewed = lastViewed.toMap(),
                    ),
                ) ?: return@collect
                // The stack as it was read: another change in between settles on its own turn.
                navigator.pushOver(stack, next)
            }
    }

    private fun record(stack: List<Route>) {
        (stack.lastOrNull() as? Route.Channel)?.let { lastViewed[it.communityId] = it.channelId }
    }

    private fun communityToWatch(stack: List<Route>, range: WidthRange): String? {
        if (range == WidthRange.Phone) return null
        return when (val top = stack.lastOrNull()) {
            is Route.Community -> top.id
            is Route.Channel -> top.communityId
            else -> null
        }
    }

    private fun Load<CommunityChannels>.withoutRemoved(): Load<CommunityChannels> =
        if (this !is Load.Ready || removedChannels.isEmpty()) {
            this
        } else {
            Load.Ready(value.copy(text = value.text.filterNot { it.id in removedChannels }))
        }

    private fun CommunityChannels.ids(): List<String> = text.map { it.id } + voice.map { it.id }
}
