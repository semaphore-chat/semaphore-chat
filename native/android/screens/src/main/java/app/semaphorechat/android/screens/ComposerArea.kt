// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.activity.compose.BackHandler
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.chat.ComposerBanner
import app.semaphorechat.android.kit.chat.ComposerField
import app.semaphorechat.android.kit.chat.ComposerFieldHandle
import app.semaphorechat.android.kit.chat.ComposerNotice
import app.semaphorechat.android.kit.chat.ComposerNoticeAction
import app.semaphorechat.android.kit.chat.ComposerText
import androidx.compose.runtime.DisposableEffect
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.TabsVariant
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.kit.chat.GifPicker
import app.semaphorechat.android.kit.chat.GifPickerText
import app.semaphorechat.android.kit.chat.EmojiData
import app.semaphorechat.android.kit.chat.EmojiPicker
import app.semaphorechat.android.kit.chat.EmojiPickerText
import app.semaphorechat.android.kit.chat.insertText
import app.semaphorechat.android.kit.chat.SuggestionItem
import app.semaphorechat.android.kit.chat.SuggestionList
import app.semaphorechat.android.kit.chat.SuggestionLook
import app.semaphorechat.android.kit.chat.UploadTile
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.width

/** A picked file's tile in the composer's tray. */
private val TRAY_TILE = 220.dp

/** The composer's emoji panel: the keyboard's height, or this share of the screen before one is seen. */
private val EMOJI_PANEL_FRACTION = 0.4f
private val EMOJI_PANEL_MAX = 320.dp
/** The least a panel keeps over the keyboard: the search field and two full rows of emoji. */
private val EMOJI_PANEL_MIN = 180.dp

