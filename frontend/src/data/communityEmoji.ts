/**
 * A community's custom emoji as its settings manage them (#848 C4, M2): the list, adding one from an uploaded image
 * (`MANAGE_EMOJIS`), and deleting one. The shortcode and file limits are the server's (`CreateCustomEmojiDto`,
 * `CustomEmojiValidationStrategy`): 2-32 lowercase letters, digits and underscores with at least one letter, and a PNG,
 * GIF or WebP of 256KB at most.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  customEmojiControllerCreateEmojiMutation,
  customEmojiControllerDeleteEmojiMutation,
  customEmojiControllerListCommunityEmojisOptions,
  customEmojiControllerListCommunityEmojisQueryKey,
} from '../api-client/@tanstack/react-query.gen';
import type { CustomEmojiDto, ErrorResponseDto } from '../api-client/types.gen';
import { useFileUpload } from '../hooks/useFileUpload';
import { getErrorMessage } from '../utils/format';
import { getHttpStatus } from '../utils/httpError';

/** The server's shortcode pattern (`CUSTOM_EMOJI_NAME_REGEX`). */
export const EMOJI_NAME_REGEX = /^(?=.*[a-z])[a-z0-9_]{2,32}$/;
/** The server's file cap (`CustomEmojiValidationStrategy`). */
export const EMOJI_MAX_BYTES = 256 * 1024;
export const EMOJI_TYPES: readonly string[] = ['image/png', 'image/gif', 'image/webp'];

export const EMOJI_NAME_MESSAGE =
  'Name must be 2-32 characters of lowercase letters, numbers, or underscores, and include at least one letter.';

const DATE = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', year: 'numeric' });

/** Pure: when an emoji was added, as its row says it ("Mar 12, 2026"). */
export function emojiAddedOn(value: string | Date): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? '' : DATE.format(date);
}

/** Pure: what is wrong with a shortcode, or null. */
export function emojiNameError(name: string): string | null {
  return EMOJI_NAME_REGEX.test(name) ? null : EMOJI_NAME_MESSAGE;
}

/** Pure: what is wrong with a picked image, or null. */
export function emojiFileError(file: Pick<File, 'type' | 'size'> | null): string | null {
  if (file === null) return 'Choose an image file (PNG, GIF, or WebP, max 256KB).';
  if (!EMOJI_TYPES.includes(file.type) || file.size > EMOJI_MAX_BYTES) {
    return 'Choose an image file (PNG, GIF, or WebP, max 256KB).';
  }
  return null;
}

/** Pure: words for a failed add (a 409 is the shortcode already taken). */
export function emojiSaveMessage(error: unknown): string {
  if (getHttpStatus(error) === 409) return 'That shortcode is already taken. Pick another one.';
  if (getHttpStatus(error) === 403) return getErrorMessage(error, "You can't add emoji here any more.");
  return "Couldn't add the emoji. Try again.";
}

const NO_EMOJI: CustomEmojiDto[] = [];

export function useCommunityEmojis(
  communityId: string,
  { enabled = true }: { enabled?: boolean } = {},
): { emojis: CustomEmojiDto[]; query: UseQueryResult<CustomEmojiDto[], ErrorResponseDto> } {
  const query = useQuery({ ...customEmojiControllerListCommunityEmojisOptions({ path: { communityId } }), enabled: enabled && !!communityId });
  return { emojis: query.data ?? NO_EMOJI, query };
}

/** Add an emoji (uploading its image first, as the classic tab does) and delete one. */
export function useEmojiAdmin(communityId: string): {
  create(name: string, file: File): Promise<void>;
  remove(emojiId: string): Promise<void>;
  creating: boolean;
  removing: boolean;
} {
  const queryClient = useQueryClient();
  const { uploadFile, isUploading } = useFileUpload();
  const invalidate = useCallback(
    () => queryClient.invalidateQueries({ queryKey: customEmojiControllerListCommunityEmojisQueryKey({ path: { communityId } }) }),
    [queryClient, communityId],
  );
  const createMutation = useMutation({ ...customEmojiControllerCreateEmojiMutation(), onSuccess: invalidate });
  const deleteMutation = useMutation({ ...customEmojiControllerDeleteEmojiMutation(), onSuccess: invalidate });
  const { mutateAsync: createEmoji } = createMutation;
  const { mutateAsync: deleteEmoji } = deleteMutation;

  const create = useCallback(
    async (name: string, file: File) => {
      const uploaded = await uploadFile(file, { resourceType: 'CUSTOM_EMOJI', resourceId: communityId });
      await createEmoji({ path: { communityId }, body: { name, fileId: uploaded.id } });
    },
    [communityId, createEmoji, uploadFile],
  );
  const remove = useCallback(
    async (emojiId: string) => {
      await deleteEmoji({ path: { communityId, emojiId } });
    },
    [communityId, deleteEmoji],
  );
  return { create, remove, creating: isUploading || createMutation.isPending, removing: deleteMutation.isPending };
}
