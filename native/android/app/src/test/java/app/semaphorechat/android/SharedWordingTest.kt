// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.InstanceInviteStatus
import app.semaphorechat.android.screens.InviteStatus
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.FriendsText
import app.semaphorechat.android.screens.InboxTab
import app.semaphorechat.android.screens.InboxText
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.FriendsTab as CoreFriendsTab
import uniffi.semaphore.InboxTab as CoreInboxTab
import uniffi.semaphore.friendsAddIdleText
import uniffi.semaphore.friendsEmptyWords
import uniffi.semaphore.friendsNoMatch
import uniffi.semaphore.friendsSearchPlaceholder
import uniffi.semaphore.inboxEmptyWords
import uniffi.semaphore.inboxFailedTitle
import uniffi.semaphore.usedUpLabel

/** `:screens` has no bindings, so its copies of core's words are pinned to them here. */
class SharedWordingTest {
    @Test
    fun theScreensSayWhatCoreSays() {
        assertEquals(usedUpLabel(), InviteStatus.UsedUp.label)
        assertEquals(usedUpLabel(), InstanceInviteStatus.UsedUp.label)
    }

    @Test
    fun theInboxAndFriendsSayWhatCoreSays() {
        val inbox = listOf(
            InboxTab.All to CoreInboxTab.ALL,
            InboxTab.Messages to CoreInboxTab.MESSAGES,
            InboxTab.Mentions to CoreInboxTab.MENTIONS,
        )
        for ((tab, core) in inbox) {
            val words = inboxEmptyWords(core)
            assertEquals(words.title, InboxText.emptyTitle(tab))
            assertEquals(words.body, InboxText.emptyBody(tab))
            assertEquals(inboxFailedTitle(core), app.semaphorechat.android.screens.inboxFailedTitle(tab))
        }
        val friends = listOf(
            FriendsTab.Online to CoreFriendsTab.ONLINE,
            FriendsTab.All to CoreFriendsTab.ALL,
            FriendsTab.Pending to CoreFriendsTab.PENDING,
            FriendsTab.Blocked to CoreFriendsTab.BLOCKED,
        )
        for ((tab, core) in friends) {
            val words = friendsEmptyWords(core)
            assertEquals(words.title, FriendsText.emptyTitle(tab))
            assertEquals(words.body, FriendsText.emptyBody(tab))
            assertEquals(friendsSearchPlaceholder(core), FriendsText.searchPlaceholder(tab))
        }
        assertEquals(friendsNoMatch(" zz "), FriendsText.noMatch(" zz "))
        assertEquals(friendsAddIdleText(), FriendsText.ADD_IDLE)
    }

    @Test
    fun countsAreCores() {
        assertEquals("1M", countLabel(1_000_000))
        assertEquals("1.2M", countLabel(1_200_000))
        assertEquals("999,999", countLabel(999_999))
    }
}
