// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import android.text.InputType
import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentDataType
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDataType
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.VisualTransformation
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens

/**
 * What a field holds, for Android Autofill and password managers: they offer a saved username or
 * password, suggest a strong new one, and offer to save it. Plain Compose `ContentType`s.
 */
enum class TextFieldContent(internal val autofill: ContentType) {
    /** A sign-in or new account's username. */
    Username(ContentType.Username),
    /** A saved password, to sign in with. */
    Password(ContentType.Password),
    /** A password being chosen (a new account, a reset): suggest one, and offer to save it. */
    NewPassword(ContentType.NewPassword),
    Email(ContentType.EmailAddress),
}

/** The web kit's text field types, as Android keyboards. */
enum class TextFieldType(val keyboard: KeyboardType) {
    Text(KeyboardType.Text),
    Password(KeyboardType.Password),
    Email(KeyboardType.Email),
    Search(KeyboardType.Text),
    Url(KeyboardType.Uri),
    Number(KeyboardType.Number),
    /** A code read off another screen: capitals, shown in groups of four with a dash between. */
    Code(KeyboardType.Ascii),
}

/** `KXRTWMPB` shown as `KXRT-WMPB`: the dash is drawn, not typed, so the cursor stays put. */
private val InFours = VisualTransformation { text ->
    val dashes = { letters: Int -> if (letters == 0) 0 else (letters - 1) / 4 }
    TransformedText(
        AnnotatedString(text.text.chunked(4).joinToString("-")),
        object : OffsetMapping {
            override fun originalToTransformed(offset: Int) = offset + dashes(offset)
            override fun transformedToOriginal(offset: Int) = offset - offset / 5
        },
    )
}

/** `field` for forms, `round` for search and the composer. */
enum class TextFieldShape { Field, Round }

/**
 * A labelled one-line text field (the web kit's `TextField`): the [label] above (or only for
 * accessibility with [labelHidden]), the box in the stand-out fill, then the [error] in the
 * danger colour or the [helper]. A required field marks its label.
 */
