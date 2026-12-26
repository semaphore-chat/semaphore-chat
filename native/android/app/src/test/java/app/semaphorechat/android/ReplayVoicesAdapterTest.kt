// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import kotlinx.coroutines.CompletableDeferred
import app.semaphorechat.android.screens.ReplayNoticeItem
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.TestScope
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.ReplayNotice
import uniffi.semaphore.VoiceRoom

/** Core's replay marks and setting as the screens get them. */
@OptIn(ExperimentalCoroutinesApi::class)
class ReplayVoicesAdapterTest {
    private val mike = "Mike's replay includes voices"

    @Test
    fun aChannelAndADmCallCarryTheNoticesAndEachPersonsMark() {
        val view = connected(participants = listOf(participant("mike", "Mike").copy(replayLabel = mike), participant("ana", "Ana")))
            .copy(replayNotices = listOf(ReplayNotice("mike", "Mike", mike), ReplayNotice("ana", "Ana", "Ana's replay includes voices")))
        for (room in listOf(view, view.copy(room = VoiceRoom.Dm("dm-1"), channelId = null))) {
            val model = voiceCallModel(room, "Squad")!!
            assertEquals(
                listOf(ReplayNoticeItem("mike", mike), ReplayNoticeItem("ana", "Ana's replay includes voices")),
                model.replayNotices,
            )
            assertEquals(mapOf("mike" to mike, "ana" to null), model.participants.associate { it.id to it.replay })
        }
    }

    @Test
    fun aRefusedSaveIsReadBackFromCore() {
        var shown = app.semaphorechat.android.screens.ReplayVoiceModel("Keep", "note", available = true)
        val asked = mutableListOf<Boolean>()
        val answer = CompletableDeferred<Unit>()
        val backend = object : SettingsBackend by NoSettings {
            override fun replayVoice() = shown
            override fun refreshReplayVoice() = Unit
            override suspend fun setKeepVoiceOut(on: Boolean) {
                asked += on
                answer.await()
                shown = shown.copy(problem = "Couldn't save.")
                throw CoreException.Failed("Couldn't save.")
            }
        }
        val store = ReplayVoiceStore(backend, TestScope(UnconfinedTestDispatcher()))
        store.open()
        store.set(true)
        assertEquals(listOf(true), asked)
        assertEquals(null, store.model.value?.problem)
        answer.complete(Unit)
        assertEquals("Couldn't save.", store.model.value?.problem)
    }

    @Test
    fun openingThePageReadsTheSettingFromTheServerAgain() {
        var refreshes = 0
        val backend = object : SettingsBackend by NoSettings {
            override fun refreshReplayVoice() {
                refreshes++
            }
        }
        val store = ReplayVoiceStore(backend, TestScope(UnconfinedTestDispatcher()))
        store.open()
        store.close()
        store.open()
        assertEquals(2, refreshes)
    }
}

/** Every other call of the settings' backend: none is made here. */
private val NoSettings: SettingsBackend = java.lang.reflect.Proxy.newProxyInstance(
    SettingsBackend::class.java.classLoader,
    arrayOf(SettingsBackend::class.java),
) { _, method, _ -> error("not called: ${method.name}") } as SettingsBackend
