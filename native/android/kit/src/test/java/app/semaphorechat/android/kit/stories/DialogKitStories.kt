// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.ConfirmPhrase
import app.semaphorechat.android.kit.ConfirmTone
import app.semaphorechat.android.kit.Dialog
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField

private val none: () -> Unit = {}

/** The screen a dialog covers: a heading and rows, so the scrim has something to dim. */
@Composable
private fun Under() {
    Column(Modifier.fillMaxSize().padding(Tokens.Space.Md), verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(Tokens.Space.Sm)) {
        Text("Launch crew")
        ListRow("Sam", secondary = "@sam")
        ListRow("Noor", secondary = "@noor")
        ListRow("Diego", secondary = "@diego")
    }
}

@Composable
private fun Confirm(
    title: String = "Leave Launch crew?",
    description: String = "You'll stop getting its messages, and you can't rejoin until someone adds you back.",
    busy: Boolean = false,
    error: String? = null,
    tone: ConfirmTone = ConfirmTone.Destructive,
    confirmLabel: String = "Leave group",
    phrase: ConfirmPhrase? = null,
) {
    Under()
    ConfirmDialog(
        open = true,
        title = title,
        description = description,
        confirmLabel = confirmLabel,
        onConfirm = none,
        onCancel = none,
        busy = busy,
        error = error,
        tone = tone,
        phrase = phrase,
    )
}

/** Delete a community: its name typed before the button works. */
@Composable
private fun Typed(typed: String, busy: Boolean = false, error: String? = null, name: String = "Lumen Studio") = Confirm(
    title = "Delete $name?",
    description = "This deletes it for everyone: its channels, messages, roles and files. It can't be undone.",
    confirmLabel = "Delete community",
    busy = busy,
    error = error,
    phrase = ConfirmPhrase(name, typed, {}, label = "Community name"),
)

val DIALOG_KIT_STORIES: List<Story> = listOf(
    Story("kit-dialog-confirm") { Confirm() },
    Story("kit-dialog-confirm-busy") { Confirm(busy = true) },
    Story("kit-dialog-confirm-typed") { Typed("") },
    Story("kit-dialog-confirm-typed-wrong") { Typed("lumen") },
    Story("kit-dialog-confirm-typed-matched") { Typed("Lumen Studio") },
    Story("kit-dialog-confirm-typed-busy") { Typed("Lumen Studio", busy = true) },
    Story("kit-dialog-confirm-typed-failed") { Typed("Lumen Studio", error = "Couldn't delete the community. Try again.") },
    Story("kit-dialog-confirm-typed-long") {
        Typed("", name = "The Very Long Named Community Of People Who Like Naming Things At Great Length")
    },
    Story("kit-dialog-confirm-failed") { Confirm(error = "Couldn't leave the group. Try again.") },
    Story("kit-dialog-confirm-neutral") {
        Confirm(title = "Mark everything read?", description = "Every mention in your inbox is marked read.", tone = ConfirmTone.Neutral, confirmLabel = "Mark all read")
    },
    Story("kit-dialog-confirm-long") {
        Confirm(
            title = "Leave Launch crew with a name long enough that it never fits on one line of a phone?",
            description = "You'll stop getting its messages, and you can't rejoin until someone adds you back. " +
                "Everyone else keeps the history, and you keep none of what comes next.",
            error = "Couldn't leave the group, because the server could not be reached from here. Try again.",
        )
    },
    Story("kit-dialog-with-content") {
        Under()
        Dialog(open = true, onClose = none, title = "Rename group", description = "Everyone in the group sees the new name.", content = {
            TextField("Launch crew", {}, label = "Group name")
        }) {
            Button("Cancel", onClick = none, variant = ButtonVariant.Ghost, fullWidth = true)
            Button("Save name", onClick = none, variant = ButtonVariant.Primary, fullWidth = true)
        }
    },
    Story("kit-dialog-over-sheet") {
        Under()
        Sheet(open = true, onClose = none, title = "Members") {
            ListRow("Sam", secondary = "@sam")
            ListRow("Noor", secondary = "@noor")
            Button("Leave group", onClick = none, variant = ButtonVariant.QuietDanger, fullWidth = true)
        }
        ConfirmDialog(
            open = true,
            title = "Leave Launch crew?",
            description = "You'll stop getting its messages, and you can't rejoin until someone adds you back.",
            confirmLabel = "Leave group",
            onConfirm = none,
            onCancel = none,
        )
    },
)
