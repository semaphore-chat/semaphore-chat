// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

@file:OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)

package app.semaphorechat.android

import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.ErrorView
import uniffi.semaphore.MessageLink
import uniffi.semaphore.OutgoingFileView
import uniffi.semaphore.OutgoingState
import uniffi.semaphore.OutgoingView

/** What an [UploadHost] was asked for. */
internal class FakeUploadHost : UploadHost {
    var view = OutgoingView(0u, emptyList())
    var sending = false
    val sendingChanges = mutableListOf<Boolean>()
    var starts = 0
    var alert: UploadNotice? = null
    val alerts = mutableListOf<UploadNotice?>()
    var cancels = 0
    val cancelled = mutableListOf<List<ULong>>()
    var refuse = false

    override fun outgoing() = view

    override fun sending(on: Boolean) {
        sending = on
        sendingChanges += on
    }

    override fun startService(): Boolean {
        starts++
        return !refuse
    }

    override fun alert(notice: UploadNotice?) {
        alert = notice
        alerts += notice
    }

    override fun cancelUploads(uploadIds: List<ULong>) {
        cancels++
        cancelled += uploadIds
    }
}

internal const val UPLOAD_CHANNEL = "11111111-1111-1111-1111-111111111111"

internal fun outgoingFile(
    id: Int,
    name: String = "holiday.mp4",
    size: Long = 1000,
    sent: Long = 0,
    state: OutgoingState = OutgoingState.Sending,
    parent: String? = null,
) = OutgoingFileView(
    "nonce$id",
    id.toULong(),
    MessageLink(communityId = null, conversation = Conversation.Channel(UPLOAD_CHANNEL), messageId = null),
    parent,
    name,
    size.toULong(),
    sent.toULong(),
    state,
)

internal fun failedState(retryable: Boolean) =
    OutgoingState.Failed(ErrorView(code = "FAILED", message = "no", retryable = retryable, retryAfterMs = null))

/** [UploadWatch] on a virtual clock. */
class UploadWatchTest {
    private val scope = TestScope()
    private val host = FakeUploadHost()
    private val watch = UploadWatch(host, scope, online = true, away = false, size = { "$it B" })

    private fun files(vararg files: OutgoingFileView, pending: Int = 0) {
        host.view = OutgoingView(pending.toUInt(), files.toList())
        watch.changed()
        scope.runCurrent()
    }

    private fun pass(ms: Long) {
        scope.advanceTimeBy(ms)
        scope.runCurrent()
    }

    private val title get() = watch.progress.value?.title

    @Test
    fun theServiceStartsOnlyOnLeavingWithFilesOnTheirWay() {
        watch.left()
        assertEquals(0, host.starts)
        watch.returned()
        files(outgoingFile(1, sent = 420))
        assertTrue("core is kept before leaving", host.sending)
        assertEquals(0, host.starts)
        watch.left()
        assertEquals(1, host.starts)
        files(outgoingFile(1, sent = 500))
        assertEquals("once", 1, host.starts)
        val notice = watch.progress.value!!
        assertEquals("Sending holiday.mp4", notice.title)
        assertEquals("50% · 500 B of 1000 B", notice.text)
        assertEquals("Sending files", notice.publicText)
        assertEquals("Cancel", notice.cancel)
        files()
        assertNull(watch.progress.value)
        assertEquals(false, host.sending)
        assertNull("sent says nothing", host.alert)
    }

    @Test
    fun severalFilesTotalAndTheBarDoesNotGoBack() {
        files(outgoingFile(1, sent = 900), outgoingFile(2, name = "b.txt", state = OutgoingState.Waiting, parent = "p"))
        assertEquals("Sending 2 files", title)
        assertEquals("45% · 900 B of 2000 B", watch.progress.value!!.text)
        assertEquals("Cancel all", watch.progress.value!!.cancel)
        assertNull("the oldest file's place", watch.progress.value!!.tap!!.parentMessageId)
        files(outgoingFile(2, name = "b.txt", parent = "p"))
        assertEquals("50% · 1000 B of 2000 B", watch.progress.value!!.text)
        assertEquals("p", watch.progress.value!!.tap!!.parentMessageId)
        files()
        files(outgoingFile(3))
        assertEquals("a new batch counts from nothing", "0% · 0 B of 1000 B", watch.progress.value!!.text)
    }

