// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.E2EE_ASKING
import app.semaphorechat.android.screens.E2eeActions
import app.semaphorechat.android.screens.E2eeAsking
import app.semaphorechat.android.screens.E2eeDeviceChoice
import app.semaphorechat.android.screens.E2eeDeviceRow
import app.semaphorechat.android.screens.E2eeDialog
import app.semaphorechat.android.screens.E2eeNoticeItem
import app.semaphorechat.android.screens.E2eeNotices
import app.semaphorechat.android.screens.E2eeOlderLine
import app.semaphorechat.android.screens.E2eeQuestionDialog
import app.semaphorechat.android.screens.E2eeRecoveryAction
import app.semaphorechat.android.screens.E2eeRecoveryBlock
import app.semaphorechat.android.screens.E2eeRecoveryButton
import app.semaphorechat.android.screens.E2eeSaid
import app.semaphorechat.android.screens.E2eeSecret
import app.semaphorechat.android.screens.E2eeSection
import app.semaphorechat.android.screens.E2eeSendOlder
import app.semaphorechat.android.screens.E2eeStartStage
import app.semaphorechat.android.screens.E2eeStateLine
import app.semaphorechat.android.screens.E2eeWay
import app.semaphorechat.android.screens.E2eeWayButton
import app.semaphorechat.android.screens.LONG_DEVICE_NAME
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.SessionItem
import app.semaphorechat.android.screens.SessionsActions
import app.semaphorechat.android.screens.SessionsModel
import app.semaphorechat.android.screens.SessionsScreen
import app.semaphorechat.android.screens.SignOutChoice
import app.semaphorechat.android.screens.SignOutDialog
import app.semaphorechat.android.screens.SignOutPhase
import app.semaphorechat.android.screens.TEST_E2EE_TEXT

private val words = TEST_E2EE_TEXT

/** Android's largest font size. */
@Composable
private fun LargestFont(content: @Composable () -> Unit) {
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f), content = content)
}

private fun session(id: String, name: String, current: Boolean = false) =
    SessionItem(id, name, "Active 5 minutes ago · 203.0.113.7", current)

private val SESSIONS = listOf(
    session("s1", "Pixel 8 · Semaphore Android", current = true),
    session("s2", "Firefox on Linux"),
    session("s3", "Semaphore Desktop on Windows"),
)

private val OLDER = E2eeSendOlder(words.sendOlder, "Firefox on Linux", sending = false)

private val LISTED = E2eeSection(
    text = words,
    reads = true,
    devices = listOf(
        E2eeDeviceRow("d2", "s2", listed = true, older = OLDER),
        E2eeDeviceRow("d3", "s3", listed = false, waiting = true),
        E2eeDeviceRow("d4", "gone", listed = true, older = OLDER),
    ),
)

private val WAITING = E2eeSection(
    text = words,
    state = E2eeStateLine("Waiting for your yes on another device", warning = false),
    ways = listOf(
        E2eeWayButton(E2eeWay.UseRecoveryKey, words.recoveryUse),
        E2eeWayButton(E2eeWay.StartOver, words.startOver),
    ),
)

private fun stopped(line: String, vararg ways: Pair<E2eeWay, String>, retry: Boolean = false) = E2eeSection(
    text = words,
    state = E2eeStateLine(line, warning = true),
    ways = ways.map { E2eeWayButton(it.first, it.second) },
    retry = retry,
)

@Composable
private fun Page(section: E2eeSection, sessions: List<SessionItem> = SESSIONS) =
    SessionsScreen(SessionsModel(Load.Ready(sessions)), SessionsActions(), {}, section, E2eeActions())

private val CHOICES = List(10) {
    E2eeDeviceChoice("c$it", if (it == 1) LONG_DEVICE_NAME else "Firefox on Linux ${it + 1}", "Active ${it + 2} days ago", thisDevice = false)
}

@Composable
private fun Dialog(dialog: E2eeDialog) = Page(WAITING.copy(dialog = dialog))

@Composable
private fun Question(asking: E2eeAsking) {
    Page(LISTED)
    E2eeQuestionDialog(asking, 0, E2eeActions())
}

private const val KEY = "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789"
private const val WHAT = "It brings your encrypted messages back if you lose all your devices."
private const val LOSS =
    "If you lose all your devices and your recovery key, nobody can bring these messages back for you. Keep a copy of anything important somewhere else."
private val SHOWN = E2eeDialog.KeyShown(1, E2eeSecret(KEY), replaces = false)

