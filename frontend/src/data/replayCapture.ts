/**
 * Capturing a replay: the choices (how much, where to), the channel and DM lists, and the request itself (library,
 * channel, DM or download). What the
 * clip does afterwards is `replayClipJobs`.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  channelsControllerFindAllForCommunityOptions,
  directMessagesControllerFindUserDmGroupsOptions,
  livekitControllerGetMyClipsOptions,
} from '../api-client/@tanstack/react-query.gen';
import { livekitControllerCaptureReplayAsync } from '../api-client/sdk.gen';
import type { LivekitControllerCaptureReplayAsyncData } from '../api-client/types.gen';
import {
  callReplayApi,
  isAbortError,
  replayErrorMessage,
  replayFileExtension,
  retryOnceIfReplayBusy,
  ReplayHttpError,
} from '../utils/replayRequest';
import { saveFile } from '../utils/saveFile';
import { getApiUrl } from '../config/env';
import { getAccessToken } from '../utils/tokenService';
import { fetchWithSession } from '../utils/authenticatedFetch';
import { showNotice } from '../contexts/noticeChannel';
import type { Channel } from '../types/channel.type';
import type { DirectMessageGroup } from '../types/direct-message.type';
import { logger } from '../utils/logger';
import { addClipJob, unwatchClipJob } from './replayClipJobs';
import { defaultClipName } from './clips';
import { CLIPS_NOT_ENCRYPTED, guardDm } from './chat/dmSend';

export type ReplayMinutes = 1 | 2 | 5 | 10;
export type ReplayDestination = 'library' | 'channel' | 'dm' | 'download';

export const DURATION_PRESETS: readonly { minutes: ReplayMinutes; label: string; estimatedSizeMB: number }[] = [
  { minutes: 1, label: '1 min', estimatedSizeMB: 45 },
  { minutes: 2, label: '2 min', estimatedSizeMB: 90 },
  { minutes: 5, label: '5 min', estimatedSizeMB: 225 },
  { minutes: 10, label: '10 min', estimatedSizeMB: 450 },
];

export interface UseReplayCaptureOptions {
  /** The dialog is open: opening resets the choices, closing aborts the request in flight. */
  open: boolean;
  /** Whose text channels "Share to channel" lists. */
  communityId: string | undefined;
  onClose(): void;
}