@Composable
internal fun ComposerArea(
    channel: String,
    draft: TextFieldValue,
    composer: ComposerModel,
    actions: ChatActions,
    ready: Boolean,
    onAttach: () -> Unit,
    emoji: EmojiData?,
    emojiOpen: Boolean,
    onEmojiOpenChange: (Boolean) -> Unit,
    /** The field's placeholder, when it isn't the channel's. */
    placeholder: String? = null,
    /** The panel's GIF tab; null: emoji only. */
    gifs: GifTab? = null,
    initialGifTab: Boolean = false,
    onSend: () -> Unit,
) {
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val density = LocalDensity.current
    val ime = WindowInsets.ime
    // The keyboard's last height: an open panel takes the keyboard's place, so it is that size.
    // Zero until a keyboard has been seen (a story, or a phone with a hardware keyboard).
    var keyboardDp by rememberSaveable { mutableStateOf(0f) }
    LaunchedEffect(ime, density) {
        snapshotFlow { ime.getBottom(density) }.collect { px ->
            if (px > 0) keyboardDp = with(density) { px.toDp().value }
        }
    }
    val fieldFocus = remember { FocusRequester() }
    val field = remember { ComposerFieldHandle() }
    val panelFocus = remember { FocusRequester() }
    // Whether the panel was open, and whether the field's own focus closed it (then focus is
    // already where the reader put it).
    var panelWasOpen by remember { mutableStateOf(false) }
    var closedByField by remember { mutableStateOf(false) }
    LaunchedEffect(emojiOpen) {
        if (emojiOpen) {
            panelWasOpen = true
            closedByField = false
            // The search takes the keyboard; the panel sizes itself around it.
            panelFocus.requestFocus()
        } else if (panelWasOpen) {
            panelWasOpen = false
            val restore = !closedByField
            closedByField = false
            if (restore) fieldFocus.requestFocus()
        }
    }
    val mode = composer.mode
    // A reply or edit just started (not one kept from before): the field takes focus, keyboard up.
    var lastMode by remember { mutableStateOf(mode) }
    LaunchedEffect(mode) {
        if (mode != lastMode && mode != ComposerMode.Normal && composer.access == ComposerAccess.Open) {
            runCatching { fieldFocus.requestFocus() }
            keyboard?.show()
        }
        lastMode = mode
    }
    // Back: a sheet first (composed after this), then the emoji panel, then the reply or edit,
    // then the screen. Handlers registered later win, so the mode's goes in before the panel's.
    BackHandler(enabled = mode != ComposerMode.Normal && composer.access == ComposerAccess.Open) { actions.onCancelMode() }
    BackHandler(enabled = emojiOpen) { onEmojiOpenChange(false) }
    Column(
        Modifier
            .fillMaxWidth()
            .padding(start = Tokens.Space.Sm, end = Tokens.Space.Sm, bottom = Tokens.Space.Sm)
            // Escape: the emoji panel first, then the reply or edit. Here, not on the field: the
            // panel's search has the focus while it is open, and the field closes the panel when it
            // takes focus, so the field never sees Escape with the panel up.
            .onPreviewKeyEvent { event ->
                if (event.key != Key.Escape || event.type != KeyEventType.KeyDown) {
                    false
                } else {
                    when {
                        emojiOpen -> { onEmojiOpenChange(false); true }
                        mode != ComposerMode.Normal -> { actions.onCancelMode(); true }
                        else -> false
                    }
                }
            },
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        when (val access = composer.access) {
            is ComposerAccess.Blocked -> ComposerNotice(
                access.text,
                when (access.kind) {
                    BlockedKind.NoPermission, is BlockedKind.BlockedUser -> Icons.Lock
                    BlockedKind.ReadOnly -> Icons.Megaphone
                    BlockedKind.TimedOut -> Icons.Info
                },
                reason = access.reason,
                action = (access.kind as? BlockedKind.BlockedUser)?.let { blocked ->
                    ComposerNoticeAction(BlockedDmText.UNBLOCK, { actions.onUnblock(blocked.userId) }, busy = blocked.busy, icon = Icons.LockOpen)
                },
            )
            ComposerAccess.Open -> {
                val suggestions = composer.suggestions
                SuggestionList(
                    heading = suggestionHeading(suggestions),
                    items = suggestions.map { suggestion ->
                        SuggestionItem(
                            label = suggestion.label,
                            detail = suggestion.detail,
                            look = when (suggestion.kind) {
                                SuggestionKind.User -> SuggestionLook.Person(suggestion.id, suggestion.avatarFileId)
                                SuggestionKind.Channel -> SuggestionLook.Channel
                                else -> SuggestionLook.Group
                            },
                        )
                    },
                    shown = ComposerCaps.SUGGESTIONS_SHOWN,
                    onPick = { index ->
                        suggestions.getOrNull(index)?.let {
                            // The pick goes into what is typed by now.
                            field.flush()
                            actions.onPickMention(it)
                        }
                    },
                    // Measured after the field: with the keyboard up the list gets only what is
                    // left, and never squeezes the field and Send.
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (composer.files.isNotEmpty()) {
                    // A row that scrolls sideways: ten files never push the field off the screen.
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                    ) {
                        composer.files.forEachIndexed { index, file ->
                            UploadTile(
                                file.name,
                                fileSizeText(file.sizeBytes),
                                Modifier.width(TRAY_TILE),
                                onRemove = { actions.onRemoveFile(index) },
                                picture = file.picture,
                            )
                        }
                    }
                }
                composer.preparing?.let {
                    ComposerBanner(
                        Icons.Paperclip,
                        PreparingText.title(it),
                        PreparingText.detail(it),
                        PreparingText.CANCEL,
                        onCancel = actions.onCancelPreparing,
                    )
                }
                composer.refusedEdit?.takeIf { mode !is ComposerMode.Editing }?.let {
                    ComposerBanner(
                        Icons.CircleAlert,
                        ComposerText.NOT_SAVED,
                        it,
                        ComposerText.DISCARD_EDIT,
                        onCancel = actions.onDiscardRefused,
                        action = ComposerNoticeAction(ComposerText.EDIT_AGAIN, actions.onEditAgain),
                    )
                }
                when (mode) {
                    is ComposerMode.Replying -> ComposerBanner(
                        Icons.Reply,
                        ComposerText.replyingTo(mode.author),
                        mode.line,
                        ComposerText.CANCEL_REPLY,
                        onCancel = actions.onCancelMode,
                    )
                    is ComposerMode.Editing -> ComposerBanner(
                        Icons.Pencil,
                        ComposerText.EDITING,
                        MessageActionText.ADDED_TO_DRAFT.takeIf { composer.sharedIntoDraft },
                        ComposerText.CANCEL_EDIT,
                        onCancel = actions.onCancelMode,
                    )
                    ComposerMode.Normal -> Unit
                }
                // Not a live region: it changes each second. An edit isn't held by slow mode.
                composer.slowmode?.takeIf { mode !is ComposerMode.Editing }?.let {
                    Text(it, variant = TextVariant.Small, tone = TextTone.Secondary)
                }
                composer.fileProblem?.let {
                    Text(it, variant = TextVariant.Small, tone = TextTone.Danger, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
                }
                ComposerField(
                    value = draft,
                    onValueChange = actions.onDraftChange,
                    onShown = actions.onDraftShown,
                    onContent = composer.onContent,
                    handle = field,
                    placeholder = when {
                        mode is ComposerMode.Editing -> ComposerText.EDIT_PLACEHOLDER
                        placeholder != null -> placeholder
                        else -> ComposerText.placeholder(channel)
                    },
                    // The keyboard is up when it takes room at the bottom (`isImeVisible` reads true
                    // where no insets are dispatched at all, as under Robolectric).
                    maxLines = if (WindowInsets.ime.getBottom(LocalDensity.current) > 0) ComposerCaps.KEYBOARD_ROWS else ComposerCaps.PHONE_ROWS,
                    counter = composer.counter,
                    canSend = ready && !composer.overLimit && when (mode) {
                        is ComposerMode.Editing -> draft.text.isNotBlank() || mode.allowBlank
                        else -> composer.preparing == null && composer.slowmode == null && (draft.text.isNotBlank() || composer.files.isNotEmpty())
                    },
                    onSend = onSend,
                    // An edit can't add files.
                    onAttach = onAttach.takeIf { composer.canAttach && mode !is ComposerMode.Editing },
                    onEmoji = emoji?.let {
                        {
                            if (!emojiOpen) {
                                // The panel takes the keyboard's place, with the field still in view.
                                keyboard?.hide()
                                focus.clearFocus()
                            }
                            onEmojiOpenChange(!emojiOpen)
                        }
                    },
                    emojiOpen = emojiOpen,
                    focusRequester = fieldFocus,
                    sendIcon = if (mode is ComposerMode.Editing) Icons.Check else Icons.Send,
                    sendLabel = if (mode is ComposerMode.Editing) ComposerText.SAVE else ComposerText.SEND,
                    // Tapping the field swaps the panel for the keyboard.
                    onFocusChanged = { focused ->
                        if (focused) {
                            closedByField = true
                            onEmojiOpenChange(false)
                        }
                    },
                )
                if (emoji != null && emojiOpen) {
                    // Discord's composer panel: it stays open while emoji are picked, each going in at
                    // the caret; Back, or the button again, closes it. It is the keyboard's size; while
                    // its own search has the keyboard up it keeps about two rows and the grid shrinks.
                    val screen = LocalConfiguration.current.screenHeightDp
                    val target = if (keyboardDp > 0f) keyboardDp.dp else minOf((screen * EMOJI_PANEL_FRACTION).dp, EMOJI_PANEL_MAX)
                    val imeDp = with(density) { ime.getBottom(density).toDp() }
                    val panel = if (imeDp > 0.dp) (target - imeDp).coerceAtLeast(EMOJI_PANEL_MIN) else target
                    // An edit can't send a GIF: the tab is offered for a new message (or a reply) only.
                    val gifTab = gifs.takeIf { mode !is ComposerMode.Editing }
                    // Each opening starts on Emoji, as Discord's does (a story may start on GIFs).
                    var tab by rememberSaveable { mutableStateOf(if (initialGifTab) ExpressionText.GIF_TAB else ExpressionText.EMOJI_TAB) }
                    val showingGifs = gifTab != null && tab == ExpressionText.GIF_TAB
                    DisposableEffect(showingGifs) {
                        actions.onGifShown(showingGifs)
                        onDispose { if (showingGifs) actions.onGifShown(false) }
                    }
                    Column(
                        Modifier.fillMaxWidth().height(panel).testTag(EmojiPickerText.PANEL_TAG),
                        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                    ) {
                        if (gifTab != null) {
                            Tabs(
                                tabs = listOf(TabItem(ExpressionText.EMOJI_TAB, ExpressionText.EMOJI), TabItem(ExpressionText.GIF_TAB, ExpressionText.GIFS)),
                                value = tab,
                                onChange = { tab = it },
                                label = ExpressionText.TABS,
                                variant = TabsVariant.Segmented,
                                fullWidth = true,
                            )
                        }
                        if (showingGifs) {
                            GifPicker(
                                panel = gifTab?.panel ?: GifPanel.Loading,
                                query = gifTab?.query.orEmpty(),
                                onQueryChange = actions.onGifQuery,
                                onPick = { item ->
                                    // Sent at once, as its own message; the panel closes (Discord's).
                                    actions.onGifPick(item)
                                    onEmojiOpenChange(false)
                                },
                                onLoadMore = actions.onGifMore,
                                onRetry = actions.onGifRetry,
                                onAllow = actions.onGifAllow,
                                modifier = Modifier.fillMaxWidth().weight(1f).testTag(GifPickerText.PANEL_TAG),
                            )
                        } else {
                            EmojiPicker(
                                emoji,
                                onPick = { cell -> field.edit { insertAtCaret(it, cell.insertText()) } },
                                modifier = Modifier.fillMaxWidth().weight(1f),
                                focusRequester = panelFocus,
                            )
                        }
                    }
                }
            }
        }
    }
}
