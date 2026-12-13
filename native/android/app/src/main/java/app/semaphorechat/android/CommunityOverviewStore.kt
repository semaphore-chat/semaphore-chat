// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.confirmsPhrase
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.DeleteCommunityModel
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.OverviewDraft
import app.semaphorechat.android.screens.OverviewField
import app.semaphorechat.android.screens.OverviewForm
import app.semaphorechat.android.screens.OverviewText
import app.semaphorechat.android.screens.Picture
import app.semaphorechat.android.screens.PictureKind
import app.semaphorechat.android.screens.PictureRules
import app.semaphorechat.android.screens.PictureState
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.overviewChanges
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.semaphore.AdminActionKind
import uniffi.semaphore.CommunityField as CoreCommunityField
import uniffi.semaphore.CommunityPatch
import uniffi.semaphore.CommunitySettingsView
import uniffi.semaphore.CoreException
import uniffi.semaphore.DraftFile
import uniffi.semaphore.ImageChange
import uniffi.semaphore.LoadState
import uniffi.semaphore.ViewKey

/** The community as Overview edits it: what the server has saved. */
data class SavedOverview(
    val name: String,
    val description: String = "",
    val iconFileId: String? = null,
    val bannerFileId: String? = null,
)

/** A picture going up for the overview's save. */
data class OverviewUpload(val file: String, val sentBytes: Long, val sizeBytes: Long)

/** Core's overview view as the store reads it. */
fun savedOverview(view: CommunitySettingsView): Load<SavedOverview> = when (val load = view.state) {
    LoadState.Ready -> Load.Ready(SavedOverview(view.name, view.description.orEmpty(), view.avatarFileId, view.bannerFileId))
    is LoadState.Failed -> Load.Failed(errorText(load.error.code, load.error.message))
    else -> Load.Loading
}

/** The upload core reports for the overview's save, if one is going (a sound's goes up on the same view: not ours). */
fun overviewUpload(view: CommunitySettingsView): OverviewUpload? =
    view.op.upload?.takeIf { view.op.action?.kind == AdminActionKind.UPDATE_COMMUNITY }
        ?.let { OverviewUpload(it.name, it.sentBytes.toLong(), it.sizeBytes.toLong()) }

/** Core's field errors for a community's name and description (`validate_community`). */
fun validateOverview(draft: OverviewDraft): Map<OverviewField, String> =
    uniffi.semaphore.validateCommunity(draft.name, draft.description).associate {
        when (it.field) {
            CoreCommunityField.NAME -> OverviewField.Name
            CoreCommunityField.DESCRIPTION -> OverviewField.Description
        } to it.message
    }

/**
 * Settings > Overview's form (the web's community overview; desktop's `community_settings::overview`):
 * the name, description, icon and banner as a draft over the saved community. Save sends only what
 * changed in one `update_community` (core uploads a new picture first, progress in its view); a
 * removed picture is [ImageChange.Remove]. Then Delete community, asked with its name typed.
 * Errors show once Save has been pressed. Read on [CommunityAdminStore.refresh] while [watched].
 */
