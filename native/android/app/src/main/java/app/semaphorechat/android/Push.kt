// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.NotificationManager
import android.content.Context
import android.content.SharedPreferences
import java.net.URI
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.CoreException
import uniffi.semaphore.CallCancelReason
import uniffi.semaphore.PushPayload
import uniffi.semaphore.PushedCallCancel
import uniffi.semaphore.PushedCallRing
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SessionState
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.parsePush

/**
 * What delivers notifications, from the state of the app and the device. [Push] once a
 * UnifiedPush distributor is registered and the server has accepted its subscription; [Socket]
 * (ConnectionService) otherwise; [Off] when there would be nothing to show a notification with.
 */
enum class PushMode {
    Push,
    Socket,
    Off;

    companion object {
        /**
         * Pure: the app's foreground, every time. A push registration only counts when there is
         * a saved distributor that is still installed (the connector's registration was made for
         * it) and the server accepted the subscription. Anything else keeps the socket service:
         * without it there would be a stretch with no delivery at all.
         */
        fun decide(
            signedIn: Boolean,
            notificationsAllowed: Boolean,
            savedDistributorInstalled: Boolean,
            anyDistributorInstalled: Boolean,
            registrationAccepted: Boolean,
            pushEnabled: Boolean,
            phoneOff: Boolean = false,
        ): PushMode = when {
            !signedIn || !notificationsAllowed || phoneOff -> Off
            // The server has no VAPID key, or nothing on the phone can receive a push: the
            // socket service is the only delivery.
            !pushEnabled || !anyDistributorInstalled -> Socket
            // No distributor was ever chosen, or the chosen one was uninstalled: register first.
            !savedDistributorInstalled -> Socket
            registrationAccepted -> Push
            else -> Socket
        }
    }
}

/** The endpoint a distributor handed us: the URL its push service posts to, and the keys. */
data class PushEndpointKeys(val url: String, val pubKey: String, val auth: String)

/** A subscription the server may still hold for an endpoint this app no longer uses. */
data class PushStale(val server: String, val endpoint: String)

/** Who the accepted subscription belongs to: the server origin and the signed-in user. */
data class PushOwner(val server: String, val userId: String)

/** Whether two addresses name one server. */
private fun sameServer(one: String, other: String): Boolean = one.trimEnd('/') == other.trimEnd('/')

/**
 * What survives a process death for push: the subscription the server accepted (endpoint, its
 * Web Push keys, and the origin and user it belongs to), an endpoint whose subscription has not
 * been made yet, and the user's sound setting, which the push payload itself cannot carry.
 */
interface PushStore {
    /** The endpoint the server accepted, or null. */
    var endpoint: String?

    /** The server origin [endpoint] was registered with. */
    var endpointServer: String?

    /** The accepted endpoint's `p256dh`, kept so a later register can post it again. */
    var endpointPubKey: String?

    /** The accepted endpoint's `auth`, kept so a later register can post it again. */
    var endpointAuth: String?

    /** The user [endpoint] belongs to, or null while there is no signed-in session. */
    var owner: PushOwner?

    /**
     * "Notifications on this phone" is switched off: no push subscription, no background
     * connection, nothing shown off screen. This phone's own, never the account's
     * `desktopEnabled`; a sign-out puts it back on.
     */
    var phoneOff: Boolean

    /** A distributor endpoint not subscribed yet (a cold process's, or one whose request failed). */
    var pending: PushEndpointKeys?

    /** The server the distributor's registration was made for when [pending] arrived. */
    var pendingServer: String?

    /** The server the distributor's registration was last made for, with its VAPID key. */
    var registeredFor: String?

    /** [registeredFor]; from before it was stored, the server of the accepted endpoint. */
    fun registrationServer(): String? = registeredFor ?: endpointServer

    /** Core's `notification_settings().play_sound`, cached for a push that finds no session. */
    var playSound: Boolean

    /**
     * Endpoints retired (a switch of distributor, "Register again") whose server subscription has
     * not been removed yet: a register and a subscribe on its server each try again. [clear] keeps
     * them, so a failed unsubscribe is never forgotten.
     */
    var stale: List<PushStale>

    /** Whether the server at [server] accepted the stored endpoint's subscription. */
    fun acceptedFor(server: String): Boolean =
        endpoint != null && endpointServer?.let { sameServer(it, server) } == true

    /** Whether no other server's record has a signed-in owner: what the phone has once may go. */
    val lastSignedIn: Boolean get() = true

    /** Forgets the subscription, any pending endpoint and its owner; the sound setting stays. */
    fun clear()
}

/**
 * [PushStore] in SharedPreferences, so the connector's service sees it before a session exists. A
 * record per registration ([instance]): the legacy server's is under the keys it has always had,
 * another's under its own prefix. "Notifications on this phone" and the retired endpoints (each
 * names its server) are the phone's.
 */
class PrefsPushStore(context: Context, private val instance: String = INSTANCE_DEFAULT) : PushStore {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    override var endpoint: String?
        get() = synchronized(lock) { prefs.getString(key(ENDPOINT), null) }
        set(value) = synchronized(lock) {
            prefs.edit().putString(key(ENDPOINT), value).apply()
        }

    override var endpointServer: String?
        get() = synchronized(lock) { prefs.getString(key(ENDPOINT_SERVER), null) }
        set(value) = synchronized(lock) {
            prefs.edit().putString(key(ENDPOINT_SERVER), value).apply()
        }

    override var endpointPubKey: String?
        get() = synchronized(lock) { prefs.getString(key(ENDPOINT_PUB_KEY), null) }
        set(value) = synchronized(lock) {
            prefs.edit().putString(key(ENDPOINT_PUB_KEY), value).apply()
        }