export function useReplayCapture({ open, communityId, onClose }: UseReplayCaptureOptions) {
  const [duration, setDuration] = useState<ReplayMinutes>(5);
  const [destination, setDestination] = useState<ReplayDestination>('library');
  const [channelId, setChannelId] = useState('');
  const [dmGroupId, setDmGroupId] = useState('');
  const [isDownloading, setIsDownloading] = useState(false);
  const [customTrim, setCustomTrim] = useState(false);
  const [range, setRange] = useState<{ start: number; end: number }>({ start: 0, end: 60 });
  // the preview snapshot the custom range refers to
  const [snapshotId, setSnapshotId] = useState<string | null>(null);

  // What the clip will be called; empty takes the default.
  const [name, setName] = useState('');
  // The queued clip the dialog waits for, and then its id once saved
  /** The queued clip the dialog waits for; `error`: saved but not posted; `lost`: its end may never come. */
  const [job, setJob] = useState<{
    jobId: string;
    name: string;
    clipId?: string;
    error?: string;
    lost?: boolean;
  } | null>(null);
  // How much of the buffer a new trim starts with: a previewed preset's length, else a minute
  const [trimSeconds, setTrimSeconds] = useState(60);
  // A busy server (503) says when to come back: show it, then retry once.
  const onBusy = useCallback((message: string) => showNotice(message, 'info'), []);
  // The request in flight (with its busy wait); closing the dialog aborts it,
  // so nothing is saved, posted or downloaded after the user has left.
  const requestRef = useRef<AbortController | null>(null);
  const openingRef = useRef(0);
  const newRequest = () => {
    requestRef.current?.abort();
    requestRef.current = new AbortController();
    return requestRef.current.signal;
  };
  useEffect(() => {
    if (!open) requestRef.current?.abort();
  }, [open]);
  useEffect(() => () => requestRef.current?.abort(), []);

  const { mutateAsync: captureReplayAsync, isPending: isCapturing } = useMutation({
    mutationFn: ({ body, signal }: Pick<LivekitControllerCaptureReplayAsyncData, 'body'> & { signal: AbortSignal }) =>
      callReplayApi(() => livekitControllerCaptureReplayAsync({ body, signal }), onBusy, { signal }),
  });

  const queryClient = useQueryClient();
  const myClips = () => queryClient.fetchQuery({ ...livekitControllerGetMyClipsOptions(), staleTime: 0 });

  const changeRange = useCallback((start: number, end: number) => {
    setRange({ start, end });
  }, []);

  // Reset all state when the dialog opens
  useEffect(() => {
    if (open) {
      setDuration(5);
      setName('');
      setJob(null);
      setTrimSeconds(60);
      setDestination('library');
      setChannelId('');
      setDmGroupId('');
      setCustomTrim(false);
      setRange({ start: 0, end: 60 });
      setSnapshotId(null);
      openingRef.current = Date.now();
    }
  }, [open]);

  const channelsQuery = useQuery({
    ...channelsControllerFindAllForCommunityOptions({ path: { communityId: communityId || '' } }),
    enabled: !!communityId && destination === 'channel',
  });
  const dmsQuery = useQuery({
    ...directMessagesControllerFindUserDmGroupsOptions(),
    enabled: destination === 'dm',
  });
  // Text channels only (no VOICE channels)
  const textChannels: Channel[] = channelsQuery.data?.filter((ch: Channel) => ch.type !== 'VOICE') || [];
  const dms: DirectMessageGroup[] = dmsQuery.data ?? [];

  // Fetches the replay as a blob (with authentication). The file type
  // follows the response: MP4 for an H.264 share, WebM for an older one.
  const fetchReplay = async (url: string, signal: AbortSignal) => {
    if (!getAccessToken()) {
      throw new Error('Not authenticated');
    }

    const response = await retryOnceIfReplayBusy(
      () => fetchWithSession(getApiUrl(url), { signal }),
      (r) => r,
      onBusy,
      { signal },
    );

    if (!response.ok) {
      throw await ReplayHttpError.from(response);
    }

    const blob = await response.blob();
    signal.throwIfAborted();
    return new Blob([blob], { type: response.headers.get('Content-Type') ?? blob.type });
  };

  // Closed (or gone) while the clip is still made: say so, and its end comes as a notice
  const waitingFor = job !== null && job.clipId === undefined ? job.jobId : null;
  useEffect(() => {
    if (!open || waitingFor === null) return;
    return () => unwatchClipJob(waitingFor);
  }, [open, waitingFor]);

  /** Cancel, Close or Done. */
  const close = () => {
    if (waitingFor !== null && !job?.lost) showNotice("Making your clip. We'll let you know when it's saved.", 'info');
    onClose();
  };

  const capture = async () => {
    const signal = newRequest();
    try {
      // Validate destination-specific fields
      if (destination === 'channel' && !channelId) {
        showNotice('Please select a channel', 'error');
        return;
      }
      if (destination === 'dm' && !dmGroupId) {
        showNotice('Please select a DM conversation', 'error');
        return;
      }

      // Handle download-only (streaming with blob download)
      if (destination === 'download') {
        setIsDownloading(true);
        try {
          // A trim downloads the same range it would cut into a clip; the
          // server ignores the preset when a range is sent.
          const query = customTrim
            ? `startSeconds=${range.start}&endSeconds=${range.end}${snapshotId ? `&snapshotId=${snapshotId}` : ''}`
            : `durationMinutes=${duration}`;
          const url = `/livekit/replay/stream?${query}`;
          // Keyed to this opening of the dialog: a file kept for the next tap is never an older recording.
          const outcome = await saveFile(
            `replay:${openingRef.current}:${url}`,
            (blob) => `replay-${Date.now()}.${replayFileExtension(blob.type)}`,
            () => fetchReplay(url, signal),
          );
          if (signal.aborted) return;
          if (outcome === 'tap-again') {
            showNotice('The replay is ready. Press Download again to save it.', 'info');
            return;
          }
          showNotice('Replay clip downloaded successfully!', 'success');
          onClose();
        } catch (error) {
          if (isAbortError(error) || signal.aborted) return;
          logger.error('Failed to download replay:', error);
          showNotice(replayErrorMessage(error, 'Failed to download replay clip'), 'error');
        } finally {
          setIsDownloading(false);
        }
        return;
      }

      // Handle library/channel/DM saving
      const captureRequest = customTrim
        ? {
            startSeconds: range.start,
            endSeconds: range.end,
            destination: destination as 'library' | 'channel' | 'dm',
            ...(destination === 'channel' && { targetChannelId: channelId }),
            ...(destination === 'dm' && { targetDirectMessageGroupId: dmGroupId }),
          }
        : {
            durationMinutes: duration,
            destination: destination as 'library' | 'channel' | 'dm',
            ...(destination === 'channel' && { targetChannelId: channelId }),
            ...(destination === 'dm' && { targetDirectMessageGroupId: dmGroupId }),
          };

      if (destination === 'dm') {
        try {
          const held = guardDm(dmGroupId, CLIPS_NOT_ENCRYPTED);
          if (held) await held;
        } catch (error) {
          showNotice(replayErrorMessage(error, CLIPS_NOT_ENCRYPTED), 'error');
          return;
        }
      }

      const clipName = name.trim() || defaultClipName(new Date());
      // The clips there were before this one, to know it by if its event is lost
      const before = myClips().then(
        (clips) => new Set(clips.map((clip) => clip.id)),
        () => undefined,
      );
      const findClip = async () => {
        const known = await before;
        if (known === undefined) return undefined;
        const clips = await myClips();
        return clips.find((clip) => clip.name === clipName && !known.has(clip.id))?.id;
      };
      const { jobId } = await captureReplayAsync({
        body: {
          ...captureRequest,
          name: clipName,
          ...(customTrim && snapshotId && { snapshotId }),
        },
        signal,
      });
      // Closed while the request was out: its end is a notice
      if (signal.aborted) return addClipJob(jobId, null, findClip);
      setJob({ jobId, name: clipName });
      addClipJob(
        jobId,
        (end) => {
          if ('lost' in end) {
            setJob({ jobId, name: clipName, lost: true });
            return;
          }
          if ('error' in end) showNotice(end.error, 'error');
          // Saved, even if not posted: show it. Else back to the form, as it was
          if (end.clipId === undefined) setJob(null);
          else setJob({ jobId, name: clipName, clipId: end.clipId, error: 'error' in end ? end.error : undefined });
        },
        findClip,
      );
    } catch (error: unknown) {
      if (isAbortError(error) || signal.aborted) return;
      logger.error('Failed to capture replay:', error);
      showNotice(replayErrorMessage(error, 'Failed to capture replay'), 'error');
    }
  };

  return {
    name,
    setName,
    job,
    close,
    trimSeconds,
    setTrimSeconds,
    duration,
    setDuration,
    destination,
    setDestination,
    channelId,
    setChannelId,
    dmGroupId,
    setDmGroupId,
    customTrim,
    setCustomTrim,
    range,
    setRange: changeRange,
    snapshotId,
    setSnapshotId,
    textChannels,
    channelsLoading: channelsQuery.isLoading,
    dms,
    dmsLoading: dmsQuery.isLoading,
    isCapturing,
    isDownloading,
    capture,
  };
}
