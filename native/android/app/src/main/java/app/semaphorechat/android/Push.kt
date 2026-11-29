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
import android.util.Log
import java.net.URI
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage
import uniffi.semaphore.OsNotification
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SessionState
import uniffi.semaphore.fromPushPayload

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
        ): PushMode = when {
            !signedIn || !notificationsAllowed -> Off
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

/**
 * What survives a process death for push: the subscription the server accepted (endpoint and the
 * origin of the server it belongs to), an endpoint whose subscription has not been made yet, and
 * the user's sound setting, which the push payload itself cannot carry.
 */
interface PushStore {
    /** The endpoint the server accepted, or null. */
    var endpoint: String?

    /** The server origin [endpoint] was registered with. */
    var endpointServer: String?

    /** A distributor endpoint not subscribed yet (a cold process's, or one whose request failed). */
    var pending: PushEndpointKeys?

    /** Core's `notification_settings().play_sound`, cached for a push that finds no session. */
    var playSound: Boolean

    /** Whether the server at [server] accepted the stored endpoint's subscription. */
    fun acceptedFor(server: String): Boolean =
        endpoint != null && endpointServer?.trimEnd('/') == server.trimEnd('/')

    /** Forgets the subscription and any pending endpoint; the sound setting stays. */
    fun clear()
}

/** [PushStore] in SharedPreferences, so the connector's service sees it before a session exists. */
class PrefsPushStore(context: Context) : PushStore {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    override var endpoint: String?
        get() = synchronized(lock) { prefs.getString(ENDPOINT, null) }
        set(value) = synchronized(lock) {
            prefs.edit().putString(ENDPOINT, value).apply()
        }

    override var endpointServer: String?
        get() = synchronized(lock) { prefs.getString(ENDPOINT_SERVER, null) }
        set(value) = synchronized(lock) {
            prefs.edit().putString(ENDPOINT_SERVER, value).apply()
        }

    override var pending: PushEndpointKeys?
        get() = synchronized(lock) {
            val url = prefs.getString(PENDING_URL, null) ?: return null
            val pubKey = prefs.getString(PENDING_PUB_KEY, null) ?: return null
            val auth = prefs.getString(PENDING_AUTH, null) ?: return null
            PushEndpointKeys(url, pubKey, auth)
        }
        set(value) = synchronized(lock) {
            prefs.edit().apply {
                if (value == null) {
                    remove(PENDING_URL)
                    remove(PENDING_PUB_KEY)
                    remove(PENDING_AUTH)
                } else {
                    putString(PENDING_URL, value.url)
                    putString(PENDING_PUB_KEY, value.pubKey)
                    putString(PENDING_AUTH, value.auth)
                }
            }.apply()
        }

    override var playSound: Boolean
        get() = synchronized(lock) { prefs.getBoolean(PLAY_SOUND, true) }
        set(value) = synchronized(lock) {
            if (prefs.getBoolean(PLAY_SOUND, true) != value) {
                prefs.edit().putBoolean(PLAY_SOUND, value).apply()
            }
        }

    override fun clear(): Unit = synchronized(lock) {
        prefs.edit()
            .remove(ENDPOINT)
            .remove(ENDPOINT_SERVER)
            .remove(PENDING_URL)
            .remove(PENDING_PUB_KEY)
            .remove(PENDING_AUTH)
            .apply()
    }

    companion object {
        const val PREFS = "push"
        private const val ENDPOINT = "endpoint"
        private const val ENDPOINT_SERVER = "endpoint_server"
        private const val PENDING_URL = "pending_endpoint"
        private const val PENDING_PUB_KEY = "pending_pub_key"
        private const val PENDING_AUTH = "pending_auth"
        private const val PLAY_SOUND = "play_sound"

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
}

/** [PushDistributor] over the UnifiedPush Android connector. */
class UnifiedPushDistributor(context: Context) : PushDistributor {
    private val app = context.applicationContext

    override fun installed(): List<String> = UnifiedPush.getDistributors(app)
    override fun saved(): String? = UnifiedPush.getSavedDistributor(app)
    override fun save(distributor: String) = UnifiedPush.saveDistributor(app, distributor)
    override fun register(vapid: String, message: String) =
        UnifiedPush.register(app, INSTANCE_DEFAULT, message, vapid)

    override fun unregister() = UnifiedPush.unregister(app, INSTANCE_DEFAULT)
}

/**
 * Registers a distributor and tells the server about the endpoint it hands back. Pure Kotlin over
 * [PushStore], [PushDistributor] and [SemaphoreCore], so the JVM test runs it over the fake
 * server. Endpoints are logged by host only: the path is the topic, and it is a secret.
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
     * distributor uninstalled since last time is noticed), then subscribes the pending endpoint,
     * if any. A server with no VAPID key has push disabled, and registering would throw.
     */
    suspend fun register(core: SemaphoreCore, server: String) = lock.withLock {
        val vapid = try {
            core.pushVapidKey()
        } catch (failed: Exception) {
            log("no VAPID key: ${failed.javaClass.simpleName}")
            null
        } ?: return@withLock
        if (distributors.saved() == null) {
            val distributor = distributors.installed().firstOrNull()
            if (distributor == null) {
                log("no distributor to register with")
                return@withLock
            }
            distributors.save(distributor)
            log("using distributor $distributor")
        }
        try {
            distributors.register(vapid, MESSAGE_FOR_DISTRIBUTOR)
        } catch (failed: RuntimeException) {
            // The connector refuses a VAPID key that is not an 87-character base64url P-256 point.
            log("registration failed: ${failed.javaClass.simpleName}")
            return@withLock
        }
        subscribePending(core, server)
    }

    /**
     * A distributor's new endpoint. With a signed-in [core] it is subscribed now; without one
     * (a cold process) it stays pending until the next start.
     */
    suspend fun onEndpoint(endpoint: PushEndpointKeys, core: SemaphoreCore?, server: String?) =
        lock.withLock {
            store.pending = endpoint
            if (core != null && server != null) subscribePending(core, server)
        }

    /**
     * Before the session ends: tells the server to forget the endpoint, then unregisters from the
     * distributor. Called while the core still has the session.
     */
    suspend fun signOut(core: SemaphoreCore) = lock.withLock {
        store.endpoint?.let { endpoint ->
            try {
                core.pushUnsubscribe(endpoint)
                log("unsubscribed at ${endpointHost(endpoint)}")
            } catch (failed: Exception) {
                log("unsubscribe failed at ${endpointHost(endpoint)}: ${failed.javaClass.simpleName}")
            }
        }
        try {
            distributors.unregister()
        } catch (failed: RuntimeException) {
            log("unregister failed: ${failed.javaClass.simpleName}")
        }
        store.clear()
    }

    /** The distributor unregistered this app: the socket is the fallback at the next foreground. */
    fun unregistered() {
        store.clear()
        log("distributor unregistered")
    }

    /** The distributor refused: keep nothing that would claim push still works. */
    fun registrationFailed(reason: String) {
        store.clear()
        log("registration failed: $reason")
    }

    private suspend fun subscribePending(core: SemaphoreCore, server: String) {
        val pending = store.pending ?: return
        // The same endpoint, already accepted for this server: nothing to send.
        if (store.endpoint == pending.url && store.acceptedFor(server)) {
            store.pending = null
            return
        }
        try {
            core.pushSubscribe(pending.url, pending.pubKey, pending.auth, userAgent)
        } catch (failed: Exception) {
            log("subscribe failed at ${endpointHost(pending.url)}: ${failed.javaClass.simpleName}")
            return
        }
        val previous = store.endpoint
        val previousServer = store.endpointServer
        store.pending = null
        store.endpoint = pending.url
        store.endpointServer = server
        log("subscribed at ${endpointHost(pending.url)}")
        onAccepted()
        // The old endpoint is another topic on the same server; one on another server cannot be
        // reached from this session and is left to expire (the server drops it at its next send).
        if (previous != null && previous != pending.url &&
            previousServer?.trimEnd('/') == server.trimEnd('/')
        ) {
            try {
                core.pushUnsubscribe(previous)
                log("unsubscribed the previous endpoint at ${endpointHost(previous)}")
            } catch (failed: Exception) {
                log("previous unsubscribe failed at ${endpointHost(previous)}: ${failed.javaClass.simpleName}")
            }
        }
    }

    companion object {
        /** Shown by the distributor's UI to identify this registration. */
        const val MESSAGE_FOR_DISTRIBUTOR = "Semaphore Chat"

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
     * Runs the decision now: the socket service starts at once when push is not already accepted,
     * then the VAPID key and the distributors are read and the mode is applied.
     */
    fun refresh(context: Context) {
        val session = SemaphoreHost.current() ?: return
        val core = session.host.core()
        if (core.session() !is SessionState.SignedIn || !notificationsAllowed(context)) {
            ConnectionService.stop(context)
            return
        }
        val server = session.model.server ?: return
        if (!PrefsPushStore(context).acceptedFor(server)) {
            ConnectionService.start(context, server)
        }
        session.scope.launch {
            lock.withLock { evaluate(context, session, server) }
        }
    }

    /** The distributor's endpoint: kept for the next start when there is no session yet. */
    fun onEndpoint(context: Context, endpoint: PushEndpointKeys) {
        PrefsPushStore(context).pending = endpoint
        val session = SemaphoreHost.current() ?: return
        if (session.host.core().session() !is SessionState.SignedIn) return
        val server = session.model.server ?: return
        session.scope.launch {
            lock.withLock {
                registrar(context).onEndpoint(endpoint, session.host.core(), server)
            }
        }
    }

    /** The distributor refuses this app: the socket is the fallback at the next foreground. */
    fun registrationFailed(context: Context, reason: String) {
        registrar(context).registrationFailed(reason)
    }

    /** The distributor unregistered this app (or was uninstalled). */
    fun unregistered(context: Context) {
        registrar(context).unregistered()
    }

    /** Signs out: the server forgets the endpoint before the session does. */
    suspend fun signOut(context: Context, core: SemaphoreCore) {
        lock.withLock { registrar(context).signOut(core) }
    }

    private suspend fun evaluate(context: Context, session: SemaphoreHost.Session, server: String) {
        val core = session.host.core()
        if (core.session() !is SessionState.SignedIn || !notificationsAllowed(context)) {
            ConnectionService.stop(context)
            return
        }
        val distributor = UnifiedPushDistributor(context)
        val installed = runCatching { distributor.installed() }.getOrDefault(emptyList())
        val savedInstalled = runCatching { distributor.saved() != null }.getOrDefault(false)
        val pushEnabled = runCatching { core.pushVapidKey() }.getOrNull() != null
        val mode = PushMode.decide(
            signedIn = true,
            notificationsAllowed = true,
            savedDistributorInstalled = savedInstalled,
            anyDistributorInstalled = installed.isNotEmpty(),
            registrationAccepted = PrefsPushStore(context).acceptedFor(server),
            pushEnabled = pushEnabled,
        )
        when (mode) {
            PushMode.Push -> {
                // Accepted already: there is no gap to bridge.
                ConnectionService.stop(context)
                registrar(context).register(core, server)
            }
            PushMode.Socket -> {
                ConnectionService.start(context, server)
                // Register while the socket keeps delivery going; acceptance stops the service.
                if (pushEnabled && installed.isNotEmpty()) registrar(context).register(core, server)
            }
            PushMode.Off -> ConnectionService.stop(context)
        }
    }

    private fun registrar(context: Context) = PushRegistrar(
        store = PrefsPushStore(context),
        distributors = UnifiedPushDistributor(context),
        userAgent = SemaphoreHost.userAgent(context),
        onAccepted = { ConnectionService.stop(context) },
        log = { Log.i(TAG, it) },
    )

    private fun notificationsAllowed(context: Context): Boolean =
        context.getSystemService(NotificationManager::class.java)?.areNotificationsEnabled() == true
}

/**
 * The connector's PushService: the distributor binds this (never another app) to deliver
 * endpoints, messages and registration outcomes. A message arrives decrypted; posting needs no
 * core and no network, which is the point of push.
 */
class SemaphorePushService : PushService() {
    private val notifier by lazy { AndroidNotifier(this) }

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        val keys = endpoint.pubKeySet
        if (keys == null) {
            Log.i(TAG, "an endpoint without Web Push keys: nothing to subscribe")
            return
        }
        PushController.onEndpoint(this, PushEndpointKeys(endpoint.url, keys.pubKey, keys.auth))
    }

    override fun onMessage(message: PushMessage, instance: String) {
        if (!message.decrypted) {
            // The distributor's bytes are not a payload this build can read; never guess.
            Log.i(TAG, "dropped an undecrypted push")
            return
        }
        val notification: OsNotification = fromPushPayload(message.content) ?: run {
            Log.i(TAG, "dropped a push payload this build does not understand")
            return
        }
        // The payload has no settings: honour the user's sound-off from the last run that saw
        // core's notification settings. Silence is the same plan AndroidNotifier already posts.
        val shown = if (PrefsPushStore(this).playSound) notification else notification.copy(sound = null)
        notifier.show(shown)
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        PushController.registrationFailed(this, reason.name)
    }

    override fun onUnregistered(instance: String) {
        // Never start ConnectionService here: a foreground service started from the background
        // is refused. The next foreground runs PushController and starts it then.
        PushController.unregistered(this)
    }

    companion object {
        private const val TAG = "SemaphorePush"
    }
}

/** An endpoint's host for a log line; never its path, which is the topic. */
internal fun endpointHost(url: String): String =
    runCatching { URI(url).host }.getOrNull() ?: "?"
