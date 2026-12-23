// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences

/** The volumes kept per person, by user id: their mic's ([user]) and their share audio's ([stream]). */
data class ParticipantVolumes(
    val user: Map<String, Int> = emptyMap(),
    val stream: Map<String, Int> = emptyMap(),
)

/**
 * Where the per-person call volumes are kept between runs (desktop's `user_volumes` and
 * `screen_share_volumes` in `settings.json`), per signed-in account ([accountKey]): one account's
 * "Mute for me" is not another's on the same phone. 100% is the default and is not stored; every
 * value is 0 to 200.
 */
interface ParticipantVolumeStorage {
    fun load(account: String): ParticipantVolumes

    fun saveUser(account: String, userId: String, percent: Int)

    fun saveStream(account: String, userId: String, percent: Int)

    /** Whose soundboard sounds are muted here: per device, not per account (as desktop keeps it). */
    fun soundboardMuted(): Set<String>

    fun saveSoundboardMuted(userId: String, muted: Boolean)
}

/** The account the volumes belong to: the server and our user id on it. */
fun accountKey(server: String, meId: String): String = "$server|$meId"

/** A volume as kept: 0 to 200 percent. */
fun clampVolume(percent: Int): Int = percent.coerceIn(0, 200)

/** In memory only: the tests', and a store with no device storage. */
class MemoryParticipantVolumes : ParticipantVolumeStorage {
    private val volumes = mutableMapOf<String, ParticipantVolumes>()

    private val muted = mutableSetOf<String>()

    override fun soundboardMuted(): Set<String> = muted.toSet()

    override fun saveSoundboardMuted(userId: String, muted: Boolean) {
        if (muted) this.muted += userId else this.muted -= userId
    }

    override fun load(account: String): ParticipantVolumes = volumes[account] ?: ParticipantVolumes()

    override fun saveUser(account: String, userId: String, percent: Int) {
        val now = load(account)
        volumes[account] = now.copy(user = now.user.kept(userId, percent))
    }

    override fun saveStream(account: String, userId: String, percent: Int) {
        val now = load(account)
        volumes[account] = now.copy(stream = now.stream.kept(userId, percent))
    }
}

private fun Map<String, Int>.kept(userId: String, percent: Int): Map<String, Int> {
    val clamped = clampVolume(percent)
    return if (clamped == 100) this - userId else this + (userId to clamped)
}

/**
 * The volumes on this phone, in their own preferences file: a device preference like Settings >
 * Voice & video, kept across sign-outs and never sent to the server. Keys are
 * `user|<account>|<id>` and `stream|<account>|<id>` ([accountKey]), and `soundboard_muted|<id>`
 * for "Mute soundboard"; a value of the wrong type is skipped, and one out of range is clamped.
 */
class PrefsParticipantVolumes(private val prefs: SharedPreferences) : ParticipantVolumeStorage {
    constructor(context: Context) : this(context.getSharedPreferences(FILE, Context.MODE_PRIVATE))

    override fun load(account: String): ParticipantVolumes {
        val user = mutableMapOf<String, Int>()
        val stream = mutableMapOf<String, Int>()
        val userPrefix = key(USER, account, "")
        val streamPrefix = key(STREAM, account, "")
        for ((key, value) in prefs.all) {
            val percent = (value as? Int)?.let(::clampVolume) ?: continue
            when {
                key.startsWith(userPrefix) -> user[key.removePrefix(userPrefix)] = percent
                key.startsWith(streamPrefix) -> stream[key.removePrefix(streamPrefix)] = percent
            }
        }
        return ParticipantVolumes(user, stream)
    }

    override fun soundboardMuted(): Set<String> = prefs.all.entries
        .filter { it.key.startsWith(SOUNDBOARD_MUTED) && it.value == true }
        .map { it.key.removePrefix(SOUNDBOARD_MUTED) }
        .toSet()

    override fun saveSoundboardMuted(userId: String, muted: Boolean) {
        val edit = prefs.edit()
        if (muted) edit.putBoolean(SOUNDBOARD_MUTED + userId, true) else edit.remove(SOUNDBOARD_MUTED + userId)
        edit.apply()
    }

    override fun saveUser(account: String, userId: String, percent: Int) = save(key(USER, account, userId), percent)

    override fun saveStream(account: String, userId: String, percent: Int) = save(key(STREAM, account, userId), percent)

    private fun key(kind: String, account: String, userId: String) = "$kind|$account|$userId"

    private fun save(key: String, percent: Int) {
        val clamped = clampVolume(percent)
        val edit = prefs.edit()
        if (clamped == 100) edit.remove(key) else edit.putInt(key, clamped)
        edit.apply()
    }

    companion object {
        const val FILE = "participant_volumes"
        private const val USER = "user"
        private const val STREAM = "stream"
        private const val SOUNDBOARD_MUTED = "soundboard_muted|"
    }
}
