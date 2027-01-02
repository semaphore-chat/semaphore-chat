// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

/**
 * The fixed words of the encrypted chats' screens. Every one is core's; the app hands them over
 * (this module's tests have their own copy).
 */
data class E2eeText(
    val rowAsk: String,
    val answer: String,
    val canRead: String,
    val sendOlder: String,
    val sendingOlder: String,
    val signedOutDevice: String,
    val remove: String,
    val recoveryUse: String,
    val recoveryType: String,
    val recoveryFull: String,
    val startOverTitle: String,
    val startOver: String,
    val startOverInBrowser: String,
    val wasntMeDo: String,
    val setUpAgain: String,
    val setUpAgainAsk: String,
    val setUpAgainDeletes: String,
    val useServerDevices: String,
    val useServerDevicesAsk: String,
    val tryAgain: String,
    val cancel: String,
    val done: String,
    val password: String,
    val checking: String,
    val recoveryKey: String,
    val recoveryMake: String,
    val recoveryMakeNew: String,
    val recoveryReplaces: String,
    val recoveryOlderFirst: String,
    val recoveryWriteDown: String,
    val recoveryHouseKey: String,
    val recoveryWroteIt: String,
    val recoveryCheck: String,
    val recoverySent: String,
    val recoveryRemoveAsk: String,
    val removeRecoveryKey: String,
    val copy: String,
    val back: String,
)

/** One way out of a state this device can't go on in, in core's order. */
enum class E2eeWay { UseRecoveryKey, StartOver, ThatWasMe, UseServerDevices, SetUpAgain }

data class E2eeWayButton(val way: E2eeWay, val label: String, val busy: Boolean = false)

data class E2eeStateLine(val text: String, val warning: Boolean)

/** What this device says about its own older messages; [closable] once they are back. */
data class E2eeOlderLine(val text: String, val closable: Boolean)

/** "Send older messages to this device", or that they are on their way. */
data class E2eeSendOlder(val label: String, val spoken: String, val sending: Boolean)

/** A device of mine that is on the list, or waits to be, and is not this one. */
data class E2eeDeviceRow(
    val id: String,
    val sessionId: String?,
    /** On the list: it can read my encrypted chats. */
    val listed: Boolean,
    /** It waits for a yes or a no. */
    val waiting: Boolean = false,
    val note: String? = null,
    val older: E2eeSendOlder? = null,
    /** A tap on it is under way. */
    val busy: Boolean = false,
    /** It is being taken off the list. */
    val removing: Boolean = false,
)

/** A device as a dialog lists it: its whole name, and what else tells it apart. */
data class E2eeDeviceChoice(
    val id: String,
    val name: String,
    val detail: String? = null,
    val thisDevice: Boolean = false,
    val note: String? = null,
    val pickable: Boolean = true,
)

sealed interface E2eeStartStage {
    data object Checking : E2eeStartStage

    /** [lost]: what would be lost, where anything would. */
    data class Password(val lost: String?, val line: String? = null, val busy: Boolean = false) : E2eeStartStage
    data object Browser : E2eeStartStage
    data class Failed(val line: String) : E2eeStartStage
}

/** A new recovery key, as it is to be written down. Nothing prints it. */
class E2eeSecret(private val value: String) {
    fun reveal(): String = value
    override fun toString() = "E2eeSecret(..)"
}

/** What can be done with the recovery key from the page. */
enum class E2eeRecoveryAction { Make, Later, AddOlder, MakeNew, Remove }

data class E2eeRecoveryButton(val action: E2eeRecoveryAction, val label: String, val busy: Boolean = false)

/** "Recovery key" on the page: where it stands and what can be done. [warning]: with the offer. */
data class E2eeRecoveryBlock(
    val line: String,
    val warning: String? = null,
    val buttons: List<E2eeRecoveryButton> = emptyList(),
)

/** A dialog the person opened. */
sealed interface E2eeDialog {
    data class Recover(val line: String? = null, val busy: Boolean = false) : E2eeDialog

    /** The list is full: which device to take off. */
    data class Choose(val devices: List<E2eeDeviceChoice>, val selected: String? = null) : E2eeDialog
    data class StartOver(val stage: E2eeStartStage, val notMe: Boolean = false) : E2eeDialog
    data class SetUp(val deletesKeys: Boolean, val line: String? = null, val busy: Boolean = false) : E2eeDialog
    data class ServerDevices(
        val devices: List<E2eeDeviceChoice>,
        val line: String? = null,
        val busy: Boolean = false,
        val doubt: String = "",
        val rest: Long = 0,
    ) : E2eeDialog

