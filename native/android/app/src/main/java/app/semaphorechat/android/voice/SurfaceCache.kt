// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import java.util.concurrent.ConcurrentHashMap

/**
 * One value per key, made on first use: [LiveKitRoomGateway] keeps one video surface per track, so
 * a report does not hand the UI a new one every time. An entry goes when its track does
 * (unsubscribed or unpublished), not only when the room does, or a long call that sees many
 * cameras come and go holds every track it ever drew.
 */
internal class SurfaceCache<K : Any, V : Any> {
    private val map = ConcurrentHashMap<K, V>()

    val size: Int get() = map.size

    fun getOrPut(key: K, make: () -> V): V = map.getOrPut(key, make)

    fun remove(key: K) {
        map.remove(key)
    }

    fun clear() = map.clear()
}