class CommunityOverviewStore(
    private val communityId: String,
    private val backend: CommunityAdminBackend,
    private val scope: CoroutineScope,
    /** The community was deleted from here: say so ("Lumen was deleted."). */
    private val onDeleted: (String) -> Unit = {},
    /** Where a picked picture is read: a test's own scheduler. */
    private val io: CoroutineDispatcher = Dispatchers.IO,
) {
    private val lock = Any()
    private val state = MutableStateFlow<Load<OverviewForm>>(Load.Loading)
    /** The user's rights there, as last read. */
    @Volatile
    private var rights: CommunityRights? = null
    private var saved: SavedOverview? = null
    private var failure: String? = null
    private var edits = OverviewDraft()
    private var editedFields = mutableSetOf<OverviewField>()
    private var icon: PictureChange = PictureChange.Keep
    private var banner: PictureChange = PictureChange.Keep
    private var iconProblem: String? = null
    private var bannerProblem: String? = null
    private var showErrors = false
    private var saving = false
    private var uploading: String? = null
    private var saveError: String? = null
    private var flagged = false
    private var notice: String? = null
    private var delete: DeleteCommunityModel? = null

    @Volatile
    var watched = false
        private set

    val form: StateFlow<Load<OverviewForm>> = state

    /** The page is on screen: read now and on every burst. The last visit's "updated" goes. */
    fun open() {
        watched = true
        synchronized(lock) { notice = null }
        read()
    }

    /**
     * The page went off screen (another section, or the activity going for a rotation): the
     * draft stays for the return. [CoreStore.keepOverviews] drops the store when the settings close.
     */
    fun hide() {
        watched = false
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.CommunitySettings && it.communityId == communityId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    fun read() {
        if (!watched) return
        val load = backend.overview(communityId)
        val upload = backend.overviewUpload(communityId)
        val rights = backend.rights(communityId)
        synchronized(lock) {
            this.rights = rights
            // UPDATE_COMMUNITY went mid-edit: the draft can't be saved, so it goes (the page says why).
            if (rights != null && !rights.updateCommunity && !saving) clearDraft()
            uploading = upload?.let { OverviewText.uploading(it.file, it.sentBytes, it.sizeBytes) }
            when (load) {
                is Load.Ready -> {
                    val loaded = load.value
                    // While saving, the saved values are the ones being replaced: keep the draft.
                    if (!saving) {
                        val base = OverviewDraft(loaded.name, loaded.description)
                        // A field being edited keeps its text; the rest follows core.
                        edits = OverviewField.entries.fold(base) { draft, field ->
                            if (field in editedFields) draft.with(field, edits[field]) else draft
                        }
                    }
                    saved = loaded
                    failure = null
                }
                is Load.Failed -> if (saved == null) failure = load.message
                Load.Loading -> Unit
            }
            publish()
        }
    }

    fun change(field: OverviewField, value: String): Unit = synchronized(lock) {
        val current = saved ?: return
        if (saving || !canEdit()) return
        saveError = null
        flagged = false
        notice = null
        edits = edits.with(field, value)
        if (value == OverviewDraft(current.name, current.description)[field]) editedFields.remove(field) else editedFields.add(field)
        publish()
    }

    /** Replaces a picture with a picked file; a file the rules refuse changes nothing and says why. */
    fun pick(picture: Picture, file: PickedFile): String? = synchronized(lock) {
        if (saving || saved == null || !canEdit()) return null
        val problem = PictureRules.problem(file.mimeType, file.sizeBytes)
        if (picture == Picture.Avatar) iconProblem = problem else bannerProblem = problem
        if (problem == null) {
            saveError = null
            flagged = false
            notice = null
            if (picture == Picture.Avatar) icon = PictureChange.Replace(file) else banner = PictureChange.Replace(file)
        }
        publish()
        problem
    }

    /** The picked file couldn't even be looked at: said under its picker, nothing changes. */
    fun pickFailed(picture: Picture): Unit = synchronized(lock) {
        if (saving || saved == null || !canEdit()) return
        if (picture == Picture.Avatar) iconProblem = OverviewText.UNREADABLE else bannerProblem = OverviewText.UNREADABLE
        publish()
    }

    /** Remove: with no saved picture, dropping a picked one is all it takes. */
    fun remove(picture: Picture): Unit = synchronized(lock) {
        val current = saved ?: return
        if (saving || !canEdit()) return
        saveError = null
        flagged = false
        notice = null
        if (picture == Picture.Avatar) {
            icon = if (current.iconFileId != null) PictureChange.Remove else PictureChange.Keep
            iconProblem = null
        } else {
            banner = if (current.bannerFileId != null) PictureChange.Remove else PictureChange.Keep
            bannerProblem = null
        }
        publish()
    }

    fun discard(): Unit = synchronized(lock) {
        if (saving) return
        clearDraft()
        publish()
    }

    /** Back with unsaved changes: the bar says "Careful" and the page stays. */
    fun flag(): Unit = synchronized(lock) {
        if (changeCount() > 0) {
            flagged = true
            publish()
        }
    }

    /** The bar's Save. Nothing while the draft is wrong (the fields say why) or a save is on its way. */
    fun save() {
        val changed: Map<OverviewField, String>
        val sentIcon: PictureChange
        val sentBanner: PictureChange
        synchronized(lock) {
            val current = saved ?: return
            if (saving || !canEdit() || changeCount() == 0) return
            showErrors = true
            if (backend.validate(edits).isNotEmpty()) {
                publish()
                return
            }
            saveError = null
            saving = true
            changed = overviewChanges(OverviewDraft(current.name, current.description), edits)
            sentIcon = icon
            sentBanner = banner
            publish()
        }
        scope.launch {
            val error = try {
                backend.updateCommunity(
                    communityId,
                    CommunityPatch(
                        name = changed[OverviewField.Name],
                        description = changed[OverviewField.Description],
                        avatar = imageChange(sentIcon),
                        banner = imageChange(sentBanner),
                    ),
                )
                null
            } catch (failure: CoreException) {
                failureText(failure, OverviewText.SAVE_FAILED)
            } catch (unreadable: UnreadableFile) {
                // A picture whose size the picker didn't say is only found too large now.
                if (unreadable.tooLarge) PictureRules.TOO_LARGE else OverviewText.UNREADABLE
            }
            synchronized(lock) {
                saving = false
                uploading = null
                if (error == null) {
                    clearDraft()
                    notice = OverviewText.SAVED
                } else {
                    saveError = error
                }
                publish()
            }
            read()
        }
    }

    // ----- delete --------------------------------------------------------------------------------

    fun askDelete(): Unit = synchronized(lock) {
        if (saved == null || rights?.deleteCommunity != true || saving) return
        delete = DeleteCommunityModel()
        publish()
    }

    fun type(text: String): Unit = synchronized(lock) {
        val open = delete ?: return
        if (open.busy) return
        delete = open.copy(typed = text)
        publish()
    }

    fun cancelDelete(): Unit = synchronized(lock) {
        if (delete?.busy == true) return
        delete = null
        publish()
    }

    /** Deletes the community once its name is typed. A failure stays in the question, for retry. */
    fun confirmDelete() {
        val name: String
        synchronized(lock) {
            val open = delete ?: return
            name = saved?.name ?: return
            if (open.busy || !confirmsPhrase(open.typed, name)) return
            delete = open.copy(busy = true, error = null)
            publish()
        }
        scope.launch {
            val error = try {
                backend.deleteCommunity(communityId)
                null
            } catch (failure: CoreException) {
                failureText(failure, OverviewText.DELETE_FAILED)
            }
            synchronized(lock) {
                delete = if (error == null) null else delete?.copy(busy = false, error = error)
                publish()
            }
            if (error == null) onDeleted(OverviewText.deleted(name))
        }
    }

    // ----- the form ------------------------------------------------------------------------------

    private fun canEdit() = rights?.updateCommunity == true

    private fun clearDraft() {
        val current = saved
        edits = if (current != null) OverviewDraft(current.name, current.description) else OverviewDraft()
        editedFields.clear()
        icon = PictureChange.Keep
        banner = PictureChange.Keep
        iconProblem = null
        bannerProblem = null
        showErrors = false
        saveError = null
        flagged = false
    }

    private fun changeCount(): Int {
        val current = saved ?: return 0
        return overviewChanges(OverviewDraft(current.name, current.description), edits).size +
            (if (icon is PictureChange.Keep) 0 else 1) + (if (banner is PictureChange.Keep) 0 else 1)
    }

    /** A picked picture's bytes are read only now (off the main thread); a removal needs none. */
    private suspend fun imageChange(change: PictureChange): ImageChange? = when (change) {
        PictureChange.Keep -> null
        PictureChange.Remove -> ImageChange.Remove
        is PictureChange.Replace -> {
            val bytes = withContext(io) { change.file.read() }
            ImageChange.Set(DraftFile(change.file.name, change.file.mimeType, bytes))
        }
    }

    private fun publish() {
        val current = saved
        state.value = when {
            current != null -> {
                val rights = rights
                val changes = changeCount()
                Load.Ready(
                    OverviewForm(
                        id = communityId,
                        name = current.name,
                        draft = edits,
                        errors = if (showErrors) backend.validate(edits) else emptyMap(),
                        canEdit = rights?.updateCommunity == true,
                        canDelete = rights?.deleteCommunity == true,
                        icon = pictureState(icon, current.iconFileId != null),
                        banner = pictureState(banner, current.bannerFileId != null),
                        iconFileId = current.iconFileId,
                        bannerFileId = current.bannerFileId,
                        iconProblem = iconProblem,
                        bannerProblem = bannerProblem,
                        dirty = changes > 0,
                        changes = changes,
                        saving = saving,
                        uploading = if (saving) uploading else null,
                        saveError = saveError,
                        flagged = flagged,
                        notice = notice,
                        delete = delete,
                    ),
                )
            }
            failure != null -> Load.Failed(checkNotNull(failure))
            else -> Load.Loading
        }
    }

    private fun pictureState(change: PictureChange, hasSaved: Boolean) = when (change) {
        PictureChange.Keep -> PictureState(PictureKind.Keep, hasSaved)
        PictureChange.Remove -> PictureState(PictureKind.Remove, hasSaved)
        is PictureChange.Replace -> PictureState(PictureKind.Replace, hasSaved, change.file.name)
    }
}

/** A failed call's line: core's (the server's words), else [fallback]. */
private fun failureText(failure: CoreException, fallback: String): String =
    (failure as? CoreException.Failed)?.failureMessage?.takeIf { it.isNotBlank() } ?: fallback