    @Test
    fun noNetworkWaitsThenGivesUpAfterTenMinutes() {
        files(outgoingFile(1, state = OutgoingState.Waiting))
        watch.left()
        watch.network(false)
        assertEquals("Waiting for a connection", watch.progress.value!!.text)
        pass(UploadWatch.OFFLINE_LIMIT_MS - 1)
        assertTrue(host.sending)
        assertNull(host.alert)
        pass(1)
        assertNull(watch.progress.value)
        assertEquals(false, host.sending)
        assertEquals("Couldn't send holiday.mp4", host.alert!!.title)
        assertEquals("Tap to open and retry", host.alert!!.text)
        assertEquals("Couldn't send files", host.alert!!.publicText)

        watch.network(true)
        assertNull("it goes on again", host.alert)
        assertTrue(host.sending)
        assertEquals("Sending holiday.mp4", title)
    }

    @Test
    fun theTenMinutesStartAgainWithEachLossOfTheNetwork() {
        files(outgoingFile(1, state = OutgoingState.Waiting))
        watch.left()
        watch.network(false)
        pass(UploadWatch.OFFLINE_LIMIT_MS - 1)
        watch.network(true)
        watch.network(false)
        pass(UploadWatch.OFFLINE_LIMIT_MS - 1)
        assertNull(host.alert)
    }

    @Test
    fun aRetryableFailureHasTimeToBecomeAWaitForTheNetwork() {
        files(outgoingFile(1))
        watch.left()
        files(outgoingFile(1, state = failedState(retryable = true)))
        assertTrue(host.sending)
        assertNull(host.alert)
        pass(UploadWatch.SETTLE_MS - 1)
        watch.network(false)
        files(outgoingFile(1, state = OutgoingState.Waiting))
        pass(UploadWatch.SETTLE_MS)
        assertNull(host.alert)
        assertEquals("Waiting for a connection", watch.progress.value!!.text)
    }

    @Test
    fun aRetryableFailureThatStaysEndsInTheNotice() {
        files(outgoingFile(1))
        watch.left()
        files(outgoingFile(1, state = failedState(retryable = true)))
        pass(UploadWatch.SETTLE_MS)
        assertNull(watch.progress.value)
        assertEquals(false, host.sending)
        assertEquals("Couldn't send holiday.mp4", host.alert!!.title)
        val posted = host.alerts.size
        files(outgoingFile(1, state = failedState(retryable = true)))
        assertEquals("said once", posted, host.alerts.size)
        files()
        assertNull("removed or signed out: withdrawn", host.alert)
    }

    @Test
    fun aRefusalIsSaidAtOnceAndOnlyWhenNothingElseIsOnItsWay() {
        files(outgoingFile(1), outgoingFile(2, name = "b.txt"))
        watch.left()
        files(outgoingFile(1, state = failedState(retryable = false)), outgoingFile(2, name = "b.txt"))
        assertNull(host.alert)
        assertEquals("Sending b.txt", title)
        files(outgoingFile(1, state = failedState(retryable = false)))
        assertEquals("Couldn't send holiday.mp4", host.alert!!.title)
    }

    @Test
    fun aFailureSeenOnScreenIsNotNotifiedLater() {
        files(outgoingFile(1, state = failedState(retryable = false)))
        watch.left()
        assertNull(host.alert)
        assertEquals(0, host.starts)
        assertEquals(false, host.sending)
    }

    @Test
    fun aTextOnlySendKeepsCoreFifteenSecondsInTheBackgroundWithNoService() {
        files(pending = 1)
        assertTrue(host.sending)
        watch.left()
        assertNull(watch.progress.value)
        pass(UploadWatch.TEXT_LIMIT_MS - 1)
        assertTrue(host.sending)
        pass(1)
        assertEquals(false, host.sending)
        assertEquals(0, host.starts)
        files(pending = 1)
        assertEquals("not extended", false, host.sending)
    }

    @Test
    fun aTextOnlySendThatSettlesLetsGoAtOnce() {
        files(pending = 1)
        watch.left()
        files()
        assertEquals(false, host.sending)
    }

    @Test
    fun androidsLimitPausesUntilTheAppIsOpened() {
        files(outgoingFile(1))
        watch.left()
        watch.timedOut()
        assertNull(watch.progress.value)
        assertEquals(false, host.sending)
        assertEquals("Upload paused", host.alert!!.title)
        assertEquals("Open Semaphore to continue", host.alert!!.text)
        files(outgoingFile(1, sent = 10))
        assertEquals("Upload paused", host.alert!!.title)
        watch.returned()
        assertNull(host.alert)
        assertTrue(host.sending)
        watch.left()
        assertEquals(2, host.starts)
    }