private fun button(action: E2eeRecoveryAction, label: String, busy: Boolean = false) = E2eeRecoveryButton(action, label, busy)
private val MAKE = button(E2eeRecoveryAction.Make, "Make a recovery key")
private val LATER = button(E2eeRecoveryAction.Later, "Later")
private val ADD_OLDER = button(E2eeRecoveryAction.AddOlder, "Add older messages from this device")
private val MAKE_NEW = button(E2eeRecoveryAction.MakeNew, "Make a new recovery key")
private val REMOVE_KEY = button(E2eeRecoveryAction.Remove, "Remove recovery key")

/** The section alone, without the other devices, so that it is on the first screen. */
@Composable
private fun Recovery(line: String, vararg buttons: E2eeRecoveryButton, warning: String? = null) = Page(
    E2eeSection(text = words, reads = true, recovery = E2eeRecoveryBlock(line, warning, buttons.toList())),
    SESSIONS.take(1),
)

@Composable
private fun KeyDialog(dialog: E2eeDialog) = Dialog(dialog)

private val LAST_DEVICE = SignOutPhase.Keys(
    warning = "This is your last device. If you sign out, your encrypted messages can't be opened again without your recovery key.",
    keep = "Sign out and keep this device's keys",
    delete = "Sign out and delete them",
    cancel = "Cancel",
)

@Composable
private fun SigningOut(phase: SignOutPhase) {
    Page(LISTED)
    SignOutDialog(phase, {}, {})
}

private const val LOST = "Your encrypted messages can't be brought back."
private const val LOST_WITH_KEY =
    "If you start over, your recovery key stops working and your encrypted messages can't be brought back."

