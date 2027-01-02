// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

/** Core's words as the app hands them over; this module's tests don't load core. */
val TEST_E2EE_TEXT = E2eeText(
    rowAsk = "Is this you?",
    answer = "Answer",
    canRead = "Can read your encrypted chats",
    sendOlder = "Send older messages to this device",
    sendingOlder = "Sending older messages",
    signedOutDevice = "Signed-out device",
    remove = "Remove",
    recoveryUse = "Use your recovery key",
    recoveryType = "Type your recovery key",
    recoveryFull = "You already have 10 devices. Choose one you no longer have to remove it.",
    startOverTitle = "Start over?",
    startOver = "Start over",
    startOverInBrowser = "Start over in your browser, then say yes to this device there.",
    wasntMeDo = "Change your password first. Then start over, so that nobody else can read new messages.",
    setUpAgain = "Set up again",
    setUpAgainAsk = "This device gets new keys. Say yes to it on another device, or use your recovery key.",
    setUpAgainDeletes = "This deletes the encryption keys on this device. Messages only this device can open are lost.",
    useServerDevices = "Use the devices the server has now",
    useServerDevicesAsk = "Check that you know every device on your list. Someone who runs the server could have added one.",
    tryAgain = "Try again",
    cancel = "Cancel",
    done = "Done",
    password = "Password",
    checking = "Checking",
    recoveryKey = "Recovery key",
    recoveryMake = "Make a recovery key",
    recoveryMakeNew = "Make a new recovery key",
    recoveryReplaces = "Your old recovery key will stop working. An old copy of the server's data still opens with it.",
    recoveryOlderFirst = "Some older messages aren't here yet. Type your recovery key first, or you may lose them.",
    recoveryWriteDown = "Write this down and keep it somewhere safe. It's shown only once.",
    recoveryHouseKey = "Keep it like a house key. Whoever finds it and can get into your account can read your encrypted messages.",
    recoveryWroteIt = "I wrote it down",
    recoveryCheck = "Type the last two groups.",
    recoverySent = "It was already sent. Keep what you wrote down.",
    recoveryRemoveAsk = "Remove your recovery key? If you lose all your devices, your encrypted messages can't be brought back.",
    removeRecoveryKey = "Remove recovery key",
    copy = "Copy",
    back = "Back",
)

internal const val LONG_DEVICE_NAME = "Alexandria's very old work laptop in the back office · Semaphore Desktop on Windows 11"

internal val E2EE_ASKING = E2eeAsking(
    device = "d-new",
    revision = 1,
    title = "New sign-in. Is this you?",
    name = "Semaphore Desktop on Windows",
    signedIn = "Signed in just now",
    warning = "Say yes only if you're signing in right now. It will be able to read your encrypted messages.",
    olderLabel = "Show older messages too",
    olderHint = "Your encrypted messages from before today",
    yes = "Yes, that's me",
    no = "No, sign it out",
)