    /** What making a new recovery key costs, said before it is made. */
    data class KeyWarning(val replaces: Boolean, val olderFirst: Boolean) : E2eeDialog

    /** The key is being made. */
    data object KeyMaking : E2eeDialog

    /** No key was made. */
    data class KeyFailed(val line: String) : E2eeDialog

    /** The new key. [draft] is core's number for it. */
    data class KeyShown(val draft: Long, val key: E2eeSecret, val replaces: Boolean, val rest: Long = 0) : E2eeDialog

    /** Its last two groups are typed back; [shown] is the step to go back to. */
    data class KeyCheck(val shown: KeyShown, val line: String? = null, val busy: Boolean = false) : E2eeDialog

    /** It was sent, and the server's answer is not known. */
    data object KeySent : E2eeDialog

    /** "Remove your recovery key?", for the key [id]. */
    data class KeyRemove(
        val id: String,
        val olderFirst: Boolean,
        val line: String? = null,
        val busy: Boolean = false,
        val rest: Long = 0,
    ) : E2eeDialog
}

/** What encrypted chats add to Settings > Sessions. Null where the server has them off. */
data class E2eeSection(
    val text: E2eeText,
    /** This device is on the list. */
    val reads: Boolean = false,
    val state: E2eeStateLine? = null,
    val older: E2eeOlderLine? = null,
    val retry: Boolean = false,
    val ways: List<E2eeWayButton> = emptyList(),
    val devices: List<E2eeDeviceRow> = emptyList(),
    val dialog: E2eeDialog? = null,
    val recovery: E2eeRecoveryBlock? = null,
    /** Core's names for screen readers of a row's buttons. */
    val answerFor: (String) -> String = { it },
    val sendOlderTo: (String) -> String = { it },
    val sendingOlderTo: (String) -> String = { it },
)

/** "New sign-in. Is this you?". A button is drawn when its words are there. */
data class E2eeAsking(
    val device: String,
    val revision: Long,
    val title: String,
    val name: String,
    val signedIn: String? = null,
    val phone: Boolean = false,
    val warning: String? = null,
    val olderLabel: String? = null,
    val olderHint: String? = null,
    /** The switch's value. */
    val older: Boolean = true,
    val yes: String? = null,
    val no: String? = null,
    val done: String? = null,
    val note: String? = null,
    val noteWarning: Boolean = false,
    val error: String? = null,
    val saying: Boolean = false,
    val refusing: Boolean = false,
)

/** Something core tells; a [danger] one stays until it is closed. */
data class E2eeNoticeItem(val key: String, val text: String, val action: String? = null, val danger: Boolean = false)

/** How a tap went, where no dialog is there to say it. */
data class E2eeSaid(val text: String, val danger: Boolean = true, val about: String = "")

class E2eeActions(
    val onAnswer: (String) -> Unit = {},
    val onSendOlder: (String) -> Unit = {},
    /** Removes a listed device that has no session left. */
    val onRemove: (String) -> Unit = {},
    val onWay: (E2eeWay) -> Unit = {},
    val onRetry: () -> Unit = {},
    val onOlderSeen: () -> Unit = {},
    val onClose: () -> Unit = {},
    /** True: the key was taken, and the field is emptied; false: it stays, to be mended. */
    val onRecover: (String) -> Boolean = { false },
    val onChoose: (String) -> Unit = {},
    val onRemoveAndRecover: () -> Unit = {},
    /** True: the password was taken, and the field is emptied. */
    val onStartOver: (String) -> Boolean = { false },
    val onSetUp: () -> Unit = {},
    val onUseServerDevices: (String) -> Unit = {},
    val onYes: (String, Long) -> Unit = { _, _ -> },
    val onNo: (String) -> Unit = {},
    val onCloseQuestion: (String, Long) -> Unit = { _, _ -> },
    val onOlder: (Boolean) -> Unit = {},
    val onRecovery: (E2eeRecoveryAction) -> Unit = {},
    /** "Make" on the warning. */
    val onMakeKey: () -> Unit = {},
    val onCopyKey: (E2eeSecret) -> Unit = {},
    val onWroteKey: () -> Unit = {},
    val onBackToKey: () -> Unit = {},
    val onConfirmKey: (String) -> Unit = {},
    val onRemoveKey: () -> Unit = {},
)
