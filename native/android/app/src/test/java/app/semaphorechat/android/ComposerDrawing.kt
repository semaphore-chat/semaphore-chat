package app.semaphorechat.android

/**
 * Send as the screen does it: the field then draws the cleared value on the next frame
 * (`ComposerField`'s `onShown`), after which the keyboard's changes count again. The flow tests have
 * no field, so they report the frame themselves before typing on.
 */
internal fun ComposerStore.sendAndDraw() {
    send()
    fieldShows(draft)
}