    @Test
    fun cancelAsksCoreForTheFilesTheNotificationShows() {
        val failed = outgoingFile(1, state = failedState(retryable = false))
        files(failed, outgoingFile(2, name = "b.txt"), outgoingFile(3, state = failedState(retryable = true)))
        assertEquals("Sending 2 files", title)
        watch.cancel()
        assertEquals("the one settling too, not the one waiting for Retry", listOf(listOf(2uL, 3uL)), host.cancelled)
    }

    @Test
    fun aRefusedStartPausesUntilTheAppIsOpened() {
        files(outgoingFile(1))
        host.refuse = true
        watch.left()
        assertNull(watch.progress.value)
        assertEquals(false, host.sending)
        assertEquals("Upload paused", host.alert!!.title)
        assertEquals("Open Semaphore to continue", host.alert!!.text)
        host.refuse = false
        watch.returned()
        assertNull(host.alert)
        assertTrue(host.sending)
        assertEquals("Sending holiday.mp4", title)
    }

    @Test
    fun aStartRefusedWhenTheNetworkComesBackLatePauses() {
        files(outgoingFile(1, state = OutgoingState.Waiting))
        watch.left()
        watch.network(false)
        pass(UploadWatch.OFFLINE_LIMIT_MS)
        host.refuse = true
        watch.network(true)
        assertEquals(2, host.starts)
        assertEquals(false, host.sending)
        assertEquals("Upload paused", host.alert!!.title)
    }

    @Test
    fun aRefusedStartWhileASendIsBeingPreparedPausesOnce() {
        val over = watch.composing(1)
        host.refuse = true
        watch.left()
        assertEquals(1, host.starts)
        assertEquals("Upload paused", host.alert!!.title)
        assertEquals(false, host.sending)
        over(null)
    }

    @Test
    fun aSendBeingPreparedCountsUntilItIsOver() {
        val over = watch.composing(1)
        watch.left()
        assertTrue(host.sending)
        assertEquals(1, host.starts)
        assertEquals("Sending files", title)
        // Core lists it before the composer lets go.
        files(outgoingFile(1), pending = 1)
        over(null)
        assertTrue(host.sending)
        assertEquals("Sending holiday.mp4", title)
        assertNull(host.alert)
    }

    @Test
    fun aSendThatFailsAwayIsSaidAndStaysUntilTheAppIsOpened() {
        val over = watch.composing(1)
        watch.left()
        over(UploadText.unsent(listOf("a.txt"), null))
        assertEquals(false, host.sending)
        assertNull(watch.progress.value)
        assertEquals("Couldn't send a.txt", host.alert!!.title)
        files()
        assertEquals("Couldn't send a.txt", host.alert!!.title)
        watch.returned()
        assertNull(host.alert)
    }

    @Test
    fun aSendThatFailsOnScreenLeavesNoNotice() {
        watch.composing(1)(UploadText.unsent(listOf("a.txt"), null))
        assertNull(host.alert)
        assertEquals(false, host.sending)
    }

    @Test
    fun aTextOnlySendBeingPreparedKeepsCoreFifteenSecondsWithNoService() {
        watch.composing(0)
        watch.left()
        assertTrue(host.sending)
        assertEquals(0, host.starts)
        pass(UploadWatch.TEXT_LIMIT_MS)
        assertEquals(false, host.sending)
    }

    @Test
    fun aSendNeverOverLetsGoInTheEnd() {
        watch.composing(1)
        watch.left()
        pass(UploadWatch.COMPOSE_LIMIT_MS - 1)
        assertTrue(host.sending)
        pass(1)
        assertEquals(false, host.sending)
        assertNull(watch.progress.value)
    }

    @Test
    fun signingOutForgetsTheSendBeingPreparedAndItsNotice() {
        val over = watch.composing(1)
        watch.left()
        watch.composing(0)(UploadText.unsent(emptyList(), null))
        watch.sessionEnded()
        assertNull(host.alert)
        assertEquals(false, host.sending)
        over(null)
    }

    @Test
    fun aNoticeAnEarlierProcessLeftIsWithdrawn() {
        files()
        assertEquals(listOf<UploadNotice?>(null), host.alerts)
    }

    @Test
    fun uploadingWhileAFileIsOnItsWayOrBeingPrepared() {
        assertEquals(false, watch.uploading())
        // A send of words only holds no file.
        val words = watch.composing(0)
        assertEquals(false, watch.uploading())
        words(null)
        val over = watch.composing(1)
        assertTrue(watch.uploading())
        over(null)
        files(outgoingFile(1, state = failedState(retryable = false)))
        assertEquals(false, watch.uploading())
        files(outgoingFile(1))
        assertTrue(watch.uploading())
    }
}