@Composable
fun TextField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    helper: String? = null,
    error: String? = null,
    /** False when the caller shows [helper]/[error] itself (e.g. under a row of fields). */
    showNote: Boolean = true,
    required: Boolean = false,
    enabled: Boolean = true,
    labelHidden: Boolean = false,
    shape: TextFieldShape = TextFieldShape.Field,
    type: TextFieldType = TextFieldType.Text,
    startIcon: ImageVector? = null,
    imeAction: ImeAction = ImeAction.Default,
    onImeAction: (() -> Unit)? = null,
    /** More than one: a multi-line field that shows this many lines (the web's `rows`). */
    lines: Int = 1,
    /** With it, the caller moves focus here (the emoji picker's search on open). */
    focusRequester: FocusRequester? = null,
    /** What the field holds, for Autofill (a credential field); none for anything else. */
    contentType: TextFieldContent? = null,
    /** For a [TextFieldType.Password] field: show the text instead of the dots. */
    visible: Boolean = false,
    /** A control after the input, inside the box (the [PasswordField]'s reveal toggle). */
    endControl: (@Composable () -> Unit)? = null,
    /**
     * [TextFieldType.Code]: what the caller keeps of a typed text. With it the cursor stays where
     * it was typed when letters are dropped.
     */
    clean: (String) -> String = { it },
) {
    val palette = Kit.palette
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val boxShape = if (shape == TextFieldShape.Round) CircleShape else RoundedCornerShape(Tokens.Radius.Field)
    val edge = when {
        error != null -> palette.danger
        focused -> palette.focus
        else -> Color.Transparent
    }
    // A code is compared letter by letter with another screen: one step larger.
    val text = if (type == TextFieldType.Code) {
        kitTextStyle(TextVariant.Title).copy(fontFeatureSettings = "tnum")
    } else {
        kitTextStyle(TextVariant.Body)
    }
    Column(
        modifier = modifier.fillMaxWidth().alpha(if (enabled) 1f else Tokens.State.Disabled),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        if (!labelHidden) {
            BasicText(
                text = if (required) "$label *" else label,
                style = kitTextStyle(TextVariant.Meta).copy(
                    color = palette.textSecondary,
                    fontWeight = Tokens.Text.BodyStrong.weight,
                ),
            )
        }
        val inputModifier = Modifier
            .fillMaxWidth()
            .then(if (focusRequester != null) Modifier.focusRequester(focusRequester) else Modifier)
            .semantics {
                contentDescription = label
                if (required) stateDescription = KitText.REQUIRED
                if (error != null) error(error)
                if (contentType != null) {
                    this.contentType = contentType.autofill
                } else if (type == TextFieldType.Password || type == TextFieldType.Code) {
                    // No hint is not enough: a password-type field would still be guessed at.
                    this.contentDataType = ContentDataType.None
                }
            }
        val box: @Composable (@Composable () -> Unit) -> Unit = { inner ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = Kit.density.controlLg)
                    .clip(boxShape)
                    .background(palette.standOutFill(Kit.surface))
                    .border(Tokens.Border.Selected, edge, boxShape)
                    .padding(horizontal = Tokens.Space.Lg),
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                verticalAlignment = if (lines > 1) Alignment.Top else Alignment.CenterVertically,
            ) {
                if (startIcon != null) {
                    Icon(startIcon, contentDescription = null, tint = palette.textDim, modifier = Modifier.size(Tokens.Icon.Md))
                }
                Box(modifier = Modifier.weight(1f).padding(vertical = Tokens.Space.Sm)) {
                    if (value.isEmpty() && placeholder != null) {
                        BasicText(text = placeholder, style = text.copy(color = palette.textDim), maxLines = 1)
                    }
                    inner()
                }
                endControl?.invoke()
            }
        }
        if (type == TextFieldType.Code) {
            CodeInput(value, onValueChange, clean) { shown, change ->
                BasicTextField(
                    value = shown,
                    onValueChange = change,
                    enabled = enabled,
                    singleLine = lines <= 1,
                    minLines = lines.coerceAtLeast(1),
                    maxLines = if (lines <= 1) 1 else lines * 2,
                    textStyle = text.copy(color = palette.text),
                    cursorBrush = SolidColor(palette.accent),
                    keyboardOptions = if (type == TextFieldType.Url) {
                        // A host is neither a sentence nor a word: no auto-capitalisation, no autocorrect.
                        KeyboardOptions(
                            keyboardType = type.keyboard,
                            imeAction = imeAction,
                            autoCorrectEnabled = false,
                            capitalization = KeyboardCapitalization.None,
                        )
                    } else if (type == TextFieldType.Code) {
                        // Letters off another screen: capitals. [CodeInput] stops guessing and learning.
                        KeyboardOptions(
                            keyboardType = type.keyboard,
                            imeAction = imeAction,
                            autoCorrectEnabled = false,
                            capitalization = KeyboardCapitalization.Characters,
                        )
                    } else {
                        KeyboardOptions(keyboardType = type.keyboard, imeAction = imeAction)
                    },
                    keyboardActions = if (onImeAction != null) {
                        KeyboardActions(onAny = { onImeAction() })
                    } else {
                        KeyboardActions.Default
                    },
                    visualTransformation = if (type == TextFieldType.Password && !visible) {
                        PasswordVisualTransformation()
                    } else if (type == TextFieldType.Code) {
                        InFours
                    } else {
                        VisualTransformation.None
                    },
                    interactionSource = interaction,
                    modifier = inputModifier,
                    decorationBox = box,
                )
            }
        } else {
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                enabled = enabled,
                singleLine = lines <= 1,
                minLines = lines.coerceAtLeast(1),
                maxLines = if (lines <= 1) 1 else lines * 2,
                textStyle = text.copy(color = palette.text),
                cursorBrush = SolidColor(palette.accent),
                keyboardOptions = if (type == TextFieldType.Url) {
                    // A host is neither a sentence nor a word: no auto-capitalisation, no autocorrect.
                    KeyboardOptions(
                        keyboardType = type.keyboard,
                        imeAction = imeAction,
                        autoCorrectEnabled = false,
                        capitalization = KeyboardCapitalization.None,
                    )
                } else if (type == TextFieldType.Code) {
                    // Letters off another screen: capitals. [CodeInput] stops guessing and learning.
                    KeyboardOptions(
                        keyboardType = type.keyboard,
                        imeAction = imeAction,
                        autoCorrectEnabled = false,
                        capitalization = KeyboardCapitalization.Characters,
                    )
                } else {
                    KeyboardOptions(keyboardType = type.keyboard, imeAction = imeAction)
                },
                keyboardActions = if (onImeAction != null) {
                    KeyboardActions(onAny = { onImeAction() })
                } else {
                    KeyboardActions.Default
                },
                visualTransformation = if (type == TextFieldType.Password && !visible) {
                    PasswordVisualTransformation()
                } else if (type == TextFieldType.Code) {
                    InFours
                } else {
                    VisualTransformation.None
                },
                interactionSource = interaction,
                modifier = inputModifier,
                decorationBox = box,
            )
        }
        val note = error ?: helper
        if (showNote && note != null) {
            BasicText(
                text = note,
                style = kitTextStyle(TextVariant.Meta).copy(
                    color = if (error != null) palette.danger else palette.textDim,
                ),
            )
        }
    }
}

