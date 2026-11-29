// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android;

import android.app.BroadcastOptions;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.util.Log;

import java.io.File;

/**
 * The fake UnifiedPush distributor {@link DevicePushTest} installs beside the app: a receiver in
 * the androidTest APK for the distributor side of the AND_3 protocol. On REGISTER it answers the
 * app with a NEW_ENDPOINT for the endpoint the test chose, with the connector's own token, so the
 * connector hands its Web Push public key to the app — and the fake server encrypts a real
 * {@code aes128gcm} payload to it. UNREGISTER and MESSAGE_ACK are part of the protocol too; the
 * test does not depend on them, so they are only logged.
 *
 * <p>Java, not Kotlin: this receiver runs in its own process, started by the REGISTER broadcast,
 * and the test APK's dex does not carry kotlin-stdlib (the test code normally runs inside the
 * target app's process, which has it). Framework classes only, so it also runs there.
 *
 * <p>It answers only while {@link #RESPOND_MARKER} exists in the test APK's files directory.
 * {@link DevicePushTest} writes it for its own sign-in and deletes it afterwards, so the other
 * device tests see a distributor that never registers and keep the socket service they assert
 * on.
 */
public class FakeDistributor extends BroadcastReceiver {
    private static final String TAG = "FakeDistributor";

    public static final String ACTION_REGISTER = "org.unifiedpush.android.distributor.REGISTER";
    public static final String ACTION_UNREGISTER = "org.unifiedpush.android.distributor.UNREGISTER";
    public static final String ACTION_MESSAGE_ACK = "org.unifiedpush.android.distributor.MESSAGE_ACK";
    public static final String ACTION_NEW_ENDPOINT = "org.unifiedpush.android.connector.NEW_ENDPOINT";

    /**
     * Test-only: writes or deletes {@link #RESPOND_MARKER} in this APK's own files directory. The
     * test process runs as the target app's UID and cannot write this package's data, so the
     * receiver (which runs as this package) does it on request.
     */
    public static final String ACTION_SET_RESPOND = "app.semaphorechat.android.test.SET_RESPOND";
    public static final String EXTRA_RESPOND = "respond";

    public static final String EXTRA_TOKEN = "token";
    public static final String EXTRA_APPLICATION = "application";
    public static final String EXTRA_ENDPOINT = "endpoint";
    public static final String EXTRA_MESSAGE_ID = "id";

    /**
     * The subscription URL the fake distributor hands out. Nothing connects to it: the fake
     * server already knows the subscription's keys, and the test asks it for the ciphertext.
     */
    public static final String ENDPOINT = "https://push.example.test/semaphore-topic";

    /** Written by {@link DevicePushTest} before it signs in, deleted after: answer only then. */
    public static final String RESPOND_MARKER = "respond";

    @Override
    public void onReceive(Context context, Intent intent) {
        String action = intent.getAction();
        if (ACTION_SET_RESPOND.equals(action)) {
            File marker = new File(context.getFilesDir(), RESPOND_MARKER);
            boolean respond = intent.getBooleanExtra(EXTRA_RESPOND, false);
            if (respond) {
                marker.getParentFile().mkdirs();
                try (java.io.FileWriter writer = new java.io.FileWriter(marker)) {
                    writer.write("1");
                } catch (java.io.IOException failed) {
                    Log.w(TAG, "cannot write the respond marker: " + failed.getClass().getSimpleName());
                }
            } else {
                marker.delete();
            }
            Log.i(TAG, "respond marker " + (respond ? "written" : "removed"));
            return;
        }
        if (ACTION_REGISTER.equals(action)) {
            // Another device test signs in while this receiver is installed: it must not answer,
            // or that test would leave the socket service it asserts on. Only DevicePushTest
            // writes the marker, and only for its own sign-in.
            if (!new File(context.getFilesDir(), RESPOND_MARKER).exists()) {
                Log.i(TAG, "not answering a registration outside the push test");
                return;
            }
            // The connector makes the token before it broadcasts; it is what the app's
            // MessagingReceiver maps back to the instance.
            String token = intent.getStringExtra(EXTRA_TOKEN);
            if (token == null) {
                missing(EXTRA_TOKEN, action);
                return;
            }
            // The package that registered; the reply goes there, not to a hardcoded one.
            String application = intent.getStringExtra(EXTRA_APPLICATION);
            if (application == null) {
                missing(EXTRA_APPLICATION, action);
                return;
            }
            Log.i(TAG, "registration request for " + application);
            send(context, new Intent(ACTION_NEW_ENDPOINT)
                    .setPackage(application)
                    .putExtra(EXTRA_TOKEN, token)
                    .putExtra(EXTRA_ENDPOINT, ENDPOINT)
                    .putExtra(EXTRA_MESSAGE_ID, "fake-endpoint-1"));
        } else if (ACTION_UNREGISTER.equals(action)) {
            Log.i(TAG, "unregistration request");
        } else if (ACTION_MESSAGE_ACK.equals(action)) {
            Log.i(TAG, "the connector acknowledged a message");
        } else {
            Log.i(TAG, "ignored " + action);
        }
    }

    private static void missing(String extra, String action) {
        Log.w(TAG, "no " + extra + " in " + action);
    }

    /** Across packages on Android 14+ the sender opts in to sharing its identity (AND_3). */
    private static void send(Context context, Intent intent) {
        intent.addFlags(Intent.FLAG_INCLUDE_STOPPED_PACKAGES);
        if (Build.VERSION.SDK_INT >= 34) {
            BroadcastOptions options = BroadcastOptions.makeBasic().setShareIdentityEnabled(true);
            context.sendBroadcast(intent, null, options.toBundle());
        } else {
            context.sendBroadcast(intent);
        }
    }
}