val E2EE_STORIES: List<Story> = listOf(
    Story("e2ee-sessions-listed", ALL_STORY_SIZES) { Page(LISTED) },
    Story("e2ee-sessions-listed-large-font") { LargestFont { Page(LISTED) } },
    Story("e2ee-sessions-long-names") {
        Page(
            E2eeSection(
                text = words,
                reads = true,
                devices = listOf(
                    E2eeDeviceRow("d2", "s2", listed = true, note = "Keep this app open to send them faster.", older = E2eeSendOlder(words.sendingOlder, "", true)),
                    E2eeDeviceRow("d3", "s3", listed = false, waiting = true, busy = true),
                    E2eeDeviceRow("d4", "gone", listed = true, note = "Still being removed", busy = true),
                ),
            ),
            listOf(SESSIONS[0], session("s2", LONG_DEVICE_NAME), session("s3", LONG_DEVICE_NAME)),
        )
    },
    Story("e2ee-sessions-ten-devices") {
        Page(
            E2eeSection(text = words, reads = true, devices = List(9) { E2eeDeviceRow("d$it", "x$it", listed = true, older = OLDER) }),
            SESSIONS.take(1) + List(9) { session("x$it", "Device number ${it + 1}") },
        )
    },
    Story("e2ee-sessions-waiting") { Page(WAITING, SESSIONS.take(2)) },
    Story("e2ee-sessions-waiting-no-other") {
        Page(WAITING.copy(ways = listOf(E2eeWayButton(E2eeWay.StartOver, "I don't have my other devices"))), SESSIONS.take(1))
    },
    Story("e2ee-sessions-started-over") {
        Page(
            stopped(
                "Your encrypted chats were started over on another device. Not you? Change your password.",
                E2eeWay.ThatWasMe to "That was me",
                E2eeWay.StartOver to "It wasn't me",
            ),
            SESSIONS.take(1),
        )
    },
    Story("e2ee-sessions-disagree") {
        Page(
            stopped("Your devices don't agree.", E2eeWay.UseServerDevices to words.useServerDevices, E2eeWay.StartOver to words.startOver),
            SESSIONS.take(1),
        )
    },
    Story("e2ee-sessions-disagree-large-font") {
        LargestFont {
            Page(
                stopped("Your devices don't agree.", E2eeWay.UseServerDevices to words.useServerDevices, E2eeWay.StartOver to words.startOver),
                SESSIONS.take(1),
            )
        }
    },
    Story("e2ee-sessions-keys-missing") {
        Page(stopped("The encryption keys of this device are missing or damaged.", E2eeWay.SetUpAgain to words.setUpAgain), SESSIONS.take(1))
    },
    Story("e2ee-sessions-unreadable") {
        Page(stopped("This device can't read its encryption keys right now.", E2eeWay.SetUpAgain to words.setUpAgain, retry = true), SESSIONS.take(1))
    },
    Story("e2ee-sessions-older-needs-key") {
        Page(
            LISTED.copy(
                older = E2eeOlderLine("Some older messages aren't here yet. Type your recovery key again to get them.", false),
                ways = listOf(E2eeWayButton(E2eeWay.UseRecoveryKey, words.recoveryUse)),
            ),
        )
    },
    Story("e2ee-sessions-older-coming") { Page(LISTED.copy(older = E2eeOlderLine("Bringing your older messages back…", false))) },
    Story("e2ee-sessions-older-back") {
        Page(
            LISTED.copy(
                older = E2eeOlderLine(
                    "Your older messages are back. Remove devices you no longer have from the list below. Some messages couldn't be opened.",
                    true,
                ),
            ),
        )
    },
    Story("e2ee-sessions-list-loading") { SessionsScreen(SessionsModel(), SessionsActions(), {}, WAITING) },
    Story("e2ee-recover", ALL_STORY_SIZES) { Dialog(E2eeDialog.Recover()) },
    Story("e2ee-recover-typo") { Dialog(E2eeDialog.Recover(line = "That isn't a recovery key. Check for typos.")) },
    Story("e2ee-recover-replaced-large-font", ALL_STORY_SIZES) {
        LargestFont { Dialog(E2eeDialog.Recover(line = "This recovery key was replaced or belongs to another account.")) }
    },
    Story("e2ee-recover-busy") { Dialog(E2eeDialog.Recover(busy = true)) },
    Story("e2ee-choose") { Dialog(E2eeDialog.Choose(CHOICES)) },
    Story("e2ee-choose-picked-large-font") { LargestFont { Dialog(E2eeDialog.Choose(CHOICES, selected = "c0")) } },
    Story("e2ee-choose-kept") {
        Dialog(
            E2eeDialog.Choose(
                CHOICES.take(3).mapIndexed { i, it ->
                    if (i != 0) it else it.copy(
                        note = "This is this device before it was set up again. It still holds older messages, so choose another one.",
                        pickable = false,
                    )
                },
            ),
        )
    },
    Story("e2ee-start-checking") { Dialog(E2eeDialog.StartOver(E2eeStartStage.Checking)) },
    Story("e2ee-start-password", ALL_STORY_SIZES) { Dialog(E2eeDialog.StartOver(E2eeStartStage.Password(LOST))) },
    Story("e2ee-start-not-me") {
        Dialog(E2eeDialog.StartOver(E2eeStartStage.Password(LOST_WITH_KEY, line = "Wrong password"), notMe = true))
    },
    Story("e2ee-start-large-font") {
        LargestFont { Dialog(E2eeDialog.StartOver(E2eeStartStage.Password(LOST_WITH_KEY), notMe = true)) }
    },
    Story("e2ee-start-browser") { Dialog(E2eeDialog.StartOver(E2eeStartStage.Browser)) },
    Story("e2ee-start-failed") { Dialog(E2eeDialog.StartOver(E2eeStartStage.Failed("Couldn't do that. Try again."))) },
    Story("e2ee-set-up") { Dialog(E2eeDialog.SetUp(deletesKeys = false)) },
    Story("e2ee-set-up-deletes", ALL_STORY_SIZES) { Dialog(E2eeDialog.SetUp(deletesKeys = true, line = "Couldn't do that. Try again.")) },
    Story("e2ee-server-devices") {
        Dialog(E2eeDialog.ServerDevices(CHOICES.take(3).mapIndexed { i, it -> it.copy(thisDevice = i == 0) }))
    },
    Story("e2ee-server-devices-ten-large-font") {
        LargestFont { Dialog(E2eeDialog.ServerDevices(CHOICES, line = "This changed in the meantime. Check again.")) }
    },
    Story("e2ee-question", ALL_STORY_SIZES) { Question(E2EE_ASKING) },
    Story("e2ee-question-large-font", ALL_STORY_SIZES) { LargestFont { Question(E2EE_ASKING.copy(name = LONG_DEVICE_NAME)) } },
    Story("e2ee-question-saying") { Question(E2EE_ASKING.copy(saying = true, older = false)) },
    Story("e2ee-question-full") {
        Question(
            E2EE_ASKING.copy(
                phone = true,
                name = "Pixel 6",
                yes = null,
                olderLabel = null,
                warning = null,
                note = "You already have 10 devices. Sign one out first, in Settings, Sessions.",
                noteWarning = true,
                error = "Couldn't do that. Try again.",
            ),
        )
    },
    Story("e2ee-question-signed-out") {
        Question(
            E2eeAsking(
                device = "d",
                revision = 2,
                title = "Signed out",
                name = "Firefox on Linux",
                done = "Done",
                note = "That device is signed out. It's still on your device list and will be removed as soon as this device can. If it wasn't you, change your password.",
            ),
        )
    },
    Story("e2ee-recovery-none") { Recovery(WHAT, MAKE) },
    Story("e2ee-recovery-offer", ALL_STORY_SIZES) { Recovery(WHAT, MAKE, LATER, warning = LOSS) },
    Story("e2ee-recovery-offer-large-font") { LargestFont { Recovery(WHAT, MAKE, LATER.copy(busy = true), warning = LOSS) } },
    Story("e2ee-recovery-turning-on") { Recovery("Turning it on…") },
    Story("e2ee-recovery-saving") {
        Recovery("Adding your older messages. Keep this device until that's done.", MAKE_NEW, REMOVE_KEY)
    },
    Story("e2ee-recovery-on") { Recovery("Your recovery key is ready.", ADD_OLDER, MAKE_NEW, REMOVE_KEY) },
    Story("e2ee-recovery-some-missing") {
        Recovery("Some older messages aren't in it. Add them from a device that has them.", ADD_OLDER.copy(busy = true), MAKE_NEW, REMOVE_KEY)
    },
    Story("e2ee-recovery-elsewhere") { Recovery("You have a recovery key.", MAKE_NEW, REMOVE_KEY) },
    Story("e2ee-key-warning") { KeyDialog(E2eeDialog.KeyWarning(replaces = true, olderFirst = true)) },
    Story("e2ee-key-warning-large-font", ALL_STORY_SIZES) {
        LargestFont { KeyDialog(E2eeDialog.KeyWarning(replaces = true, olderFirst = true)) }
    },
    Story("e2ee-key-making") { KeyDialog(E2eeDialog.KeyMaking) },
    Story("e2ee-key-failed") { KeyDialog(E2eeDialog.KeyFailed("Still trying. You can close this.")) },
    Story("e2ee-key-shown", ALL_STORY_SIZES) { KeyDialog(SHOWN) },
    Story("e2ee-key-shown-replaces-large-font", ALL_STORY_SIZES) { LargestFont { KeyDialog(SHOWN.copy(replaces = true)) } },
    Story("e2ee-key-check", ALL_STORY_SIZES) { KeyDialog(E2eeDialog.KeyCheck(SHOWN)) },
    Story("e2ee-key-check-mismatch-large-font", ALL_STORY_SIZES) {
        LargestFont { KeyDialog(E2eeDialog.KeyCheck(SHOWN, line = "That doesn't match. Check what you wrote down.")) }
    },
    Story("e2ee-key-check-busy") { KeyDialog(E2eeDialog.KeyCheck(SHOWN, busy = true)) },
    Story("e2ee-key-sent") { KeyDialog(E2eeDialog.KeySent) },
    Story("e2ee-key-remove") { KeyDialog(E2eeDialog.KeyRemove("rk", olderFirst = false)) },
    Story("e2ee-key-remove-older-large-font", ALL_STORY_SIZES) {
        LargestFont { KeyDialog(E2eeDialog.KeyRemove("rk", olderFirst = true, line = "Couldn't do that. Try again.")) }
    },
    Story("e2ee-key-said") {
        E2eeNotices(
            emptyList(),
            listOf(
                E2eeSaid("This recovery key was not turned on. Don't keep it.", about = "a"),
                E2eeSaid("It was already sent. Keep what you wrote down.", about = "b"),
            ),
            {},
            {},
            {},
        )
    },
    Story("e2ee-sign-out-last-device", ALL_STORY_SIZES) { SigningOut(LAST_DEVICE) },
    Story("e2ee-sign-out-not-ready-large-font", ALL_STORY_SIZES) {
        LargestFont {
            SigningOut(LAST_DEVICE.copy(notReady = "Your recovery key isn't ready yet. Some older messages would be lost."))
        }
    },
    Story("e2ee-sign-out-sending") {
        SigningOut(
            LAST_DEVICE.copy(
                warning = "Older messages are still being sent to your other device.",
                busy = SignOutChoice.Keep,
            ),
        )
    },
    Story("e2ee-sign-out-failed") { SigningOut(LAST_DEVICE.copy(warning = null, line = "Couldn't delete this device's keys.")) },
    Story("e2ee-sign-out-deleting") { SigningOut(SignOutPhase.Deleting("Deleting this device's keys…")) },
    Story("e2ee-sign-out-deleting-again-large-font", ALL_STORY_SIZES) {
        LargestFont { SigningOut(SignOutPhase.Deleting("Deleting this device's keys…", "Try again")) }
    },
    Story("e2ee-sign-out-said") { SigningOut(SignOutPhase.Said("This device keeps its encryption keys.", "Done")) },
    Story("e2ee-notices") {
        E2eeNotices(
            listOf(
                E2eeNoticeItem("a", "Firefox on Linux can read your encrypted chats now"),
                E2eeNoticeItem("b", "Recovery key added. Not you? Remove it and change your password.", "See my devices", danger = true),
            ),
            listOf(E2eeSaid("Signed out of $LONG_DEVICE_NAME. It's still on your device list.")),
            {},
            {},
            {},
        )
    },
)
