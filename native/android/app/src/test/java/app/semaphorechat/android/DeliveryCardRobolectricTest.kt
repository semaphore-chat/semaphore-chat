// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.content.Context
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import app.semaphorechat.android.screens.DeliveryCard
import app.semaphorechat.android.screens.DistributorOption
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PushHelpText
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/** The status card on a page that stays open while "Notifications on this phone" is switched. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class DeliveryCardRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Before
    fun freshState() {
        rule.activity.getSharedPreferences(PrefsPushStore.PREFS, Context.MODE_PRIVATE).edit().clear().commit()
    }

    @Test
    fun theCardFollowsTheSwitch() {
        var card: Load<DeliveryCard> = Load.Loading
        rule.setContent {
            card = rememberDeliveryCard { context ->
                PushFacts(
                    notificationsAllowed = true,
                    installed = listOf(DistributorOption("org.example.a", "A")),
                    saved = "org.example.a",
                    pushEnabled = true,
                    accepted = true,
                    phoneOff = PrefsPushStore(context).phoneOff,
                )
            }
        }
        fun title() = (card as? Load.Ready)?.value?.title
        rule.waitForIdle()
        assertEquals(PushHelpText.pushOn("A"), title())
        rule.runOnUiThread { PushController.setPhoneNotifications(rule.activity, false) }
        rule.waitForIdle()
        assertEquals(PushHelpText.PHONE_OFF_TITLE, title())
        rule.runOnUiThread { PushController.setPhoneNotifications(rule.activity, true) }
        rule.waitForIdle()
        assertEquals(PushHelpText.pushOn("A"), title())
        assertEquals(false, PrefsPushStore(rule.activity).phoneOff)
    }
}
