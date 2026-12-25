package app.semaphorechat.android

import androidx.compose.ui.text.input.TextFieldValue

/**
 * Send as the screen does it: the field then draws the cleared value on the next frame
 * (`ComposerField`'s `onShown`), after which the keyboard's changes count again. The flow tests have
 * no field, so they report the frame themselves before typing on.
 */
internal fun ComposerStore.sendAndDraw() {
    send()
    fieldShows(draft)
}

/**
 * The reader types: by then the field has drawn what the store set last (a draft that came back, an
 * edit's words), after which what it says counts.
 */
internal fun ComposerStore.userTypes(value: TextFieldValue) {
    fieldShows(draft)
    onDraftChange(value)
}