    override var endpointAuth: String?
        get() = synchronized(lock) { prefs.getString(key(ENDPOINT_AUTH), null) }
        set(value) = synchronized(lock) {
            prefs.edit().putString(key(ENDPOINT_AUTH), value).apply()
        }

    override var pendingServer: String?
        get() = synchronized(lock) { prefs.getString(key(PENDING_SERVER), null) }
        set(value) = synchronized(lock) {
            prefs.edit().putString(key(PENDING_SERVER), value).apply()
        }

    override var registeredFor: String?
        get() = synchronized(lock) { prefs.getString(key(REGISTERED_FOR), null) }
        set(value) = synchronized(lock) {
            prefs.edit().putString(key(REGISTERED_FOR), value).apply()
        }

    override var owner: PushOwner?
        get() = synchronized(lock) {
            val server = prefs.getString(key(OWNER_SERVER), null) ?: return null
            val userId = prefs.getString(key(OWNER_USER), null) ?: return null
            PushOwner(server, userId)
        }
        set(value) = synchronized(lock) {
            prefs.edit().apply {
                if (value == null) {
                    remove(key(OWNER_SERVER))
                    remove(key(OWNER_USER))
                } else {
                    putString(key(OWNER_SERVER), value.server)
                    putString(key(OWNER_USER), value.userId)
                }
            }.apply()
        }

    override var pending: PushEndpointKeys?
        get() = synchronized(lock) {
            val url = prefs.getString(key(PENDING_URL), null) ?: return null
            val pubKey = prefs.getString(key(PENDING_PUB_KEY), null) ?: return null
            val auth = prefs.getString(key(PENDING_AUTH), null) ?: return null
            PushEndpointKeys(url, pubKey, auth)
        }
        set(value) = synchronized(lock) {
            prefs.edit().apply {
                if (value == null) {
                    remove(key(PENDING_URL))
                    remove(key(PENDING_PUB_KEY))
                    remove(key(PENDING_AUTH))
                } else {
                    putString(key(PENDING_URL), value.url)
                    putString(key(PENDING_PUB_KEY), value.pubKey)
                    putString(key(PENDING_AUTH), value.auth)
                }
            }.apply()
        }

    override var playSound: Boolean
        get() = synchronized(lock) { prefs.getBoolean(key(PLAY_SOUND), true) }
        set(value) = synchronized(lock) {
            if (prefs.getBoolean(key(PLAY_SOUND), true) != value) {
                prefs.edit().putBoolean(key(PLAY_SOUND), value).apply()
            }
        }

    override var phoneOff: Boolean
        get() = synchronized(lock) { prefs.getBoolean(PHONE_OFF, false) }
        set(value) = synchronized(lock) {
            prefs.edit().putBoolean(PHONE_OFF, value).apply()
        }

    override var stale: List<PushStale>
        get() = synchronized(lock) {
            prefs.getStringSet(STALE, emptySet()).orEmpty().mapNotNull { entry ->
                val server = entry.substringBefore('\n', "")
                val endpoint = entry.substringAfter('\n', "")
                if (server.isEmpty() || endpoint.isEmpty()) null else PushStale(server, endpoint)
            }.sortedBy { it.endpoint }
        }
        set(value) = synchronized(lock) {
            prefs.edit().putStringSet(STALE, value.map { "${it.server}\n${it.endpoint}" }.toSet()).apply()
        }

    private fun key(name: String) = if (instance == INSTANCE_DEFAULT) name else "$instance/$name"

    override val lastSignedIn: Boolean
        get() = synchronized(lock) {
            prefs.all.keys.none { (it == OWNER_USER || it.endsWith("/$OWNER_USER")) && it != key(OWNER_USER) }
        }

    override fun clear(): Unit = synchronized(lock) {
        prefs.edit()
            .remove(key(ENDPOINT))
            .remove(key(ENDPOINT_SERVER))
            .remove(key(ENDPOINT_PUB_KEY))
            .remove(key(ENDPOINT_AUTH))
            .remove(key(OWNER_SERVER))
            .remove(key(OWNER_USER))
            .remove(key(PENDING_URL))
            .remove(key(PENDING_PUB_KEY))
            .remove(key(PENDING_AUTH))
            .remove(key(PENDING_SERVER))
            .remove(key(REGISTERED_FOR))
            .apply()
    }

    companion object {
        const val PREFS = "push"
        private const val ENDPOINT = "endpoint"
        private const val ENDPOINT_SERVER = "endpoint_server"
        private const val ENDPOINT_PUB_KEY = "endpoint_pub_key"
        private const val ENDPOINT_AUTH = "endpoint_auth"
        private const val OWNER_SERVER = "owner_server"
        private const val OWNER_USER = "owner_user"
        private const val PENDING_URL = "pending_endpoint"
        private const val PENDING_PUB_KEY = "pending_pub_key"
        private const val PENDING_AUTH = "pending_auth"
        private const val PENDING_SERVER = "pending_server"
        private const val REGISTERED_FOR = "registered_for"
        private const val PLAY_SOUND = "play_sound"
        const val PHONE_OFF = "phone_notifications_off"
        private const val STALE = "stale_endpoints"

        /** One write order for every PrefsPushStore in this process. */
        private val lock = Any()
    }
}

/**
 * The device's UnifiedPush distributors, behind an interface so [PushRegistrar] is a JVM test.
 * The production implementation is the connector's own [UnifiedPush].
 */
interface PushDistributor {
    /** The package names of every installed distributor. */
    fun installed(): List<String>

    /** The distributor the user chose, if it is still installed. */
    fun saved(): String?

    fun save(distributor: String)

    /** Requests a registration for [vapid]; the endpoint arrives at [SemaphorePushService]. */
    fun register(vapid: String, message: String)

