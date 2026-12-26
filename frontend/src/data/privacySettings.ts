/**
 * Settings > Privacy: whether pictures from other sites load on their own (link-preview
 * pictures and site icons, GIF links drawn as the GIF, webhook avatars). Stored with the appearance settings
 * (`loadRemoteContent`), the query the app already loads at start, with its cache key. The switch moves at once
 * and goes back if the save fails.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  appearanceSettingsControllerGetSettingsOptions,
  appearanceSettingsControllerGetSettingsQueryKey,
  appearanceSettingsControllerUpdateSettingsMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { AppearanceSettingsResponseDto } from '../api-client/types.gen';
import { showNotice } from '../contexts/noticeChannel';

export interface PrivacySettings {
  /** The current value; undefined while loading or on an error. */
  loadRemoteContent: boolean | undefined;
  loading: boolean;
  /** The settings could not be loaded. */
  error: boolean;
  saving: boolean;
  /** The last save failed (the switch went back). */
  saveFailed: boolean;
  setLoadRemoteContent(value: boolean): void;
}

export function usePrivacySettings(): PrivacySettings {
  const queryClient = useQueryClient();
  const queryKey = appearanceSettingsControllerGetSettingsQueryKey();
  const { data, isPending, isError } = useQuery(appearanceSettingsControllerGetSettingsOptions());
  const { mutate, isError: saveFailed, isPending: saving } = useMutation({
    ...appearanceSettingsControllerUpdateSettingsMutation(),
    onMutate: async ({ body }) => {
      await queryClient.cancelQueries({ queryKey });
      const previous = queryClient.getQueryData<AppearanceSettingsResponseDto>(queryKey);
      if (previous && body?.loadRemoteContent !== undefined) {
        queryClient.setQueryData<AppearanceSettingsResponseDto>(queryKey, {
          ...previous,
          loadRemoteContent: body.loadRemoteContent,
        });
      }
      return { previous };
    },
    onError: (_error, _variables, context) => {
      const previous = context?.previous;
      if (!previous) return;
      // Only this switch goes back: the other one may have been saved meanwhile.
      queryClient.setQueryData<AppearanceSettingsResponseDto>(
        queryKey,
        (old) => old && { ...old, loadRemoteContent: previous.loadRemoteContent },
      );
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey }),
  });
  const setLoadRemoteContent = useCallback(
    (value: boolean) => mutate({ body: { loadRemoteContent: value } }),
    [mutate],
  );
  return {
    loadRemoteContent: data?.loadRemoteContent,
    loading: isPending,
    error: isError,
    saving,
    saveFailed,
    setLoadRemoteContent,
  };
}

export const KEEP_VOICE_SAVE_SCOPE = 'keep-voice-out-of-replays';

export const KEEP_VOICE_NOT_SAVED = "Couldn't save \"Keep my voice out of replays\". Try again.";

export interface ReplayVoiceSetting {
  /** The choice on screen: the one being saved, else the server's. */
  keepOut: boolean;
  /** False when the server is too old to know the setting. */
  supported: boolean;
  saving: boolean;
  /** The last choice was not saved (the switch went back). */
  saveFailed: boolean;
  setKeepOut(value: boolean): void;
}

/**
 * Settings > Privacy, "Keep my voice out of replays" (`keepVoiceOutOfReplays`). It must never look saved when it
 * isn't: a save counts only when the answer carries the new value (a server that does not know the field answers
 * 200 and saves nothing). Saves run one after another, so quick presses end at the last one.
 */
export function useReplayVoiceSetting(): ReplayVoiceSetting {
  const queryClient = useQueryClient();
  const queryKey = appearanceSettingsControllerGetSettingsQueryKey();
  const { data } = useQuery(appearanceSettingsControllerGetSettingsOptions());
  const [choice, setChoice] = useState<boolean | null>(null);
  const [saveFailed, setSaveFailed] = useState(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  // With Settings left there is no switch to say it: a toast does, for the last save only (the failing one still
  // counts as running here).
  const reportIfGone = () => {
    const running = queryClient.isMutating({ predicate: (m) => m.options.scope?.id === KEEP_VOICE_SAVE_SCOPE });
    if (!mounted.current && running <= 1) showNotice(KEEP_VOICE_NOT_SAVED, 'error');
  };
  // `mutate`'s own callbacks run for the last press only, and not after unmount; these run for every save.
  const { mutate } = useMutation({
    ...appearanceSettingsControllerUpdateSettingsMutation(),
    scope: { id: KEEP_VOICE_SAVE_SCOPE },
    onSuccess: async (answer, { body }) => {
      if (answer.keepVoiceOutOfReplays !== body?.keepVoiceOutOfReplays) reportIfGone();
      // A read from before the save must not write over its answer.
      await queryClient.cancelQueries({ queryKey });
      const saved = answer.keepVoiceOutOfReplays;
      if (saved !== undefined && saved === body?.keepVoiceOutOfReplays) {
        queryClient.setQueryData<AppearanceSettingsResponseDto>(
          queryKey,
          (old) => old && { ...old, keepVoiceOutOfReplays: saved },
        );
      }
    },
    onError: reportIfGone,
    onSettled: () => void queryClient.invalidateQueries({ queryKey }),
  });

  const setKeepOut = useCallback(
    (value: boolean) => {
      setChoice(value);
      setSaveFailed(false);
      const done = (saved: boolean) => {
        setChoice(null);
        setSaveFailed(!saved);
      };
      mutate(
        { body: { keepVoiceOutOfReplays: value } },
        {
          onSuccess: (answer) => done(answer.keepVoiceOutOfReplays === value),
          onError: () => done(false),
        },
      );
    },
    [mutate],
  );

  return {
    keepOut: choice ?? data?.keepVoiceOutOfReplays ?? false,
    supported: typeof data?.keepVoiceOutOfReplays === 'boolean',
    saving: choice !== null,
    saveFailed,
    setKeepOut,
  };
}
