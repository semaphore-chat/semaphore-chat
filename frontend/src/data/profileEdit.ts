/**
 * Settings > Profile in the new shell (#848 C4, U2): your display name, status, "About me", avatar and banner as a
 * draft over the saved profile (`useCurrentUser`), with the old Edit Profile page's limits. Save uploads a new
 * picture first (`useFileUpload`), then sends only what changed in one `PATCH /users/profile`; a removed picture is
 * sent as `""`, which the server takes as "no picture". Reset (or a successful save) drops the draft.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  userControllerGetProfileQueryKey,
  userControllerGetUserByIdQueryKey,
  userControllerUpdateProfileMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { UpdateProfileDto, UserEntity } from '../api-client/types.gen';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useFileUpload } from '../hooks/useFileUpload';
import { toPublicProfile, type PublicProfile } from './profile';

/** The server's limits (`UpdateProfileDto`). */
export const PROFILE_LIMITS = { displayName: 32, status: 128, bio: 500 } as const;

/** What the server takes as an avatar or banner (`UserAvatarValidationStrategy`). */
export const PICTURE_TYPES = ['image/jpeg', 'image/png', 'image/gif', 'image/webp'] as const;
export const PICTURE_MAX_BYTES = 10 * 1024 * 1024;

export interface ProfileDraft {
  displayName: string;
  status: string;
  bio: string;
}

export interface ProfileErrors {
  displayName?: string;
  status?: string;
  bio?: string;
}

export function validateProfile(draft: ProfileDraft): ProfileErrors {
  const errors: ProfileErrors = {};
  const name = draft.displayName.trim();
  if (name === '') errors.displayName = 'Enter a display name.';
  else if (name.length > PROFILE_LIMITS.displayName) errors.displayName = `Use ${PROFILE_LIMITS.displayName} characters or fewer.`;
  if (draft.status.length > PROFILE_LIMITS.status) errors.status = `Use ${PROFILE_LIMITS.status} characters or fewer.`;
  if (draft.bio.length > PROFILE_LIMITS.bio) errors.bio = `Use ${PROFILE_LIMITS.bio} characters or fewer.`;
  return errors;
}

/** Why a picked file can't be a picture, or null when it can. */
export function checkPicture(file: { type: string; size: number }): string | null {
  if (!(PICTURE_TYPES as readonly string[]).includes(file.type)) return 'Pick a JPEG, PNG, GIF or WebP image.';
  if (file.size > PICTURE_MAX_BYTES) return 'Pick an image of 10 MB or less.';
  return null;
}

export type Picture = 'avatar' | 'banner';

/** A picture's part of the draft. */
export type PictureChange = { kind: 'keep' } | { kind: 'remove' } | { kind: 'replace'; file: File; previewUrl: string };

const KEEP: PictureChange = { kind: 'keep' };

const draftOf = (profile: PublicProfile): ProfileDraft => ({
  displayName: profile.name,
  status: profile.status ?? '',
  bio: profile.bio ?? '',
});

/**
 * The text fields that differ from the saved ones, as the request sends them. `bases` is each edited field's value
 * when it was first edited: a field is sent when the draft differs from that base, not from a profile that another
 * device changed meanwhile.
 */
export function textChanges(
  saved: ProfileDraft,
  draft: ProfileDraft,
  bases: Partial<ProfileDraft> = {},
): Partial<ProfileDraft> {
  const baseOf = (field: keyof ProfileDraft): string => bases[field] ?? saved[field];
  const changes: Partial<ProfileDraft> = {};
  if (draft.displayName.trim() !== baseOf('displayName')) changes.displayName = draft.displayName.trim();
  if (draft.status !== baseOf('status')) changes.status = draft.status;
  if (draft.bio !== baseOf('bio')) changes.bio = draft.bio;
  return changes;
}

export interface ProfileEditor {
  loading: boolean;
  /** Your profile could not be loaded. */
  error: boolean;
  /** The saved profile; undefined while loading or on an error. */
  saved: PublicProfile | undefined;
  draft: ProfileDraft;
  errors: ProfileErrors;
  change(field: keyof ProfileDraft, value: string): void;
  avatar: PictureChange;
  banner: PictureChange;
  /** Replaces a picture with a picked file; returns why it can't (and changes nothing), or null. */
  pick(picture: Picture, file: File): string | null;
  remove(picture: Picture): void;
  /** How many things differ from the saved profile (0: nothing to save). */
  changes: number;
  dirty: boolean;
  saving: boolean;
  /** Why the last save failed, or null. Cleared by the next change. */
  saveError: string | null;
  /** Saves the draft. Resolves true once saved; false when the draft is invalid or the save failed (`saveError`). */
  save(): Promise<boolean>;
  reset(): void;
}