    /** Forgets this app's registration with the saved distributor. */
    fun unregister()

    /** Forgets the saved distributor, so the next start may choose another one. */
    fun removeSaved()
}

/** [PushDistributor] over the UnifiedPush Android connector. */
class UnifiedPushDistributor(context: Context, private val instance: String = INSTANCE_DEFAULT) : PushDistributor {
    private val app = context.applicationContext

    override fun installed(): List<String> = runCatching { UnifiedPush.getDistributors(app) }.getOrDefault(emptyList())
    override fun saved(): String? = UnifiedPush.getSavedDistributor(app)
    override fun save(distributor: String) = UnifiedPush.saveDistributor(app, distributor)
    override fun register(vapid: String, message: String) =
        UnifiedPush.register(app, instance, message, vapid)

    override fun unregister() = UnifiedPush.unregister(app, instance)

    override fun removeSaved() = UnifiedPush.removeDistributor(app)
}

/** The core calls push registration makes, behind an interface so a JVM test can hold one open. */
interface PushCore {
    suspend fun vapidKey(): String?
    suspend fun subscribe(endpoint: PushEndpointKeys, userAgent: String)
    suspend fun unsubscribe(endpoint: String)
}

/** [PushCore] over the generated [SemaphoreCore] bindings. */
class SemaphorePushCore(private val core: SemaphoreCore) : PushCore {
    override suspend fun vapidKey(): String? = core.pushVapidKey()

    override suspend fun subscribe(endpoint: PushEndpointKeys, userAgent: String) =
        core.pushSubscribe(endpoint.url, endpoint.pubKey, endpoint.auth, userAgent)

    override suspend fun unsubscribe(endpoint: String) = core.pushUnsubscribe(endpoint)
}

/** The distributor a start may save on its own: only when the device has exactly one. */
internal fun distributorToSave(installed: List<String>): String? = installed.singleOrNull()

/** Whether the chosen distributor is still the one to register with after it refused for [reason]. */
private fun keepsDistributor(reason: FailedReason): Boolean = when (reason) {
    // Temporary: the same app can succeed on a later try.
    FailedReason.NETWORK, FailedReason.INTERNAL_ERROR -> true
    // The person has something to do in that app (sign in, say); a later try then works.
    FailedReason.ACTION_REQUIRED -> true
    // We always send the server's key, so this app can't take our request: choose again.
    FailedReason.VAPID_REQUIRED -> false
}

/**
 * Registers a distributor and tells the server about the endpoint it hands back. Pure Kotlin over
 * [PushStore], [PushDistributor] and [PushCore], so the JVM test runs it over the fake server.
 * Endpoints are logged by host only: the path is the topic, and it is a secret.
 */
