// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.graphics.BitmapFactory
import android.os.SystemClock
import android.util.LruCache
import androidx.compose.ui.graphics.asImageBitmap
import app.semaphorechat.android.kit.chat.RemoteKind
import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.kit.chat.RemotePictures
import app.semaphorechat.android.screens.PrivacyModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import uniffi.semaphore.AppearancePatch
import uniffi.semaphore.AppearanceView
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.PendingOff
import uniffi.semaphore.PrivacyView
import uniffi.semaphore.RemoteContentSave
import uniffi.semaphore.pendingOffStep
import uniffi.semaphore.remoteContentAllowed
import uniffi.semaphore.remoteContentSave

/**
 * Pictures from other sites (link-preview pictures, GIFs) and the Privacy switch, as desktop does
 * them (`semaphore-app`'s `root/media.rs`), with core's rules (`remoteContentAllowed`,
 * `remoteContentSave`, `pendingOffStep`).
 *
 * **The one gate.** Kotlin has no HTTP client for other sites: every picture is fetched by the
 * mobile library's `MobileHost.thirdPartyImage`, which refuses with no request while its switch is
 * off. [refresh] sets that switch ([ThirdPartySwitch]) from core's rule after every burst of core
 * events: off while signed out, until the server's settings are read (startup, sign-in, an account
 * switch), when they can't be read, and while a refused "off" waits on this device. Off also drops
 * every picture decoded ([onOff]) and withdraws the loader from the screens ([allowed]).
 *
 * **Saving** (`set`): a server with the setting gets it through core, which shows the move at once;
 * a refused "off" stays off (core's `held_off`), and is kept on the device ([RemoteContentPrefs])
 * so it outlives a restart or a sign-out, and saved again once a session. A server older than the
 * setting: the device's own switch, never sent.
 */
