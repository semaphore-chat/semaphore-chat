/**
 * The clip library: a user's clips (your own, or another's public ones), making one public or private, deleting it,
 * downloading it and sharing it to a channel or a DM. The notices are the app's (a kit toast).
 */
import { useCallback, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { format } from 'date-fns';
import {
  channelsControllerFindAllForCommunityOptions,
  communityControllerFindAllMineOptions,
  directMessagesControllerFindUserDmGroupsOptions,
  livekitControllerDeleteClipMutation,
  livekitControllerGetMyClipsOptions,
  livekitControllerGetUserPublicClipsOptions,
  livekitControllerShareClipMutation,
  livekitControllerUpdateClipMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { ClipResponseDto } from '../api-client/types.gen';
import { showNotice } from '../contexts/noticeChannel';
import { getApiUrl } from '../config/env';
import { getAccessToken } from '../utils/tokenService';
import { fetchWithSession } from '../utils/authenticatedFetch';
import { getErrorMessage } from '../utils/format';
import { saveFile } from '../utils/saveFile';
import { invalidateClipQueries } from '../utils/queryInvalidation';
import { logger } from '../utils/logger';
import { CLIPS_NOT_ENCRYPTED, guardDm } from './chat/dmSend';
import type { Community } from '../types/community.type';
import type { Channel } from '../types/channel.type';
import type { DirectMessageGroup } from '../types/direct-message.type';

export type Clip = ClipResponseDto;

/** "45s", "1m 30s". */
export function formatClipDuration(seconds: number): string {
  const mins = Math.floor(seconds / 60);
  const secs = seconds % 60;
  return mins > 0 ? `${mins}m ${secs}s` : `${secs}s`;
}

/** What a clip is called when its owner gives it no name: "Replay, Dec 25, 8:06 PM", in local time. */
export function defaultClipName(captured: Date): string {
  return `Replay, ${format(captured, 'MMM d, h:mm a')}`;
}

/** A clip's name on screen; one captured before clips had names gets the default for its time. */
export function clipTitle(clip: Pick<Clip, 'name' | 'capturedAt'>): string {
  return clip.name ?? defaultClipName(new Date(clip.capturedAt));
}

/** Your own clips when `isOwn`, else `userId`'s public ones. */
export function useClips(userId: string, isOwn: boolean) {
  const own = useQuery({ ...livekitControllerGetMyClipsOptions(), enabled: isOwn });
  const shown = useQuery({
    ...livekitControllerGetUserPublicClipsOptions({ path: { userId } }),
    enabled: !isOwn,
  });
  const query = isOwn ? own : shown;
  return {
    clips: query.data,
    isLoading: query.isLoading,
    error: query.error,
    refetch: query.refetch,
  };
}

/**
 * What can be done to a clip. Visibility and download report themselves (`togglePublic` answers whether it
 * worked); `remove` and `rename` reject for the caller.
 */
export function useClipActions() {
  const queryClient = useQueryClient();
  const onSuccess = () => invalidateClipQueries(queryClient);
  const { mutateAsync: updateClip } = useMutation({ ...livekitControllerUpdateClipMutation(), onSuccess });
  const { mutateAsync: deleteClip } = useMutation({ ...livekitControllerDeleteClipMutation(), onSuccess });
  // The clip whose download is on its way
  const [downloadingClipId, setDownloadingClipId] = useState<string | null>(null);

  const togglePublic = useCallback(
    async (clipId: string, currentValue: boolean) => {
      try {
        await updateClip({ path: { clipId }, body: { isPublic: !currentValue } });
        showNotice(!currentValue ? 'Clip is now visible on your profile' : 'Clip is now private', 'success');
        return true;
      } catch (err) {
        logger.error('Failed to update clip visibility:', err);
        showNotice(getErrorMessage(err, 'Failed to update clip visibility'), 'error');
        return false;
      }
    },
    [updateClip],
  );

  const rename = useCallback(
    async (clipId: string, name: string) => {
      await updateClip({ path: { clipId }, body: { name } });
    },
    [updateClip],
  );

  const remove = useCallback(
    async (clipId: string) => {
      await deleteClip({ path: { clipId } });
      showNotice('Clip deleted', 'success');
    },
    [deleteClip],
  );

  const download = useCallback(
    async (clip: Clip) => {
      if (!getAccessToken()) {
        showNotice('Not authenticated', 'error');
        return;
      }

      setDownloadingClipId(clip.id);
      try {
        const outcome = await saveFile(`clip:${clip.id}`, clip.filename, async () => {
          const response = await fetchWithSession(getApiUrl(clip.downloadUrl));
          if (!response.ok) {
            logger.error('Failed to download clip:', response.status, response.statusText);
            throw new Error('Failed to download clip');
          }
          return response.blob();
        });
        if (outcome === 'tap-again') showNotice('The clip is ready. Press Download again to save it.', 'info');
      } catch (err) {
        logger.error('Failed to download clip:', err);
        showNotice(getErrorMessage(err, 'Failed to download clip'), 'error');
      } finally {
        setDownloadingClipId(null);
      }
    },
    [],
  );

  return { togglePublic, rename, remove, download, downloadingClipId };
}

/** Sharing a clip to a channel of one of your communities, or to a DM. */
export function useShareClip({ open, clipId, onClose }: { open: boolean; clipId: string | null; onClose(): void }) {
  const [destination, setDestination] = useState<'channel' | 'dm'>('channel');
  const [communityId, setCommunityId] = useState('');
  const [channelId, setChannelId] = useState('');
  const [dmGroupId, setDmGroupId] = useState('');
  const [isSharing, setIsSharing] = useState(false);
  const { mutateAsync: shareClip } = useMutation(livekitControllerShareClipMutation());

  const communities = useQuery({
    ...communityControllerFindAllMineOptions(),
    enabled: open && destination === 'channel',
  });
  const channels = useQuery({
    ...channelsControllerFindAllForCommunityOptions({ path: { communityId } }),
    enabled: !!communityId && open && destination === 'channel',
  });
  const dms = useQuery({
    ...directMessagesControllerFindUserDmGroupsOptions(),
    enabled: open && destination === 'dm',
  });

  const share = async () => {
    if (!clipId) return;

    if (destination === 'channel' && !channelId) {
      showNotice('Please select a channel', 'error');
      return;
    }
    if (destination === 'dm' && !dmGroupId) {
      showNotice('Please select a DM conversation', 'error');
      return;
    }

    setIsSharing(true);
    try {
      if (destination === 'dm') {
        const held = guardDm(dmGroupId, CLIPS_NOT_ENCRYPTED);
        if (held) await held;
      }
      await shareClip({
        path: { clipId },
        body: {
          destination,
          ...(destination === 'channel' && { targetChannelId: channelId }),
          ...(destination === 'dm' && { targetDirectMessageGroupId: dmGroupId }),
        },
      });
      showNotice('Clip shared successfully', 'success');
      onClose();
    } catch (err) {
      logger.error('Failed to share clip:', err);
      showNotice(getErrorMessage(err, 'Failed to share clip'), 'error');
    } finally {
      setIsSharing(false);
    }
  };

  return {
    destination,
    setDestination,
    communityId,
    // A new community clears the channel
    setCommunityId: (id: string) => {
      setCommunityId(id);
      setChannelId('');
    },
    channelId,
    setChannelId,
    dmGroupId,
    setDmGroupId,
    communities: (communities.data ?? []) as Community[],
    textChannels: ((channels.data ?? []) as Channel[]).filter((ch) => ch.type !== 'VOICE'),
    dms: (dms.data ?? []) as DirectMessageGroup[],
    isSharing,
    share,
  };
}