/**
 * The input of a code field. It keeps the selection itself, so a letter [clean] drops doesn't move
 * the cursor, and asks the keyboard to neither suggest nor learn what is typed.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun CodeInput(
    value: String,
    onValueChange: (String) -> Unit,
    clean: (String) -> String,
    input: @Composable (TextFieldValue, (TextFieldValue) -> Unit) -> Unit,
) {
    var field by remember { mutableStateOf(TextFieldValue(value, TextRange(value.length))) }
    val shown = if (field.text == value) field else TextFieldValue(value, TextRange(value.length))
    InterceptPlatformTextInput(
        interceptor = { request, next ->
            next.startInputMethod(
                PlatformTextInputMethodRequest { attributes ->
                    request.createInputConnection(attributes).also {
                        attributes.inputType = attributes.inputType or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                        attributes.imeOptions = attributes.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
                    }
                },
            )
        },
    ) {
        input(shown) { typed ->
            if (typed.text == shown.text) {
                field = typed
            } else {
                val kept = clean(typed.text)
                // As many letters before the cursor as are kept of what was before it.
                val cursor = clean(typed.text.take(typed.selection.end)).length.coerceAtMost(kept.length)
                field = if (kept == typed.text) typed else TextFieldValue(kept, TextRange(cursor))
                onValueChange(typed.text)
            }
        }
    }
}

/**
 * A password field (the web kit's `PasswordField`): a [TextField] with a reveal toggle at its end.
 * The toggle is a pressed button named "Show password" that switches the text between dots and
 * plain text; the text stays. Without [visible] the field keeps its own state; pass it to show a
 * value a dialog generated, and [onVisibleChange] to hear the toggle with the new value.
 */
@Composable
fun PasswordField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    helper: String? = null,
    error: String? = null,
    required: Boolean = false,
    enabled: Boolean = true,
    imeAction: ImeAction = ImeAction.Default,
    onImeAction: (() -> Unit)? = null,
    /** A password being chosen (a new account, a reset), or the one being entered; null: not for Autofill. */
    contentType: TextFieldContent? = TextFieldContent.Password,
    visible: Boolean? = null,
    onVisibleChange: ((Boolean) -> Unit)? = null,
) {
    var own by remember { mutableStateOf(false) }
    val shown = visible ?: own
    TextField(
        value = value,
        onValueChange = onValueChange,
        label = label,
        modifier = modifier,
        helper = helper,
        error = error,
        required = required,
        enabled = enabled,
        type = TextFieldType.Password,
        imeAction = imeAction,
        onImeAction = onImeAction,
        contentType = contentType,
        visible = shown,
        endControl = {
            IconButton(
                icon = if (shown) Icons.EyeOff else Icons.Eye,
                label = "Show password",
                onClick = {
                    val next = !shown
                    if (visible == null) own = next
                    onVisibleChange?.invoke(next)
                },
                size = ButtonSize.Sm,
                selected = shown,
                enabled = enabled,
            )
        },
    )
}
