/**
 * A community's soundboard as its settings manage it (#848 C4, M2): the sounds with their optional emoji, adding one
 * from an uploaded clip (`CREATE_SOUNDBOARD_SOUND`), and deleting one (`DELETE_SOUNDBOARD_SOUND`). The name and file
 * limits are the server's (`CreateSoundboardSoundDto`, `SoundboardValidationStrategy`): 1-50 letters, numbers, spaces,
 * underscores and hyphens; an emoji of 16 characters at most; and an MP3, WAV, OGG, WebM or AAC clip of 1MB at most.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  soundboardControllerCreateSoundMutation,
  soundboardControllerDeleteSoundMutation,
  soundboardControllerListCommunitySoundsOptions,
  soundboardControllerListCommunitySoundsQueryKey,
} from '../api-client/@tanstack/react-query.gen';
import type { SoundboardSoundDto } from '../api-client/types.gen';
import { RBAC_ACTIONS } from '../constants/rbacActions';
import { uploadErrorMessage, useFileUpload } from '../hooks/useFileUpload';
import { getHttpStatus } from '../utils/httpError';
import type { HeldActions } from './communitySettings';

export interface SoundboardRights {
  /** See the sounds (`READ_SOUNDBOARD_SOUND`). */
  read: boolean;
  /** Add one (`CREATE_SOUNDBOARD_SOUND`). */
  create: boolean;
  /** Delete one (`DELETE_SOUNDBOARD_SOUND`). */
  remove: boolean;
}

const holds = (held: HeldActions, action: string) => held === 'all' || held.has(action);

/** Pure: what the user may do in the Soundboard section, from the actions they hold in the community. */
export function soundboardAdminRights(held: HeldActions): SoundboardRights {
  const A = RBAC_ACTIONS;
  return {
    read: holds(held, A.READ_SOUNDBOARD_SOUND),
    create: holds(held, A.CREATE_SOUNDBOARD_SOUND),
    remove: holds(held, A.DELETE_SOUNDBOARD_SOUND),
  };
}

/** The server's name limit and pattern (`CreateSoundboardSoundDto`). */
export const SOUND_NAME_MAX = 50;
export const SOUND_EMOJI_MAX = 16;
/** The server's file cap (`SoundboardValidationStrategy`). */
export const SOUND_MAX_BYTES = 1024 * 1024;
export const SOUND_TYPES: readonly string[] = [
  'audio/mpeg',
  'audio/wav',
  'audio/x-wav',
  'audio/ogg',
  'audio/webm',
  'audio/aac',
];

/** Pure: what is wrong with a sound's name, or null. */
export function soundNameError(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed.length === 0) return 'Enter a name for the sound.';
  if (trimmed.length > SOUND_NAME_MAX) return `Use at most ${SOUND_NAME_MAX} characters.`;
  if (!/^[a-zA-Z0-9 _-]+$/.test(trimmed)) {
    return 'Use letters, numbers, spaces, underscores and hyphens only.';
  }
  return null;
}

/** Pure: what is wrong with an optional emoji, or null. */
export function soundEmojiError(emoji: string): string | null {
  return emoji.trim().length > SOUND_EMOJI_MAX ? `Use at most ${SOUND_EMOJI_MAX} characters.` : null;
}

/** Pure: what is wrong with a picked clip, or null. */
export function soundFileError(file: Pick<File, 'type' | 'size'> | null): string | null {
  if (file === null) return 'Choose an audio file (MP3, WAV, OGG, WebM, or AAC, max 1MB).';
  if (file.size > SOUND_MAX_BYTES) return 'Sound is too large. Maximum size is 1MB.';
  // A browser that reports no type (some report `audio/x-m4a` for AAC too) is left to the server, as the classic tab did.
  if (file.type !== '' && !SOUND_TYPES.includes(file.type)) return 'Choose an MP3, WAV, OGG, WebM, or AAC file.';
  return null;
}

/** Pure: the name a picked clip starts with (its file name less the extension, cut to 50). */
export function soundNameFromFile(fileName: string): string {
  const dot = fileName.lastIndexOf('.');
  const base = dot > 0 ? fileName.slice(0, dot) : fileName;
  return base.slice(0, SOUND_NAME_MAX);
}

/** Pure: words for a failed add (a 409 is the name or the file already in use). */
export function soundSaveMessage(error: unknown): string {
  if (getHttpStatus(error) === 409) return uploadErrorMessage(error, 'That sound already exists. Pick another name or file.');
  if (getHttpStatus(error) === 403) return uploadErrorMessage(error, "You can't add sounds here any more.");
  return uploadErrorMessage(error, "Couldn't add the sound. Try again.");
}

const NO_SOUNDS: SoundboardSoundDto[] = [];

export function useCommunitySounds(
  communityId: string,
  { enabled = true }: { enabled?: boolean } = {},
): { sounds: SoundboardSoundDto[]; query: UseQueryResult<SoundboardSoundDto[]> } {
  const query = useQuery({ ...soundboardControllerListCommunitySoundsOptions({ path: { communityId } }), enabled: enabled && !!communityId });
  return { sounds: query.data ?? NO_SOUNDS, query: query as UseQueryResult<SoundboardSoundDto[]> };
}

export interface SoundDraft {
  name: string;
  emoji: string;
  file: File;
}

/** Add a sound (uploading its clip first, as the classic tab does) and delete one. */
export function useSoundboardAdmin(communityId: string): {
  add(draft: SoundDraft): Promise<void>;
  remove(soundId: string): Promise<void>;
  adding: boolean;
  removing: boolean;
} {
  const queryClient = useQueryClient();
  const { uploadFile, isUploading } = useFileUpload();
  const invalidate = useCallback(
    () => queryClient.invalidateQueries({ queryKey: soundboardControllerListCommunitySoundsQueryKey({ path: { communityId } }) }),
    [queryClient, communityId],
  );
  const createMutation = useMutation({ ...soundboardControllerCreateSoundMutation(), onSuccess: invalidate });
  const deleteMutation = useMutation({ ...soundboardControllerDeleteSoundMutation(), onSuccess: invalidate });
  const { mutateAsync: createSound } = createMutation;
  const { mutateAsync: deleteSound } = deleteMutation;

  const add = useCallback(
    async ({ name, emoji, file }: SoundDraft) => {
      const uploaded = await uploadFile(file, { resourceType: 'SOUNDBOARD_SOUND', resourceId: communityId });
      await createSound({
        path: { communityId },
        body: { name: name.trim(), emoji: emoji.trim() || undefined, fileId: uploaded.id },
      });
    },
    [communityId, createSound, uploadFile],
  );
  const remove = useCallback(
    async (soundId: string) => {
      await deleteSound({ path: { communityId, soundId } });
    },
    [communityId, deleteSound],
  );
  return { add, remove, adding: isUploading || createMutation.isPending, removing: deleteMutation.isPending };
}
