package app.semaphorechat.android

/** Text for the screen only, such as a sign-in code's digits: its text form doesn't show it. */
data class PrivateText(val text: String) {
    override fun toString(): String = "<private>"
}