class PushRegistrar(
    private val store: PushStore,
    private val distributors: PushDistributor,
    private val userAgent: String,
    /** The server accepted the subscription: the socket service can stop now. */
    private val onAccepted: () -> Unit = {},
    private val log: (String) -> Unit = {},
) {
    /**
     * Idempotent, and run on every foreground: refreshes the connector's registration (a
     * distributor uninstalled since last time is noticed), then posts the accepted endpoint again
     * (the server may have forgotten it: a cleanup, another device's sign-out, or a changed user)
     * and subscribes the pending endpoint, if any. A server with no VAPID key has push disabled,
     * and registering would throw. True when the server took the accepted endpoint again.
     */
    suspend fun register(core: PushCore, server: String): Boolean = lock.withLock {
        val vapid = try {
            core.vapidKey()
        } catch (failed: Exception) {
            log("no VAPID key: ${failed.javaClass.simpleName}")
            null
        } ?: return@withLock false
        // Switched off while the key was fetched: [mute] follows.
        if (store.phoneOff) return@withLock false
        renewFor(server)
        flushStale(core, server, keep = store.endpoint)
        if (distributors.saved() == null) {
            val installed = distributors.installed()
            val distributor = distributorToSave(installed)
            if (distributor == null) {
                log(if (installed.isEmpty()) "no distributor to register with" else "several distributors installed")
                return@withLock false
            }
            distributors.save(distributor)
            log("using distributor $distributor")
            runCatching { AppLog.d(TAG, "push distributor selected package=$distributor") }
        }
        // Before the call: the endpoint it brings belongs to this server.
        store.registeredFor = server
        try {
            distributors.register(vapid, MESSAGE_FOR_DISTRIBUTOR)
        } catch (failed: RuntimeException) {
            // The connector refuses a VAPID key that is not an 87-character base64url P-256 point.
            log("registration failed: ${failed.javaClass.simpleName}")
            return@withLock false
        }
        val confirmed = repostAccepted(core)
        subscribePending(core, server)
        confirmed
    }

    /**
     * A distributor's new endpoint. With a signed-in [core] it is subscribed now; without one
     * (a cold process) it stays pending until the next start. [madeFor] is the server the
     * registration was made for when the endpoint arrived, read before waiting for the lock.
     */
    suspend fun onEndpoint(
        endpoint: PushEndpointKeys,
        core: PushCore?,
        server: String?,
        madeFor: String? = store.registrationServer(),
    ) = lock.withLock {
        store.pending = endpoint
        store.pendingServer = madeFor
        if (core != null && server != null) subscribePending(core, server)
    }

    /**
     * This phone's notifications are off: the server at [server] is told to forget this phone's
     * subscription. The distributor's registration stays, so turning them on again asks nothing:
     * the endpoint waits as pending and [register] subscribes it. A request that fails stays in
     * [PushStore.stale], and every later run tries it again.
     */
    suspend fun mute(core: PushCore, server: String) = lock.withLock {
        // Turned on again while this waited.
        if (!store.phoneOff) return@withLock
        val endpoint = store.endpoint
        if (endpoint != null) {
            val pubKey = store.endpointPubKey
            val auth = store.endpointAuth
            // Only this server's endpoint waits to be subscribed here again.
            if (store.pending == null && store.acceptedFor(server) && pubKey != null && auth != null) {
                store.pending = PushEndpointKeys(endpoint, pubKey, auth)
                store.pendingServer = server
            }
            retireAccepted()
            runCatching { AppLog.d(TAG, "push endpoint unregistered reason=notifications_off") }
        }
        flushStale(core, server, keep = null)
    }

    /**
     * Moves the accepted endpoint to [PushStore.stale], to be unsubscribed at the server it was
     * registered with. One with no server recorded is only forgotten here.
     */
    private fun retireAccepted() {
        // The registration is still that server's once the endpoint is gone.
        if (store.registeredFor == null) store.registeredFor = store.endpointServer
        retire(store.endpoint, store.endpointServer)
        clearAccepted()
    }

    private fun retire(endpoint: String?, server: String?) {
        if (endpoint != null && server != null) {
            store.stale = (store.stale + PushStale(server, endpoint)).distinct().takeLast(MAX_STALE)
        }
    }

    /**
     * Unless the distributor's registration and the accepted endpoint are [server]'s: what they
     * brought is retired, and the registration is dropped, so that the endpoint [server] gets is a
     * new one.
     */
    private fun renewFor(server: String) {
        val madeFor = store.registrationServer()
        if (madeFor != null && sameServer(madeFor, server) &&
            (store.endpoint == null || store.acceptedFor(server))
        ) {
            return
        }
        retireAccepted()
        retire(store.pending?.url, store.pendingServer)
        store.pending = null
        store.pendingServer = null
        store.registeredFor = null
        val distributor = distributors.saved() ?: return
        try {
            distributors.unregister()
        } catch (failed: RuntimeException) {
            log("unregister failed: ${failed.javaClass.simpleName}")
        }
        // Unregistering may forget the choice.
        if (distributors.saved() == null) distributors.save(distributor)
        log("renewing the registration")
    }

    /**
     * A real session ended: nothing may be delivered for it, so the registration and the
     * subscription's keys go too. Waits for an in-flight subscribe, so it cannot store an
     * endpoint afterwards.
     */
    suspend fun sessionEnded() = lock.withLock {
        try {
            distributors.unregister()
        } catch (failed: RuntimeException) {
            log("unregister failed: ${failed.javaClass.simpleName}")
        }
        store.clear()
        if (store.lastSignedIn) store.phoneOff = false
        log("session ended: push cleared")
        runCatching { AppLog.d(TAG, "push endpoint unregistered reason=session_ended") }
    }

    /**
     * "Register again" or a switch of distributor: the accepted endpoint is retired. It moves to
     * [PushStore.stale] and its server is told to forget it now (with [core], if that is the server
     * signed in to); otherwise it stays there for a later register or subscribe on its server. The next registration then subscribes
     * an endpoint as if it were new; the same URL coming back is simply accepted again.
     */
    suspend fun retire(core: PushCore?, server: String?) = lock.withLock {
        retireAccepted()
        log("retired the accepted endpoint")
        runCatching { AppLog.d(TAG, "push endpoint changed reason=retired") }
        if (core != null && server != null) flushStale(core, server, keep = null)
    }

    /**
     * Tells the server at [server] to forget each retired endpoint on it; [keep], the endpoint the
     * server just accepted again, is no longer stale. One on another server waits for a session
     * there.
     */
    private suspend fun flushStale(core: PushCore, server: String, keep: String?) {
        val before = store.stale
        if (before.isEmpty()) return
        store.stale = before.filter { stale ->
            when {
                !sameServer(stale.server, server) -> true
                stale.endpoint == keep -> false
                else -> !tryUnsubscribe(core, stale.endpoint)
            }
        }
    }

    private suspend fun tryUnsubscribe(core: PushCore, endpoint: String): Boolean = try {
        core.unsubscribe(endpoint)
        log("unsubscribed a retired endpoint at ${endpointHost(endpoint)}")
        true
    } catch (failed: Exception) {
        log("unsubscribe failed at ${endpointHost(endpoint)}: ${failed.javaClass.simpleName}")
        false
    }

    /** The distributor unregistered this app: the socket is the fallback at the next foreground. */
    suspend fun unregistered() = lock.withLock {
        store.clear()
        log("distributor unregistered")
        runCatching { AppLog.d(TAG, "push endpoint unregistered distributor=${runCatching { distributors.saved() }.getOrNull() ?: "none"}") }
    }

    /**
     * The distributor refused: keep nothing that would claim push still works. The choice of
     * distributor stays unless [keepsDistributor] says this [reason] ends it.
     */
    suspend fun registrationFailed(reason: FailedReason) = lock.withLock {
        store.clear()
        try {
            // The distributor is every server's: one's refusal leaves it for the others.
            if (!keepsDistributor(reason) && store.lastSignedIn) distributors.removeSaved()
        } catch (failed: RuntimeException) {
            log("removing the distributor failed: ${failed.javaClass.simpleName}")
        }
        log("registration failed: ${reason.name}")
        runCatching { AppLog.d(TAG, "push endpoint unregistered reason=${reason.name.lowercase()}") }
    }

    /**
     * Posts the accepted endpoint again. The server forgets subscriptions (its cleanup, a
     * sign-out elsewhere, revoking one), and its upsert re-assigns the user, so a subscription
     * made before another account signed in stops delivering to this one. A 4xx means this
     * endpoint is not acceptable (gone, or not this session's), and the app falls back to the
     * socket; anything else (a network error, a 5xx) leaves it for the next foreground.
     */
    private suspend fun repostAccepted(core: PushCore): Boolean {
        val endpoint = store.endpoint ?: return false
        val pubKey = store.endpointPubKey ?: return false
        val auth = store.endpointAuth ?: return false
        try {
            core.subscribe(PushEndpointKeys(endpoint, pubKey, auth), userAgent)
            log("re-subscribed at ${endpointHost(endpoint)}")
            return true
        } catch (failed: Exception) {
            val status = httpStatus(failed)
            if (status != null && status in 400..499) {
                clearAccepted()
                log("server refused the subscription at ${endpointHost(endpoint)}: ${failed.javaClass.simpleName}")
            } else {
                log("re-subscribe failed at ${endpointHost(endpoint)}: ${failed.javaClass.simpleName}")
            }
        }
        return false
    }

    private fun clearAccepted() {
        store.endpoint = null
        store.endpointServer = null
        store.endpointPubKey = null
        store.endpointAuth = null
    }

    private suspend fun subscribePending(core: PushCore, server: String) {
        val pending = store.pending ?: return
        if (store.phoneOff) return
        // Only an endpoint of a registration made for this server, and never one retired from
        // another.
        val madeFor = store.pendingServer
        val registration = store.registrationServer()
        if (madeFor == null || !sameServer(madeFor, server) ||
            registration == null || !sameServer(registration, server) ||
            store.stale.any { it.endpoint == pending.url && !sameServer(it.server, server) }
        ) {
            return
        }
        try {
            core.subscribe(pending, userAgent)
        } catch (failed: Exception) {
            log("subscribe failed at ${endpointHost(pending.url)}: ${failed.javaClass.simpleName}")
            return
        }
        val previous = store.endpoint
        val previousServer = store.endpointServer
        store.pending = null
        store.pendingServer = null
        store.endpoint = pending.url
        store.endpointServer = server
        store.endpointPubKey = pending.pubKey
        store.endpointAuth = pending.auth
        log("subscribed at ${endpointHost(pending.url)}")
        runCatching { AppLog.d(TAG, "push endpoint registered distributor=${runCatching { distributors.saved() }.getOrNull() ?: "none"}") }
        onAccepted()
        flushStale(core, server, keep = pending.url)
        // The old endpoint is another topic on the same server; one on another server cannot be
        // reached from this session and is left to expire (the server drops it at its next send).
        if (previous != null && previous != pending.url &&
            previousServer?.trimEnd('/') == server.trimEnd('/')
        ) {
            try {
                core.unsubscribe(previous)
                log("unsubscribed the previous endpoint at ${endpointHost(previous)}")
            } catch (failed: Exception) {
                log("previous unsubscribe failed at ${endpointHost(previous)}: ${failed.javaClass.simpleName}")
            }
        }
    }

    companion object {
        private const val TAG = "SemaphorePush"

        /** Shown by the distributor's UI to identify this registration. */
        const val MESSAGE_FOR_DISTRIBUTOR = "Semaphore Chat"

        /** The most retired endpoints kept; older ones are left to the server's own cleanup. */
        const val MAX_STALE = 8

        /** One registration per process, so a foreground and a cold endpoint cannot race. */
        private val lock = Mutex()
    }
}

