package app.semaphorechat.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import uniffi.semaphore.CodeSignInStep

class PrivateTextTest {
    @Test
    fun aLoggedStepDoesNotShowTheDigits() {
        val step: CodeSignInStep = CodeSignInStep.Waiting("chat.example.com", PrivateText("482 913"))
        assertFalse(step.toString(), step.toString().contains("482"))
        assertEquals("482 913", (step as CodeSignInStep.Waiting).digits.text)
    }
}
