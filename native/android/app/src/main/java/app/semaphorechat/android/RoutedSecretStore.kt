// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import uniffi.semaphore_mobile.SecretStore

/** Sends `e2ee:` entries to [strict] and every other entry to [other]. */
class RoutedSecretStore(
    private val strict: SecretStore,
    private val other: SecretStore,
) : SecretStore {
    private fun store(key: String): SecretStore =
        if (key.startsWith("e2ee:")) strict else other

    override fun load(key: String): String? = store(key).load(key)

    override fun save(key: String, value: String) = store(key).save(key, value)

    override fun delete(key: String) = store(key).delete(key)
}