/**
 * Applies [PushMode] at each foreground, runs [PushRegistrar], and hands the connector's events
 * on. Only from a visible activity, or from the connector's own service: never starts a
 * foreground service from the background.
 */
object PushController {
    private const val TAG = "SemaphorePush"

    /** One evaluation at a time; a foreground and a new endpoint can arrive together. */
    private val lock = Mutex()

    /**
     * Runs the decision now, for every server: the socket service starts at once when push is not
     * already accepted, then the VAPID key and the distributors are read and the mode is applied.
     */
    fun refresh(context: Context) = refresh(context, mayRegister = true)

    private fun refresh(context: Context, mayRegister: Boolean) =
        SemaphoreHost.servers().forEach { refresh(context, it, mayRegister) }

    private fun refresh(context: Context, session: ServerSession, mayRegister: Boolean) {
        val core = session.host.core()
        val state = core.session()
        val instance = session.pushInstance ?: return
        if (state !is SessionState.SignedIn || !notificationsAllowed(context)) {
            ConnectionDemand.release(context, instance)
            return
        }
        val server = session.model.server ?: return
        val store = PrefsPushStore(context, instance)
        // A push delivered after this is for this session, not the one before it.
        store.owner = PushOwner(server, state.me.id)
        if (store.phoneOff) {
            ConnectionDemand.release(context, instance)
        } else if (!store.acceptedFor(server)) {
            ConnectionDemand.need(context, instance, server)
        }
        session.scope.launch {
            lock.withLock { evaluate(context, session, server, instance, mayRegister = mayRegister) }
        }
    }

    /**
     * [session]'s server is reachable again: while the background connection stands in for its
     * push, the decision runs once more, so a registration that failed doesn't wait for the app to
     * be opened. It starts no service: this can run in the background.
     */
    suspend fun reconnected(context: Context, session: ServerSession) = lock.withLock {
        // Under the lock: a decision still running may be the one that needs the connection.
        val instance = session.pushInstance ?: return@withLock
        val server = session.model.server ?: return@withLock
        if (ConnectionDemand.needed(instance)) evaluate(context, session, server, instance, mayStart = false)
    }

    /**
     * The switch on this phone. Off takes its push and background connection away at once and on
     * brings them back; nothing is saved on the server, so it works offline.
     */
    fun setPhoneNotifications(context: Context, on: Boolean) {
        PrefsPushStore(context).phoneOff = !on
        SemaphoreHost.servers().forEach { it.host.core().setDeviceNotifications(on) }
        AppLog.i(TAG, "notifications on this phone ${if (on) "on" else "off"}")
        refresh(context)
    }