class RemoteContent(
    private val core: RemoteContentCore,
    private val switch: ThirdPartySwitch,
    private val prefs: RemoteContentPrefs,
    private val scope: CoroutineScope,
    /** Core's session: with the server ([serverChanged]), the key of a refused "off". */
    private val session: () -> uniffi.semaphore.SessionState,
    /** Pictures went off: drop every picture decoded so far. */
    private val onOff: () -> Unit = {},
) {
    private val lock = Any()
    private val allowedState = MutableStateFlow(false)
    private val privacyState = MutableStateFlow(PrivacyModel())

    /** A refused "off" kept on the device was saved again this session. */
    private var resent = false

    /** Saves launched and not yet answered: a pending "off" isn't settled against core meanwhile. */
    private val savesInFlight = java.util.concurrent.atomic.AtomicInteger()

    /** The server signed in to, as the app model knows it ([serverChanged]). */
    @Volatile
    private var server: String? = null

    /** `"<server URL> <user id>"` while signed in to a known server, else null. */
    private fun account(): String? = remoteContentAccount(session(), server)

    /** Whether pictures from other sites may be asked for now; the screens get the loader only while true. */
    val allowed: StateFlow<Boolean> = allowedState

    /** Settings > Privacy as drawn. */
    val privacy: StateFlow<PrivacyModel> = privacyState

    init {
        // Off from the start, whatever the library was left at.
        switch.setThirdParty(false)
    }

    /**
     * The server signed in to changed (signed in, or out): part of the account's key, so the gate
     * follows it at once rather than at core's next event.
     */
    fun serverChanged(server: String?) {
        this.server = server
        refresh()
    }

    /** After every burst of core events (and at start): the switch in effect, and the section. */
    fun refresh() = refresh(settle = true)

    /**
     * [settle]: also settle a pending "off" against core's state. Not from [set], which has just
     * marked one that core hasn't been asked to save yet.
     */
    private fun refresh(settle: Boolean): Unit = synchronized(lock) {
        val key = account()
        if (key == null) {
            apply(false)
            privacyState.value = PrivacyModel()
            return
        }
        val view = core.appearance()
        // First, so the gate and the section below see a pending "off" it settled.
        if (settle && view.state is LoadState.Ready) settlePendingOff(key)
        val pending = prefs.pendingOff(key)
        val on = remoteContentAllowed(view, prefs.deviceSwitch, pending)
        // A save launched here and not answered yet is "saving", though core may not have it yet.
        val privacy = core.privacy().let { if (savesInFlight.get() > 0) it.copy(saving = true) else it }
        val section = privacyModel(privacy, prefs.deviceSwitch, pending)
        // Pictures must never be allowed while the section still says off: the section says on
        // before the gate opens, and the gate closes before the section says off. Core's read
        // above is done first too, so the gate's move is all that is left to publish.
        if (on) {
            privacyState.value = section
            apply(true)
        } else {
            apply(false)
            privacyState.value = section
        }
    }

    /** The session ended: off, and the next session's pending "off" is saved again once. */
    fun sessionEnded(): Unit = synchronized(lock) {
        resent = false
        apply(false)
        privacyState.value = PrivacyModel()
    }

    /** The Privacy switch moved. */
    fun set(on: Boolean) {
        val key = account() ?: return
        when (remoteContentSave(core.appearance())) {
            RemoteContentSave.UNKNOWN -> return
            RemoteContentSave.DEVICE -> {
                prefs.deviceSwitch = on
                refresh()
                return
            }
            RemoteContentSave.SERVER -> Unit
        }
        // A refused "off" must outlive this session: kept until a save succeeds or pictures go back on.
        prefs.setPendingOff(key, !on)
        save(key, on)
        // "Off" closes the gate now, not at core's next event.
        refresh(settle = false)
    }

    /** "Try again" on a refused "off". */
    fun retrySave() = set(false)

    /** "Try again" on a failed read. */
    fun retryRead() = core.retryFailed()

    private fun save(key: String, on: Boolean) {
        // Counted before it is launched: until core is asked, its view doesn't say "saving", and a
        // refresh then (the gate closing sends one) would send the same "off" again.
        savesInFlight.incrementAndGet()
        scope.launch {
            try {
                core.updateAppearance(AppearancePatch(mode = null, accent = null, intensity = null, base = null, matchSystem = null, loadRemoteContent = on))
                if (!on) prefs.setPendingOff(key, false)
            } catch (_: CoreException) {
                // Core holds a refused "off" off, and puts a refused "on" back; the section says so.
            } finally {
                savesInFlight.decrementAndGet()
            }
            refresh()
        }
    }

    private fun settlePendingOff(key: String) {
        if (!prefs.pendingOff(key) || savesInFlight.get() > 0) return
        when (pendingOffStep(core.privacy(), resent)) {
            PendingOff.WAIT -> Unit
            PendingOff.DONE -> prefs.setPendingOff(key, false)
            PendingOff.RESEND -> {
                resent = true
                save(key, false)
            }
        }
    }

    private fun apply(on: Boolean) {
        if (allowedState.value == on && switch.thirdParty() == on) return
        switch.setThirdParty(on)
        if (!on) onOff()
        allowedState.value = on
    }
}

/** Settings > Privacy from core's view, the device's switch and a refused "off" kept here (desktop's `refresh_privacy`). */
fun privacyModel(view: PrivacyView, deviceSwitch: Boolean, pendingOff: Boolean): PrivacyModel = when (view.state) {
    LoadState.Loading -> PrivacyModel()
    is LoadState.Failed -> PrivacyModel(failedRead = true)
    LoadState.Ready -> when {
        // A server older than the setting: the switch is this device's own.
        !view.synced -> PrivacyModel(ready = true, on = deviceSwitch, deviceOnly = true, saving = view.saving)
        // A refused "off" kept on the device (maybe from an earlier run): off, held, and offered again.
        pendingOff -> PrivacyModel(ready = true, on = false, saving = view.saving, heldOff = !view.saving)
        else -> PrivacyModel(
            ready = true,
            on = view.loadRemoteContent,
            saving = view.saving,
            heldOff = view.saveFailed && view.heldOff,
            saveFailed = view.saveFailed && !view.heldOff,
        )
    }
}

/** `"<server URL> <user id>"` for a signed-in session on a known server (desktop's `media_account_key`), else null. */
fun remoteContentAccount(session: uniffi.semaphore.SessionState, server: String?): String? {
    val me = (session as? uniffi.semaphore.SessionState.SignedIn)?.me?.id ?: return null
    return server?.let { "$it $me" }
}