export function useProfileEditor(): ProfileEditor {
  const queryClient = useQueryClient();
  const { user, isLoading, isError } = useCurrentUser();
  const saved = useMemo(() => (user ? toPublicProfile(user) : undefined), [user]);
  const savedDraft = useMemo<ProfileDraft>(() => (saved ? draftOf(saved) : { displayName: '', status: '', bio: '' }), [saved]);
  const [edits, setEdits] = useState<Partial<ProfileDraft>>({});
  const [avatar, setAvatar] = useState<PictureChange>(KEEP);
  const [banner, setBanner] = useState<PictureChange>(KEEP);
  const [showErrors, setShowErrors] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const { uploadFile, isUploading } = useFileUpload();
  const update = useMutation(userControllerUpdateProfileMutation());
  // Each edited field's value when it was first edited, so Save compares against it rather than a profile another
  // device may have changed meanwhile.
  const base = useRef<Partial<ProfileDraft>>({});
  // Pictures already uploaded for this draft: a retry after a failed save does not upload them again.
  const uploaded = useRef(new Map<File, string>());

  // Every preview made, revoked when it is replaced, dropped or the section goes.
  const previews = useRef(new Set<string>());
  const drop = useCallback((change: PictureChange) => {
    if (change.kind !== 'replace') return;
    URL.revokeObjectURL(change.previewUrl);
    previews.current.delete(change.previewUrl);
  }, []);
  useEffect(() => {
    const made = previews.current;
    return () => {
      for (const url of made) URL.revokeObjectURL(url);
      made.clear();
    };
  }, []);

  const draft = useMemo(() => ({ ...savedDraft, ...edits }), [savedDraft, edits]);
  const errors = useMemo(() => (showErrors ? validateProfile(draft) : {}), [showErrors, draft]);
  const changed = textChanges(savedDraft, draft, base.current);
  const changes = Object.keys(changed).length + (avatar.kind === 'keep' ? 0 : 1) + (banner.kind === 'keep' ? 0 : 1);

  const change = useCallback(
    (field: keyof ProfileDraft, value: string) => {
      setSaveError(null);
      setEdits((current) => {
        const fieldBase = base.current[field] ?? savedDraft[field];
        base.current[field] = fieldBase;
        const next = { ...current };
        if (value === fieldBase) {
          delete next[field];
          delete base.current[field];
        } else {
          next[field] = value;
        }
        return next;
      });
    },
    [savedDraft],
  );

  const setPicture = useCallback(
    (picture: Picture, next: PictureChange) => {
      setSaveError(null);
      const set = picture === 'avatar' ? setAvatar : setBanner;
      set((current) => {
        drop(current);
        if (current.kind === 'replace') uploaded.current.delete(current.file);
        return next;
      });
    },
    [drop],
  );

  const pick = useCallback(
    (picture: Picture, file: File) => {
      const problem = checkPicture(file);
      if (problem !== null) return problem;
      const previewUrl = URL.createObjectURL(file);
      previews.current.add(previewUrl);
      setPicture(picture, { kind: 'replace', file, previewUrl });
      return null;
    },
    [setPicture],
  );

  const remove = useCallback(
    (picture: Picture) => {
      const savedFile = picture === 'avatar' ? saved?.avatarFileId : saved?.bannerFileId;
      // With no saved picture there is nothing to remove: dropping a picked one is all it takes.
      setPicture(picture, savedFile ? { kind: 'remove' } : KEEP);
    },
    [saved, setPicture],
  );

  const clear = useCallback(() => {
    setEdits({});
    setShowErrors(false);
    setSaveError(null);
    base.current = {};
    uploaded.current.clear();
    setAvatar((current) => {
      drop(current);
      return KEEP;
    });
    setBanner((current) => {
      drop(current);
      return KEEP;
    });
  }, [drop]);

  const { mutateAsync } = update;
  const save = useCallback(async (): Promise<boolean> => {
    if (saved === undefined) return false;
    setShowErrors(true);
    if (Object.keys(validateProfile(draft)).length > 0) return false;
    setSaveError(null);
    const body: UpdateProfileDto = { ...textChanges(savedDraft, draft, base.current) };
    try {
      for (const [picture, value, resourceType] of [
        ['avatar', avatar, 'USER_AVATAR'],
        ['banner', banner, 'USER_BANNER'],
      ] as const) {
        if (value.kind === 'remove') body[picture] = '';
        if (value.kind === 'replace') {
          const known = uploaded.current.get(value.file);
          if (known !== undefined) {
            body[picture] = known;
          } else {
            const id = (await uploadFile(value.file, { resourceType, resourceId: saved.id })).id;
            uploaded.current.set(value.file, id);
            body[picture] = id;
          }
        }
      }
    } catch {
      setSaveError("Couldn't upload your picture. Try again.");
      return false;
    }
    let result: UserEntity;
    try {
      result = await mutateAsync({ body });
    } catch {
      setSaveError("Couldn't save your profile. Try again.");
      return false;
    }
    queryClient.setQueryData(userControllerGetProfileQueryKey(), result);
    void queryClient.invalidateQueries({ queryKey: userControllerGetUserByIdQueryKey({ path: { id: saved.id } }) });
    clear();
    return true;
  }, [saved, draft, savedDraft, avatar, banner, uploadFile, mutateAsync, queryClient, clear]);

  return {
    loading: user === undefined && isLoading,
    error: user === undefined && isError,
    saved,
    draft,
    errors,
    change,
    avatar,
    banner,
    pick,
    remove,
    changes,
    dirty: changes > 0,
    saving: isUploading || update.isPending,
    saveError,
    save,
    reset: clear,
  };
}