    /**
     * The distributor's endpoint: kept for the next start when there is no session yet. One for a
     * registration no listed server has is dropped.
     */
    fun onEndpoint(context: Context, endpoint: PushEndpointKeys, instance: String = INSTANCE_DEFAULT) {
        val ref = Servers.byInstance(context, instance)
        if (ref == null && instance != INSTANCE_DEFAULT) {
            AppLog.i(TAG, "dropped an endpoint: no such server")
            return
        }
        val store = PrefsPushStore(context, instance)
        // Read now: a registration for another server may be made before the work below runs.
        val madeFor = store.registrationServer()
        store.pending = endpoint
        store.pendingServer = madeFor
        val distributor = runCatching { UnifiedPushDistributor(context).saved() }.getOrNull()
        AppLog.d(TAG, "push endpoint changed distributor=${distributor ?: "none"}")
        val session = SemaphoreHost.server(ref?.id) ?: return
        val state = session.host.core().session()
        if (state !is SessionState.SignedIn) return
        val server = session.model.server ?: return
        store.owner = PushOwner(server, state.me.id)
        session.scope.launch {
            lock.withLock {
                registrar(context, instance)
                    .onEndpoint(endpoint, SemaphorePushCore(session.host.core()), server, madeFor)
            }
        }
    }

    /**
     * The distributor refuses this app: the socket is the fallback. In the foreground the mode is
     * applied again now, which starts [ConnectionService]; from the background it waits for the
     * next foreground, since a foreground service cannot be started there. Nothing is registered
     * from here: the answer to that would come straight back, in a loop. The next try is the
     * connection coming up, or the app being opened.
     */
    fun registrationFailed(context: Context, reason: FailedReason, instance: String = INSTANCE_DEFAULT) =
        refused(context, instance, mayRegister = false) { registrationFailed(reason) }

    /** The distributor unregistered this app (or was uninstalled): the same fallback as a refusal. */
    fun unregistered(context: Context, instance: String = INSTANCE_DEFAULT) =
        refused(context, instance) { unregistered() }

    private fun refused(
        context: Context,
        instance: String,
        mayRegister: Boolean = true,
        forget: suspend PushRegistrar.() -> Unit,
    ) {
        val session = sessionOf(context, instance)
        val work: suspend () -> Unit = {
            registrar(context, instance).forget()
            refreshAfterRefusal(SemaphoreHost.inForeground) { refresh(context, mayRegister) }
        }
        if (session != null) session.scope.launch { work() } else runBlocking { work() }
    }

    /** The session of [instance]'s server ended: forget its owner, registration and subscription. */
    fun sessionEnded(context: Context, instance: String = INSTANCE_DEFAULT) {
        // At once, so a push arriving while the rest runs cannot post for the ended session.
        PrefsPushStore(context, instance).owner = null
        val session = sessionOf(context, instance)
        val work: suspend () -> Unit = { registrar(context, instance).sessionEnded() }
        if (session != null) session.scope.launch { work() } else runBlocking { work() }
    }

    private fun sessionOf(context: Context, instance: String): ServerSession? {
        val ref = Servers.byInstance(context, instance)
        return if (ref == null && instance != INSTANCE_DEFAULT) null else SemaphoreHost.server(ref?.id)
    }

    /**
     * The troubleshooter's "Register again": forgets that the server accepted the endpoint, so the
     * next registration posts it afresh (the distributor hands the endpoint over again on
     * register), and runs the decision now. The socket delivers until the server accepts it.
     */
    fun registerAgain(context: Context) = retireThen(context) {}

    /**
     * Uses [packageName] as the distributor: each old endpoint is retired (its server is told
     * first), the old distributor's registrations go, and registration runs for the new one.
     */
    fun switchDistributor(context: Context, packageName: String) {
        val distributors = UnifiedPushDistributor(context)
        if (runCatching { distributors.saved() }.getOrNull() == packageName) {
            refresh(context)
            return
        }
        AppLog.d(TAG, "push endpoint changed distributor=$packageName")
        retireThen(context) {
            if (runCatching { distributors.saved() }.getOrNull() != null) {
                val instances = SemaphoreHost.servers().mapNotNull { it.pushInstance }.ifEmpty { listOf(INSTANCE_DEFAULT) }
                instances.forEach { runCatching { UnifiedPushDistributor(context, it).unregister() } }
            }
            distributors.save(packageName)
        }
    }

    private fun retireThen(context: Context, then: () -> Unit) {
        val sessions = SemaphoreHost.servers()
        val work: suspend () -> Unit = {
            lock.withLock {
                if (sessions.isEmpty()) registrar(context, INSTANCE_DEFAULT).retire(null, null)
                sessions.forEach { session ->
                    val core = session.host.core().takeIf { it.session() is SessionState.SignedIn }
                    val instance = session.pushInstance ?: return@forEach
                    registrar(context, instance).retire(core?.let(::SemaphorePushCore), session.model.server)
                }
                then()
            }
            refresh(context)
        }
        val first = sessions.firstOrNull()
        if (first != null) first.scope.launch { work() } else runBlocking { work() }
    }