/** The kit's kind as the mobile library's. */
fun RemoteKind.ffi(): uniffi.semaphore_mobile.ThirdPartyKind = when (this) {
    RemoteKind.LinkImage -> uniffi.semaphore_mobile.ThirdPartyKind.LINK_IMAGE
    RemoteKind.Gif -> uniffi.semaphore_mobile.ThirdPartyKind.GIF
}

/** [RemoteContentCore] over core. */
class CoreRemoteContent(private val core: uniffi.semaphore.SemaphoreCoreInterface) : RemoteContentCore {
    override fun appearance() = core.appearance()
    override fun privacy() = core.privacy()
    override suspend fun updateAppearance(patch: AppearancePatch) = core.updateAppearance(patch)
    override fun retryFailed() = core.retryFailed()
}

/**
 * [ThirdPartySwitch] over the mobile library's fetcher, and core's own flag (which the GIF
 * service's views read), as desktop's `media_apply_third_party`.
 */
class HostThirdPartySwitch(
    private val host: uniffi.semaphore_mobile.MobileHostInterface,
    private val core: uniffi.semaphore.SemaphoreCoreInterface,
) : ThirdPartySwitch {
    override fun setThirdParty(on: Boolean) {
        host.setThirdParty(on)
        core.setThirdPartyMedia(on)
    }

    override fun thirdParty() = host.thirdParty()
}

/** What [RemoteContent] needs of core. */
interface RemoteContentCore {
    fun appearance(): AppearanceView
    fun privacy(): PrivacyView
    suspend fun updateAppearance(patch: AppearancePatch)
    fun retryFailed()
}

/** The mobile library's switch for its fetcher of pictures from other sites (`MobileHost.setThirdParty`). */
interface ThirdPartySwitch {
    fun setThirdParty(on: Boolean)
    fun thirdParty(): Boolean
}

/** What the Privacy setting keeps on the device. */
interface RemoteContentPrefs {
    /** The switch for a server older than the setting (desktop's `third_party_media`). On until the user turns it off, as the web treats a server without the setting. */
    var deviceSwitch: Boolean
    /** A refused "off" for this account waits to be saved (desktop's `remote_off_pending`). */
    fun pendingOff(key: String): Boolean
    fun setPendingOff(key: String, pending: Boolean)
}

/** [RemoteContentPrefs] in SharedPreferences. */
class PrefsRemoteContent(private val prefs: android.content.SharedPreferences) : RemoteContentPrefs {
    override var deviceSwitch: Boolean
        get() = prefs.getBoolean(DEVICE, true)
        set(value) {
            prefs.edit().putBoolean(DEVICE, value).commit()
        }

    override fun pendingOff(key: String) = key in prefs.getStringSet(PENDING, emptySet()).orEmpty()

    override fun setPendingOff(key: String, pending: Boolean) {
        val now = prefs.getStringSet(PENDING, emptySet()).orEmpty().toMutableSet()
        if (if (pending) now.add(key) else now.remove(key)) {
            // commit, not apply: a refused "off" must be on disk before the process can die.
            prefs.edit().putStringSet(PENDING, now).commit()
        }
    }

    companion object {
        const val FILE = "remote-content"
        private const val DEVICE = "third_party_media"
        private const val PENDING = "remote_off_pending"
    }
}

/**
 * The link cards' and GIFs' pictures, through the mobile library's gate ([fetch]: its
 * `thirdPartyImage`, which refuses while pictures are off). Decoded pictures are kept in memory,
 * bounded by their bytes (a sixteenth of the heap); nothing is written to disk. A picture too big
 * by desktop's rules, not an image, or refused is [RemotePicture.Failed], remembered for a minute.
 * A GIF or WebP keeps its file to animate from, plus its first frame. At most four fetches and
 * decodes run at once. [clear] (pictures went off, or the session ended) drops everything, and a
 * load still on its way can't land.
 */
