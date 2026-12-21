// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.accessibilityservice.AccessibilityService
import android.app.Notification
import android.os.SystemClock
import android.telecom.TelecomManager
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.telecom.TelecomRuntime
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * DM calls through Android's call system (#1008), outgoing and held by a cellular call, on the
 * emulator against the fake server and real LiveKit stack of native/scripts/android-device-test.sh:
 *
 * 1. our outgoing call is DIALING in `dumpsys telecom`, becomes ACTIVE when someone joins the
 *    DM's LiveKit room, and leaving ends it;
 * 2. a call that rings for longer than the speaker route's tries still becomes active, with its
 *    output known. The emulator has only a speaker, so this can't show a switch away from the
 *    earpiece: TelecomAudioRoutesTest covers that;
 * 3. answering a cellular call (started by the SemaphoreCellular watcher in
 *    android-device-test.sh) holds our call: muted, deafened, with Resume in the call
 *    notification; when the cellular call ends ours stays held until `resumeHeld()`, which puts
 *    the mute and deafen back as they were;
 * 4. with the Telecom switch off, a pushed ring is the ordinary call notification and an outgoing
 *    DM call never appears in Telecom.
 *
 * Evidence goes to the log under `SemaphoreTelecomTest`, which android-device-test.sh prints.
 */
@RunWith(AndroidJUnit4::class)
class DeviceTelecomCallTest : DeviceTelecom() {
    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    @After
    fun leaveNothingBehind() {
        resetAfterTest()
    }

    private fun logFailure(failed: Throwable) {
        Log.i(TAG, "FAILED: ${failed.message?.lineSequence()?.firstOrNull()}")
        Log.i(TAG, "dumpsys telecom at failure: ${runCatching { telecomCalls() }.getOrDefault(emptyList()).joinToString(" | ") { it.trim() }}")
        runCatching { evidence("failure") }
    }

    private fun currentOutputKind(): AudioOutputKind? {
        val voice = session().voice
        val selected = voice.selectedOutputId() ?: return null
        return voice.audioOutputs().firstOrNull { it.id == selected }?.kind
    }

    private fun logOutputEvidence(label: String) {
        val voice = session().voice
        val selected = runCatching { voice.selectedOutputId() }.getOrNull()
        val options = runCatching { voice.audioOutputs().map { "${it.kind.name}:${it.id}:${it.name}" } }.getOrDefault(emptyList())
        val callOutput = runCatching { voice.call.value?.output }.getOrNull()
        Log.i(TAG, "$label app output: selectedId=$selected kind=${runCatching { currentOutputKind() }.getOrNull()} call.output=$callOutput options=$options")
        val telecom = runCatching { telecomCalls() }.getOrDefault(emptyList())
        Log.i(TAG, "$label dumpsys telecom: ${telecom.joinToString(" | ") { it.trim() }}")
        val audio = runCatching {
            shell("dumpsys audio").lines()
                .filter { Regex("(?i)speaker|earpiece|mode|communication|routing|devices").containsMatchIn(it) }
                .takeLast(40)
        }.getOrDefault(emptyList())
        Log.i(TAG, "$label dumpsys audio: ${audio.joinToString(" || ") { it.trim().take(200) }}")
    }

    private fun telephonyCallStates(): List<Int> =
        Regex("""mCallState=(\d+)""").findAll(shell("dumpsys telephony.registry"))
            .map { it.groupValues[1].toInt() }
            .toList()

    private fun answerCellularCall() {
        val telecom = context.getSystemService(TelecomManager::class.java)
        instrumentation.uiAutomation.adoptShellPermissionIdentity(Manifest.permission.ANSWER_PHONE_CALLS)
        try {
            telecom.acceptRingingCall()
        } finally {
            instrumentation.uiAutomation.dropShellPermissionIdentity()
        }
    }