    private suspend fun evaluate(
        context: Context,
        session: ServerSession,
        server: String,
        instance: String,
        mayStart: Boolean = true,
        mayRegister: Boolean = true,
    ) {
        val core = session.host.core()
        if (core.session() !is SessionState.SignedIn || !notificationsAllowed(context)) {
            ConnectionDemand.release(context, instance)
            return
        }
        val push = SemaphorePushCore(core)
        applyDelivery(
            // The same facts the notification screens show: one gatherer, so they cannot disagree.
            gather = { gatherPushFacts(AndroidPushSources(context.applicationContext, activity = null, session = session)) },
            signedIn = { core.session() is SessionState.SignedIn },
            start = { if (mayStart) ConnectionDemand.need(context, instance, server) },
            stop = { ConnectionDemand.release(context, instance) },
            register = { registrar(context, instance).register(push, server) },
            mute = { registrar(context, instance).mute(push, server) },
            // In the background nothing would bring a connection back that was stopped too soon.
            confirmFirst = !mayStart,
            mayRegister = mayRegister,
        )
    }

    private fun registrar(context: Context, instance: String) = PushRegistrar(
        store = PrefsPushStore(context, instance),
        distributors = UnifiedPushDistributor(context, instance),
        userAgent = SemaphoreHost.userAgent(context),
        onAccepted = { ConnectionDemand.release(context, instance) },
        log = { AppLog.i(TAG, it) },
    )

    private fun notificationsAllowed(context: Context): Boolean =
        context.getSystemService(NotificationManager::class.java)?.areNotificationsEnabled() == true
}

/** Runs [retry] each time core's connection comes up; one that comes up during a retry runs it once more. */
internal suspend fun onEachConnect(connection: Flow<ConnectionState>, retry: suspend () -> Unit) =
    connection.distinctUntilChanged().filter { it == ConnectionState.CONNECTED }.conflate().collect { retry() }

/** Applies what [gather] found: the background connection, push registration, or neither. */
internal suspend fun applyDelivery(
    gather: suspend () -> PushFacts,
    signedIn: () -> Boolean,
    start: () -> Unit,
    stop: () -> Unit,
    /** True when the server took the accepted endpoint again. */
    register: suspend () -> Boolean,
    mute: suspend () -> Unit = {},
    /** Keep the background connection until the server has taken the accepted endpoint again. */
    confirmFirst: Boolean = false,
    /** False right after a refused registration: only the background connection is applied. */
    mayRegister: Boolean = true,
) {
    val facts = gather()
    // Reading them waits on the network: a sign-out meanwhile has stopped the connection already.
    if (!signedIn()) {
        stop()
        return
    }
    when (facts.mode) {
        PushMode.Push -> if (confirmFirst) {
            if (mayRegister && register()) stop()
        } else {
            // Accepted already: there is no gap to bridge.
            stop()
            if (mayRegister) register()
        }
        PushMode.Socket -> {
            start()
            // Register while the socket keeps delivery going; acceptance stops the service.
            if (mayRegister && facts.pushEnabled == true && facts.installed.isNotEmpty()) register()
        }
        PushMode.Off -> {
            stop()
            // Also the retry of an unsubscribe that failed: each foreground runs this.
            if (facts.phoneOff) mute()
        }
    }
}

/** A refusal only re-evaluates delivery where a foreground service may be started. */
internal fun refreshAfterRefusal(foreground: Boolean, refresh: () -> Unit) {
    if (foreground) refresh()
}

/** A backend failure's HTTP status, or null when there was no response. */
internal fun httpStatus(error: Throwable): Int? =
    (error as? CoreException.Server)?.status?.toInt()?.takeIf { it != 0 }

/** What a cancel push asks of the session's core; a test stands in for it. */
internal interface CancelCore {
    /** Tells core of the cancel; `false` when it is for an earlier call than the one ringing. */
    fun callCancelled(dmGroupId: String, startedAtMs: ULong?): Boolean

    fun inCall(dmGroupId: String): Boolean
}

/**
 * The connector's PushService: the distributor binds this (never another app) to deliver
 * endpoints, messages and registration outcomes. A message arrives decrypted; posting needs no
 * core and no network, which is the point of push.
 */
class SemaphorePushService : PushService() {
    /** Posts and withdraws as [server]'s: the one the push's registration is for. */
    private fun notifier(server: String?) = AndroidNotifier(this, server = { server })