class RemotePictureLoader(
    private val fetch: suspend (url: String, kind: RemoteKind) -> ByteArray,
    private val scope: CoroutineScope,
    /** Pixels on the longer side a decoded picture needs at most. */
    private val maxSide: () -> Int,
    private val now: () -> Long = { SystemClock.elapsedRealtime() },
    cacheBytes: Int = defaultCacheBytes(),
) : RemotePictures {
    private val lock = Any()
    private val flows = HashMap<Pair<String, RemoteKind>, MutableStateFlow<RemotePicture>>()
    private val failures = HashMap<Pair<String, RemoteKind>, Long>()
    private val gate = Semaphore(PARALLEL)
    private var generation = 0
    private val decoded = object : LruCache<Pair<String, RemoteKind>, RemotePicture>(cacheBytes) {
        override fun sizeOf(key: Pair<String, RemoteKind>, value: RemotePicture) = cost(value)
        override fun entryRemoved(evicted: Boolean, key: Pair<String, RemoteKind>, old: RemotePicture, new: RemotePicture?) {
            if (evicted) synchronized(lock) { flows.remove(key) }
        }
    }

    override fun picture(url: String, kind: RemoteKind): StateFlow<RemotePicture> {
        val key = url to kind
        synchronized(lock) {
            flows[key]?.let { return it }
            val failedAt = failures[key]
            if (failedAt != null) {
                if (now() - failedAt < FAILED_TTL_MS) return MutableStateFlow(RemotePicture.Failed)
                failures.remove(key)
            }
            val flow = MutableStateFlow<RemotePicture>(RemotePicture.Loading)
            flows[key] = flow
            val started = generation
            scope.launch(Dispatchers.IO) {
                val result = load(key, started)
                // Under the lock, against the generation: a picture that lands after [clear] stays Failed.
                synchronized(lock) { flow.value = if (generation == started) result else RemotePicture.Failed }
            }
            return flow
        }
    }

    private suspend fun load(key: Pair<String, RemoteKind>, started: Int): RemotePicture = gate.withPermit {
        decoded.get(key)?.let { return@withPermit it }
        if (stale(started)) return@withPermit RemotePicture.Failed
        val bytes = try {
            fetch(key.first, key.second)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Throwable) {
            return@withPermit failed(key, started)
        }
        if (stale(started)) return@withPermit RemotePicture.Failed
        try {
            val picture = decode(bytes, key.second) ?: return@withPermit failed(key, started)
            synchronized(lock) {
                // Pictures went off while it decoded: nothing is kept.
                if (generation != started) return@withPermit RemotePicture.Failed
                decoded.put(key, picture)
            }
            picture
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Throwable) {
            failed(key, started)
        }
    }

    private fun decode(bytes: ByteArray, kind: RemoteKind): RemotePicture? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (!imageDecodable(bytes.size, bounds.outWidth, bounds.outHeight, bounds.outMimeType)) return null
        val options = BitmapFactory.Options().apply { inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight, maxSide()) }
        val first = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap() ?: return null
        val animates = bounds.outMimeType == "image/gif" || bounds.outMimeType == "image/webp"
        return if (kind == RemoteKind.Gif && animates) RemotePicture.Animated(bytes, first) else RemotePicture.Still(first)
    }

    private fun stale(started: Int): Boolean = synchronized(lock) { generation != started }

    private fun failed(key: Pair<String, RemoteKind>, started: Int): RemotePicture {
        synchronized(lock) {
            if (generation == started) {
                flows.remove(key)
                failures[key] = now()
            }
        }
        return RemotePicture.Failed
    }

    /** Pictures went off, or the session ended: forget every picture and every failure. */
    fun clear() {
        synchronized(lock) {
            generation++
            flows.values.forEach { it.value = RemotePicture.Failed }
            flows.clear()
            failures.clear()
            decoded.evictAll()
        }
    }

    /** Pictures kept now, for the tests. */
    fun kept(): Int = decoded.size()

    companion object {
        private const val PARALLEL = 4
        private const val FAILED_TTL_MS = 60_000L

        fun cost(picture: RemotePicture): Int = when (picture) {
            is RemotePicture.Still -> picture.image.width * picture.image.height * 4
            is RemotePicture.Animated -> picture.bytes.size + picture.first.width * picture.first.height * 4
            else -> 1
        }

        /** A sixteenth of the heap: the attachments' cache has an eighth. */
        fun defaultCacheBytes(): Int = (Runtime.getRuntime().maxMemory() / 16).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
    }
}
