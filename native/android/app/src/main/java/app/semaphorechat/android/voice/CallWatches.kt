// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.VoiceView
import uniffi.semaphore.WatchKind
import uniffi.semaphore.WatchedStream

/**
 * The streams the user watches in this call (the web's `watchingCameras` and
 * `watchingScreenShares`, the desktop's `Calls.watched`): by person and kind, so a rejoin's new
 * tracks and a share's audio published after its video are covered. Core receives only these
 * (`set_watched_streams`).
 *
 * The rules are the desktop's (`semaphore-ui` `drop_unpublished`, over the same core view): a new
 * room, or no call, forgets every watch; a stream that goes away between two connected views stops
 * being watched, so the same person sharing again starts at Watch; a rejoin breaks that chain,
 * since a full rejoin lists nobody for a moment and its watches must survive it.
 *
 * A watch is of a stream that is there: a Watch of one the last connected view did not publish is
 * ignored, so starting to publish never downloads without its own Watch. A join (the same room
 * included) is a fresh engine with no watches, so the CONNECTED view after a CONNECTING one sends
 * the whole set again.
 *
 * Not thread-safe: the [app.semaphorechat.android.VoiceStore] touches it on its own dispatcher only.
 */
class CallWatches(
    /** Each change to the set and why (the app logs it under `SemaphoreWatch`). */
    private val log: (String) -> Unit = {},
) {
    private var room: VoiceRoom? = null

    /** What the previous connected view published; null across a rejoin, which breaks the chain. */
    private var published: Set<WatchedStream>? = null
    private val watched = linkedSetOf<WatchedStream>()

    /** What core last got, so an unchanged set is not sent again. */
    private var sent: Set<WatchedStream> = emptySet()

    /** The last view's status: a move into CONNECTING starts a (re)join, whose engine starts empty. */
    private var status: VoiceStatus? = null

    val streams: Set<WatchedStream> get() = watched

    fun watching(identity: String, kind: WatchKind): Boolean = WatchedStream(identity, kind) in watched

    /** Watch ([on]) or Stop watching. A Watch of a stream the last connected view did not publish is ignored. */
    fun set(identity: String, kind: WatchKind, on: Boolean) {
        val stream = WatchedStream(identity, kind)
        if (on && published?.contains(stream) == false) {
            log("ignored watch $stream: not published")
            return
        }
        val changed = if (on) watched.add(stream) else watched.remove(stream)
        if (changed) log("${if (on) "watch" else "stop watching"} $stream: now $watched")
    }

    /** Core's latest view: forgets the watches of a call that ended or changed room, and of streams that went away. */
    fun onView(view: VoiceView) {
        // A (re)join's engine starts with nothing: the CONNECTED view after it sends the set again.
        if (view.status == VoiceStatus.CONNECTING && status != VoiceStatus.CONNECTING) sent = emptySet()
        status = view.status
        val current = view.room.takeIf { view.status != VoiceStatus.DISCONNECTED }
        if (current == null || current != room) {
            if (watched.isNotEmpty()) log("cleared $watched: room $room -> $current, status ${view.status}")
            room = current
            watched.clear()
            published = null
        }
        if (current == null) return
        if (view.status == VoiceStatus.CONNECTED) {
            val now = published(view)
            published?.let { before ->
                val gone = watched.filter { it in before && it !in now }
                if (gone.isNotEmpty()) {
                    watched.removeAll(gone.toSet())
                    log("dropped $gone: unpublished (before $before, now $now)")
                }
            }
            published = now
        } else {
            published = null
        }
    }

    /** The set for core if it changed since core last got it, else null (and nothing while a join connects). */
    fun toSend(): List<WatchedStream>? {
        if (status == VoiceStatus.CONNECTING) return null
        if (watched == sent) return null
        sent = watched.toSet()
        log("sent $sent")
        return watched.toList()
    }

    private fun published(view: VoiceView): Set<WatchedStream> = buildSet {
        for (person in view.participants) {
            if (person.camera != null) add(WatchedStream(person.identity, WatchKind.CAMERA))
            if (person.screenShare != null) add(WatchedStream(person.identity, WatchKind.SCREEN))
        }
    }
}