    /** Whether the app is on screen; a test says otherwise. */
    internal var appOnScreen: () -> Boolean = { SemaphoreHost.readable }

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        val keys = endpoint.pubKeySet
        if (keys == null) {
            AppLog.i(TAG, "an endpoint without Web Push keys: nothing to subscribe")
            return
        }
        PushController.onEndpoint(this, PushEndpointKeys(endpoint.url, keys.pubKey, keys.auth), instance)
    }

    override fun onMessage(message: PushMessage, instance: String) {
        // Which server it is comes from the registration it arrived on, never from the payload.
        // No listed server, or no signed-in session owns it: the server may still post here until
        // its own bookkeeping catches up, but nothing is shown for it. The first registration's
        // server owns it even where the list can't be read.
        val ref = Servers.byInstance(this, instance)
        val store = PrefsPushStore(this, instance)
        if (ref == null && instance != INSTANCE_DEFAULT) {
            AppLog.d(TAG, "push received kind=other")
            AppLog.i(TAG, "dropped a push: no such server")
            return
        }
        if (store.owner == null) {
            AppLog.d(TAG, "push received kind=other")
            AppLog.i(TAG, "dropped a push: no session owner")
            return
        }
        if (!message.decrypted) {
            // The distributor's bytes are not a payload this build can read; never guess.
            AppLog.d(TAG, "push received kind=other")
            AppLog.d(TAG, "push decrypt failed kind=undecrypted")
            AppLog.i(TAG, "dropped an undecrypted push")
            return
        }
        val server = ref?.id
        val notifier = notifier(server)
        when (val payload = parsePush(message.content)) {
            null -> {
                AppLog.d(TAG, "push received kind=other")
                AppLog.i(TAG, "dropped a push payload this build does not understand")
            }
            // Switched off: the server may still hold the subscription (a request that failed).
            is PushPayload.Message -> if (PrefsPushStore(this).phoneOff) {
                AppLog.d(TAG, "push received kind=message dropped=notifications_off")
            } else {
                // The payload has no settings: honour the user's sound-off from the last run that
                // saw core's notification settings. Silence is the same plan AndroidNotifier posts.
                val notification = payload.notification
                AppLog.d(TAG, "push received kind=message id=${notification.id} tag=${notification.tag}")
                val shown = if (store.playSound) notification else notification.copy(sound = null)
                notifier.show(shown)
            }
            is PushPayload.CallRing -> {
                AppLog.d(TAG, "push received kind=ring dm=${payload.ring.dmGroupId}")
                // Switched off, calls ring only while the app is open.
                if (!silenced()) ring(payload.ring, server)
            }
            is PushPayload.CallCancel -> {
                AppLog.d(TAG, "push received kind=decline dm=${payload.cancel.dmGroupId}")
                cancel(payload.cancel, server = server)
            }
            // The troubleshooter's test (`POST /api/push/test`): shown on the mention channel,
            // and its arrival recorded for the screen waiting on it.
            is PushPayload.Test -> {
                AppLog.d(TAG, "push received kind=other")
                TestNotification.post(this, payload.title, payload.body)
                PushTestProbe.arrived(server = server)
                AppLog.i(TAG, "a test push arrived")
            }
            is PushPayload.Read -> {
                AppLog.d(TAG, "push received kind=read tag=${payload.tag ?: "all"}")
                notifier.withdrawRead(payload.tag, payload.readUpToMs)
            }
            // Like a message, posted from the payload alone. Nothing with the app on screen.
            is PushPayload.FriendRequest -> {
                AppLog.d(TAG, "push received kind=friend-request")
                if (!appOnScreen() && !PrefsPushStore(this).phoneOff) notifier.friendRequest(payload.request)
            }
            is PushPayload.FriendRequestWithdrawn -> {
                AppLog.d(TAG, "push received kind=friend-request-withdrawn")
                notifier.withdraw(payload.tag)
            }
        }
    }

    /**
     * A DM call's ring (#1001). With a signed-in session, core takes it in (it may have missed the
     * socket's while suspended, or have it already) and the session's ring shows it, in the app or
     * as the call notification. With none (a process the push started), the call notification is
     * posted here, from the payload alone. Its decline token is kept for the Decline button.
     */
    private fun ring(ring: PushedCallRing, server: String?) {
        RingTokens.put(ring.dmGroupId, ring.declineToken, server)
        CancelledRings.ringPushed(ring.dmGroupId, server)
        val core = SemaphoreHost.server(server)?.host?.core()
        if (core != null && core.session() is SessionState.SignedIn) {
            core.pushIncomingCall(ring)
            AppLog.i(TAG, "handed a call ring to core")
            return
        }
        val shown = Ring.of(ring, server)
        val remaining = ringRemainingMs(shown.expiresAtMs, System.currentTimeMillis())
        if (remaining <= 0) {
            AppLog.i(TAG, "dropped a call ring that is over")
            return
        }
        LastPushedRing.put(shown)
        IncomingCallNotification.show(this, shown, remaining, inCall = false)
    }

    /**
     * A DM call's cancel: the ring stops wherever it shows. A call that ended without this user
     * leaves "Missed call from X", unless this device is in that call. A late cancel of an earlier
     * call than the one ringing (core's, or the one a push posted here) leaves that ring alone.
     */
    internal fun cancel(cancel: PushedCallCancel, core: CancelCore? = null, server: String? = null) {
        @Suppress("NAME_SHADOWING")
        val core = core ?: sessionCancelCore(server)
        val start = cancel.startedAtMs?.toLong()
        // Read before core hears of it, while the ring it stops is still up.
        val shown = IncomingCallNotification.shownStartMs(this, cancel.dmGroupId, server)
        val applies = core?.callCancelled(cancel.dmGroupId, cancel.startedAtMs) ?: true
        if (applies && (start == null || shown == null || shown <= start)) {
            IncomingCallNotification.withdraw(this, cancel.dmGroupId, server)
            RingTokens.put(cancel.dmGroupId, null, server)
            CancelledRings.add(cancel.dmGroupId, start, server = server)
        }
        val inThatCall = core?.inCall(cancel.dmGroupId) == true
        if (cancel.reason == CallCancelReason.ENDED && !inThatCall && !silenced()) {
            IncomingCallNotification.showMissed(this, cancel.dmGroupId, cancel.callerName, server)
        }
    }

    /** This phone's notifications are off and the app is not on screen: nothing new is shown. */
    private fun silenced() = PrefsPushStore(this).phoneOff && !appOnScreen()

    private fun sessionCancelCore(server: String?): CancelCore? {
        val core = SemaphoreHost.server(server)?.host?.core() ?: return null
        return object : CancelCore {
            override fun callCancelled(dmGroupId: String, startedAtMs: ULong?) =
                core.pushCallCancelled(dmGroupId, startedAtMs)

            override fun inCall(dmGroupId: String) =
                (core.voice().room as? VoiceRoom.Dm)?.dmGroupId == dmGroupId
        }
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        PushController.registrationFailed(this, reason, instance)
    }

    override fun onUnregistered(instance: String) {
        // PushController also starts the socket now if the app is in the foreground. Never from
        // the background: a foreground service started there is refused.
        PushController.unregistered(this, instance)
    }

    companion object {
        private const val TAG = "SemaphorePush"
    }
}

/** An endpoint's host for a log line; never its path, which is the topic. */
internal fun endpointHost(url: String): String =
    runCatching { URI(url).host }.getOrNull() ?: "?"
