// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.rememberCoroutineScope
import kotlinx.coroutines.launch
import uniffi.semaphore.codeSignInWords
import uniffi.semaphore.formatTypedCode
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import app.semaphorechat.android.screens.CodeSignInActions
import app.semaphorechat.android.screens.CodeSignInScreen
import app.semaphorechat.android.screens.CodeSignInScreenState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.ConnectScreen
import app.semaphorechat.android.screens.ScanEntry
import app.semaphorechat.android.screens.SignInScreen
import app.semaphorechat.android.screens.RegisterScreen
import app.semaphorechat.android.screens.ForgotPasswordScreen
import app.semaphorechat.android.screens.ResetPasswordScreen
import app.semaphorechat.android.screens.StartScreen

@Composable
internal fun StartRoute(model: AppModel) {
    val start by model.start.collectOnMain()
    val linkWaiting by model.signInLinkWaiting.collectOnMain()
    StartScreen(start, onRetry = model::retryRestore, onOtherServer = model::useAnotherServer, linkWaiting = linkWaiting)
}

@Composable
internal fun ConnectRoute(model: AppModel, openWeb: (String) -> Unit) {
    val state by model.connect.collectOnMain()
    val scan = scanEntry(model)
    ConnectScreen(
        state,
        onSchemeChange = model::onSchemeChange,
        onUrlChange = model::onUrlChange,
        onConnect = model::connect,
        onContinue = model::continueInsecure,
        onOpenWeb = openWeb,
        scan = scan,
    )
}

@Composable
internal fun SignInRoute(model: AppModel) {
    val context = LocalContext.current
    val ui = rememberCoroutineScope()
    val state by model.signIn.collectOnMain()
    val browser by model.auth.browser.collectOnMain()
    val inviteWaiting by model.inviteWaiting.collectOnMain()
    val scan = scanEntry(model)
    state?.let {
        SignInScreen(
            it,
            inviteWaiting = inviteWaiting,
            onUsernameChange = model::onUsernameChange,
            onPasswordChange = model::onPasswordChange,
            onSignIn = model::signIn,
            onChangeServer = model::changeServer,
            onForgot = model::openForgot,
            onRegister = model::openRegister,
            browser = browser,
            onBrowser = {
                model.auth.startBrowserSignIn { page ->
                    // Core answers on a worker: the tab starts on the main thread, from
                    // the activity showing now. The page carries the attempt's state:
                    // opened, never logged.
                    ui.launch(UiDispatcher) {
                        val opener = SemaphoreHost.browserOpenerForTest
                        val opened = if (opener != null) {
                            opener(page)
                            true
                        } else {
                            openSignInTab(context.findActivity() ?: context, page)
                        }
                        if (!opened) model.auth.browserTabFailed(it.server.passwordSignIn)
                    }
                }
            },
            onCancelBrowser = model.auth::cancelBrowserSignIn,
            onTypeCode = model.codeSignIn::openTyping,
            scan = scan,
        )
    }
}

/** "Scan a code" for the signed-out screens, or null on a phone with no camera. */
@Composable
private fun scanEntry(model: AppModel): ScanEntry? {
    val context = LocalContext.current
    val onScan = rememberScanTap(model.codeSignIn::openScanning)
    return remember(context) { canScan(context) }.takeIf { it }?.let {
        val words = remember { codeSignInWords() }
        ScanEntry(words.scanACode, words.scanACodeHint, onScan)
    }
}

@Composable
internal fun CodeSignInRoute(model: AppModel, state: CodeSignInScreenState) {
    val store = model.codeSignIn
    val context = LocalContext.current
    val actions = remember(store) {
        CodeSignInActions(
            onLettersChange = store::onLettersChange,
            onSubmit = store::submit,
            clean = ::formatTypedCode,
            onConfirm = store::confirm,
            onRetry = store::retry,
            onPassword = store::usePassword,
            onType = model::typeInsteadOfScanning,
            onSettings = { PushIntents.open(context, PushIntents.appDetails(context)) },
            onCancel = store::cancel,
        )
    }
    BackHandler(onBack = store::cancel)
    // The code and the digits stay out of screenshots and the Recents picture.
    SecureWindow(true)
    val shown = if (state is CodeSignInScreenState.Scanning) {
        val words = remember { codeSignInWords() }
        val (view, problem) = scanCamera(model, words)
        state.copy(video = view.video, hint = view.hint, problem = problem)
    } else {
        state
    }
    CodeSignInScreen(shown, actions)
}

@Composable
internal fun RegisterRoute(model: AppModel) {
    val state by model.auth.register.collectOnMain()
    val inviteWaiting by model.inviteWaiting.collectOnMain()
    state?.let {
        RegisterScreen(
            it,
            inviteWaiting = inviteWaiting,
            onUsernameChange = model.auth::onUsernameChange,
            onEmailChange = model.auth::onEmailChange,
            onPasswordChange = model.auth::onRegisterPasswordChange,
            onInviteCodeChange = model.auth::onInviteCodeChange,
            onSubmit = model.auth::submitRegister,
            onBack = model::backToSignIn,
        )
    }
}

@Composable
internal fun ForgotPasswordRoute(model: AppModel) {
    val state by model.auth.forgot.collectOnMain()
    state?.let {
        ForgotPasswordScreen(
            it,
            onEmailChange = model.auth::onForgotEmailChange,
            onSend = model.auth::sendReset,
            onHaveLink = model.auth::haveLink,
            onResetLinkChange = model.auth::onResetLinkChange,
            onOpenLink = model.auth::openResetLink,
            onBack = model::backToSignIn,
        )
    }
}

@Composable
internal fun ResetPasswordRoute(model: AppModel) {
    val state by model.auth.reset.collectOnMain()
    state?.let {
        ResetPasswordScreen(
            it,
            onPasswordChange = model.auth::onResetPasswordChange,
            onConfirmChange = model.auth::onResetConfirmChange,
            onSubmit = model.auth::submitReset,
            onRequestNew = model.auth::requestNewLink,
            onSignIn = model::backToSignIn,
        )
    }
}

/**
 * Sign in with browser's page in a Custom Tab, pinned to the browser that serves Custom Tabs (the
 * default one when it does), so the server's sign-in page and its `intent:` hand-back run in that
 * browser and not in whatever else claims the URL. With no Custom Tabs browser, a plain `VIEW`.
 * Whether it opened: any failure to start it (no browser at all, a refused start) is false.
 */
private fun openSignInTab(context: Context, url: String): Boolean = try {
    val tab = androidx.browser.customtabs.CustomTabsIntent.Builder().setShowTitle(true).build()
    androidx.browser.customtabs.CustomTabsClient.getPackageName(context, null)?.let(tab.intent::setPackage)
    if (context.findActivity() == null) tab.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    tab.launchUrl(context, Uri.parse(url))
    true
} catch (_: Exception) {
    false
}