    @Test
    fun outgoingGoesFromDialingToActive() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        val scenario = prepareSession(server, telecomOn = true)
        try {
            startDmCall(dm)
            until("our outgoing call DIALING in dumpsys telecom") { ourCallState(dm, incoming = false) == "DIALING" }
            Log.i(TAG, "outgoing DIALING: ${telecomCalls().joinToString(" | ") { it.trim() }}")

            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            until("the other person seen in the DM call") { session().voice.othersInPublishedRoom() > 0 }
            until("our outgoing call ACTIVE in dumpsys telecom") { ourCallState(dm, incoming = false) == "ACTIVE" }
            Log.i(TAG, "outgoing ACTIVE: ${telecomCalls().joinToString(" | ") { it.trim() }}")
            evidence("outgoing active")

            session().voice.leave()
            until("the call ended") { session().voice.call.value == null }
            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$me"}""")
            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")
            until("no outgoing call left in dumpsys telecom") { ourCallState(dm, incoming = false) == null }
            Log.i(TAG, "outgoing left: ${telecomCalls().joinToString(" | ") { it.trim() }}")
            evidence("outgoing left")
        } catch (failed: Throwable) {
            logFailure(failed)
            throw failed
        } finally {
            cleanupDmCall(server, dm, me, priya)
            endSession(scenario)
        }
    }

    @Test
    fun aCallThatRingsForLongStillBecomesActive() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        val scenario = prepareSession(server, telecomOn = true)
        try {
            val started = SystemClock.elapsedRealtime()
            startDmCall(dm)
            until("our outgoing call DIALING in dumpsys telecom") { ourCallState(dm, incoming = false) == "DIALING" }
            until("the ring past 6 s of speaker retries") { SystemClock.elapsedRealtime() - started >= 7_000 }
            Log.i(TAG, "long ring: ${SystemClock.elapsedRealtime() - started} ms with the call still DIALING")

            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            until("the other person seen in the DM call") { session().voice.othersInPublishedRoom() > 0 }
            until("our outgoing call ACTIVE in dumpsys telecom") { ourCallState(dm, incoming = false) == "ACTIVE" }

            val speaker = poll(5_000) { currentOutputKind() == AudioOutputKind.Speaker }
            logOutputEvidence("long ring")
            evidence("long ring active")
            assertTrue(
                "the output is known after a long ring (app kind ${currentOutputKind()})",
                speaker,
            )
            logOutputEvidence("long ring asserted")
        } catch (failed: Throwable) {
            logFailure(failed)
            runCatching { logOutputEvidence("failure") }
            throw failed
        } finally {
            cleanupDmCall(server, dm, me, priya)
            endSession(scenario)
        }
    }

    @Test
    fun aCellularCallHoldsTheCallAndResumeBringsItBack() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        val number = "5551234"
        val scenario = prepareSession(server, telecomOn = true)
        var cellularOpen = false
        try {
            startDmCall(dm)
            until("our outgoing call DIALING in dumpsys telecom") { ourCallState(dm, incoming = false) == "DIALING" }
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            until("the other person seen in the DM call") { session().voice.othersInPublishedRoom() > 0 }
            until("our outgoing call ACTIVE in dumpsys telecom") { ourCallState(dm, incoming = false) == "ACTIVE" }

            val core = session().host.core()
            until("the mic on and not deafened before the hold") {
                val view = core.voice()
                !view.muted && !view.deafened
            }
            val before = core.voice().let { it.muted to it.deafened }
            Log.i(TAG, "before cellular: muted=${before.first} deafened=${before.second}")

            // The watcher in android-device-test.sh turns this line into `adb emu gsm call $number`.
            Log.i(CELL_TAG, "CALL $number")
            cellularOpen = true
            until("the cellular call ringing on the emulator", intervalMs = 200) { telephonyCallStates().contains(1) }
            Log.i(TAG, "cellular ringing: telephony=${telephonyCallStates()} telecom=${telecomCalls().joinToString(" | ") { it.trim() }}")

            var nextAnswer = 0L
            var answerAttempts = 0
            until("our call on hold after answering the cellular call", intervalMs = 200) {
                val held = session().voice.call.value?.onHold == true
                if (!held) {
                    val now = SystemClock.elapsedRealtime()
                    if (telephonyCallStates().contains(1) && now >= nextAnswer) {
                        answerCellularCall()
                        nextAnswer = now + 500
                        answerAttempts++
                    }
                }
                held
            }
            Log.i(TAG, "cellular answered after $answerAttempts attempt(s)")
            until("core muted and deafened for the hold") {
                val view = core.voice()
                view.muted && view.deafened
            }
            assertTrue("the voice call is on hold", session().voice.call.value?.onHold == true)
            val resume = context.getString(R.string.call_resume)
            until("the call notification offers Resume") {
                callNotification()?.actions?.any { it.title?.toString() == resume } == true
            }
            val heldActions = callNotification()?.actions?.map { it.title?.toString() }
            Log.i(TAG, "held: onHold=${session().voice.call.value?.onHold} core=${core.voice().let { "${it.muted}/${it.deafened}" }} actions=$heldActions")
            Log.i(TAG, "held: ${telecomCalls().joinToString(" | ") { it.trim() }}")
            assertTrue("Resume offered by the call notification", heldActions?.contains(resume) == true)
            evidence("held by cellular")

            // The watcher turns this into `adb emu gsm cancel $number`.
            Log.i(CELL_TAG, "HANGUP $number")
            cellularOpen = false
            until("the cellular call ended", intervalMs = 200) {
                telephonyCallStates().let { it.isNotEmpty() && it.all { state -> state == 0 } }
            }
            assertTrue("still on hold after the cellular call ended", session().voice.call.value?.onHold == true)
            assertTrue("still muted after the cellular call ended", core.voice().muted)
            assertTrue("still deafened after the cellular call ended", core.voice().deafened)
            assertTrue(
                "Resume still offered after the cellular call ended",
                callNotification()?.actions?.any { it.title?.toString() == resume } == true,
            )
            evidence("cellular ended")

            session().voice.resumeHeld()
            until("the call active again after Resume") {
                ourCallState(dm, incoming = false) == "ACTIVE" && session().voice.call.value?.onHold == false
            }
            until("core's mute and deafen restored") {
                val view = core.voice()
                view.muted == before.first && view.deafened == before.second
            }
            val after = core.voice().let { it.muted to it.deafened }
            Log.i(TAG, "resumed: muted=${after.first} deafened=${after.second} telecom=${telecomCalls().joinToString(" | ") { it.trim() }}")
            assertEquals("mute restored", before.first, after.first)
            assertEquals("deafen restored", before.second, after.second)
            evidence("resumed")
        } catch (failed: Throwable) {
            logFailure(failed)
            runCatching {
                Log.i(TAG, "telephony states at failure: ${telephonyCallStates()}")
                Log.i(TAG, "notification actions at failure: ${callNotification()?.actions?.map { it.title?.toString() }}")
            }
            throw failed
        } finally {
            if (cellularOpen) runCatching { Log.i(CELL_TAG, "HANGUP $number") }
            cleanupDmCall(server, dm, me, priya)
            endSession(scenario)
        }
    }

    @Test
    fun withTheSettingOffNothingIsInTelecom() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        val scenario = prepareSession(server, telecomOn = false)
        try {
            // As the app starts for everyone: registered, with a controller for its own Answer and Decline.
            assertNotNull("the session has its controller", TelecomRuntime.controller)

            // An outgoing DM call works, and Telecom is never told about it.
            startDmCall(dm)
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            until("the other person seen in the DM call") { session().voice.othersInPublishedRoom() > 0 }
            assertTrue("connected to the DM call", session().voice.call.value?.status == CallStatus.Connected)
            assertTrue("call service running", CallService.running)
            assertNull("outgoing DM call not in telecom", ourCallState(dm, incoming = false))
            assertFalse("no telecom call tracked", TelecomRuntime.tracksCall())
            Log.i(TAG, "off outgoing: connected; telecom=${telecomCalls().joinToString(" | ") { it.trim() }}")

            session().voice.leave()
            until("the call ended") { session().voice.call.value == null }
            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$me"}""")
            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")

            // In the background, a pushed ring is the ordinary incoming call notification.
            instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
            until("in the background") { !SemaphoreHost.inForeground }
            val token = checkNotNull(connectorToken())
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            until("the ordinary incoming call notification") { posted(IncomingCallNotification.tag(dm)) != null }
            val ringing = checkNotNull(posted(IncomingCallNotification.tag(dm)))
            Log.i(
                TAG,
                "off ring: channel=${ringing.channelId} callStyle=${IncomingCallNotification.isCallStyle(ringing)} " +
                    "category=${ringing.category} actions=${ringing.actions?.map { it.title?.toString() }}",
            )
            assertEquals(NotifyChannels.INCOMING_CALLS, ringing.channelId)
            assertEquals(Notification.CATEGORY_CALL, ringing.category)
            assertNull("the pushed ring is not in telecom", ourCallState(dm, incoming = true))
            assertFalse("no telecom call tracked by the ring", TelecomRuntime.tracksCall())
            Log.i(TAG, "off ring telecom: ${telecomCalls().joinToString(" | ") { it.trim() }}")

            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")
            until("the ring stopped") { posted(IncomingCallNotification.tag(dm)) == null }
        } catch (failed: Throwable) {
            logFailure(failed)
            throw failed
        } finally {
            cleanupDmCall(server, dm, me, priya)
            endSession(scenario)
        }
    }

    companion object {
        private const val CELL_TAG = "SemaphoreCellular"
        private const val TAG = DeviceTelecom.TAG
    }
}
