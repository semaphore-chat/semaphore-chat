// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import java.util.concurrent.CyclicBarrier
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Two changes to the stack at once, from two threads (AppModel's collectors run on several): both
 * land, whichever goes first. CommunitySettingsNavJvmTest's kick timed out on CI when the settings'
 * close, computed from the stack before the list's reset, was written over it: the user was left on
 * the removed community.
 */
class NavigatorConcurrencyTest {
    private fun race(rounds: Int, setUp: Navigator.() -> Unit, a: Navigator.() -> Unit, b: Navigator.() -> Unit, check: (Navigator) -> Unit) {
        val navigator = Navigator(Route.Start)
        val barrier = CyclicBarrier(2)
        repeat(rounds) { round ->
            navigator.setUp()
            val other = thread {
                barrier.await()
                navigator.b()
            }
            barrier.await()
            navigator.a()
            other.join()
            try {
                check(navigator)
            } catch (failure: AssertionError) {
                throw AssertionError("round $round: ${failure.message}", failure)
            }
        }
    }

    @Test
    fun aKicksSettingsCloseAndTheListsResetBothLand() = race(
        rounds = 20_000,
        setUp = {
            reset(Route.Community("c-lumen"))
            openCommunitySettings("c-lumen")
            openCommunitySection("c-lumen", CommunitySection.Invites)
        },
        // The notice's handler, and the list's moving on from the community it took away.
        a = { closeCommunitySettings("c-lumen") },
        b = { if (community == "c-lumen") reset(Route.Community("c-trail")) },
        check = { assertEquals(listOf(Route.Community("c-trail")), it.stack.value) },
    )

    @Test
    fun twoPushesAtOnceBothLand() = race(
        rounds = 20_000,
        setUp = { reset(Route.Community("c1")) },
        a = { push(Route.Channel("c1", "general")) },
        b = { push(Route.Settings()) },
        check = { assertEquals(3, it.stack.value.size) },
    )

    @Test
    fun friendsOpenedAsTheirConversationGoesBothLand() = race(
        rounds = 20_000,
        setUp = {
            reset(Route.Inbox)
            openDm("dm-ava")
        },
        // The inbox's Friends entry, and a removal notice closing the conversation it was over.
        a = { openFriends() },
        b = { closeDm("dm-ava") },
        check = { assertEquals(listOf(Route.Inbox, Route.Friends), it.stack.value) },
    )
}
