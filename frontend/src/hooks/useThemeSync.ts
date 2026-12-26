/**
 * useThemeSync Hook
 *
 * Syncs theme settings between the ThemeContext and the server.
 * - On mount: Fetches server settings and applies them (server wins)
 * - On change: Saves the changed fields to the server, then applies its answer
 *   (the colors it serves can change with the mode)
 */

import { useEffect, useRef } from 'react';
import { ACCENT_PRIMARY, nearestAccent } from '@semaphore-chat/shared';
import { useTheme } from '../contexts/ThemeContext';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import {
  appearanceSettingsControllerGetSettingsOptions,
  appearanceSettingsControllerUpdateSettingsMutation,
} from '../api-client/@tanstack/react-query.gen';

import {
  isThemeIntensity,
  isThemeMode,
  normalizeBaseColor,
  type ThemeSettings,
} from '../theme/constants';
import type {
  AppearanceSettingsResponseDto,
  UpdateAppearanceSettingsDto,
} from '../api-client/types.gen';
import { normalizeCustomLook, normalizeThemeId } from '../theme/looks';
import { APPEARANCE_SAVE_KEY } from '../data/appearanceSave';
import { byOperation } from '../utils/operationKey';

/**
 * The server's row as local settings, one field at a time: a value the server
 * got wrong leaves the local one in place.
 *
 * A valid `baseColor` always wins the accent too, as the server keeps the two
 * in step.
 *
 * A server with themes (`customBaseColor` is there) holds the person's own color in the `custom*` fields, and serves in
 * `baseColor` what an app without themes draws.
 */
function settingsFromServer(server: AppearanceSettingsResponseDto, local: ThemeSettings): ThemeSettings {
  const mode = isThemeMode(server.themeMode) ? server.themeMode : local.mode;
  const intensity = isThemeIntensity(server.intensity) ? server.intensity : local.intensity;
  const matchSystem = typeof server.matchSystem === 'boolean' ? server.matchSystem : local.matchSystem;

  const themed = server.customBaseColor !== undefined;
  const ownColor = normalizeBaseColor(themed ? server.customBaseColor : server.baseColor);
  const baseColor = ownColor ?? local.baseColor;
  const common = {
    mode,
    accentColor: ownColor ? nearestAccent(ownColor) : local.accentColor,
    baseColor,
    matchSystem,
  };
  if (!themed) return { ...common, intensity, themed };

  const servedColor = normalizeBaseColor(server.baseColor);
  return {
    ...common,
    intensity: isThemeIntensity(server.customIntensity) ? server.customIntensity : local.intensity,
    themed,
    darkTheme: normalizeThemeId(server.darkTheme),
    lightTheme: normalizeThemeId(server.lightTheme),
    customDark: normalizeCustomLook(server.customDark, 'dark'),
    customLight: normalizeCustomLook(server.customLight, 'light'),
    served: servedColor ? { mode, baseColor: servedColor, intensity } : null,
  };
}

const MODE_FIELDS = [
  ['darkTheme', 'customDark'],
  ['lightTheme', 'customLight'],
] as const;

const sameLook = (a: ThemeSettings['customDark'], b: ThemeSettings['customDark']) =>
  JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

/**
 * The fields that differ, never both colour fields: the base colour carries the accent with it. To a server with themes
 * the person's color goes as `custom*`, and a changed custom look sends its mode's theme (null) with it, so the server
 * never takes this app for one without themes.
 */
function changedFields(previous: ThemeSettings, next: ThemeSettings): UpdateAppearanceSettingsDto {
  const body: UpdateAppearanceSettingsDto = {};
  if (next.mode !== previous.mode) body.themeMode = next.mode;
  if (next.themed) {
    if (next.intensity !== previous.intensity) body.customIntensity = next.intensity;
    if (next.baseColor !== previous.baseColor) body.customBaseColor = next.baseColor;
    for (const [theme, custom] of MODE_FIELDS) {
      const lookChanged = !sameLook(previous[custom], next[custom]);
      if (lookChanged) body[custom] = next[custom] ?? null;
      if (lookChanged || (next[theme] ?? null) !== (previous[theme] ?? null)) body[theme] = next[theme] ?? null;
    }
  } else {
    if (next.intensity !== previous.intensity) body.intensity = next.intensity;
    if (next.baseColor !== previous.baseColor) {
      body.baseColor = next.baseColor;
    } else if (next.accentColor !== previous.accentColor) {
      body.accentColor = next.accentColor;
    }
  }
  if (next.matchSystem !== previous.matchSystem) body.matchSystem = next.matchSystem;
  return body;
}

/** The settings the server now holds after accepting `body`, merged onto `base`. */
function acknowledgedSettings(base: ThemeSettings, body: UpdateAppearanceSettingsDto): ThemeSettings {
  const next = { ...base };
  if (body.themeMode !== undefined) next.mode = body.themeMode;
  if (body.intensity !== undefined) next.intensity = body.intensity;
  if (body.baseColor !== undefined) {
    next.baseColor = body.baseColor;
    next.accentColor = nearestAccent(body.baseColor);
  } else if (body.accentColor !== undefined) {
    next.accentColor = body.accentColor;
    next.baseColor = ACCENT_PRIMARY[body.accentColor];
  }
  if (body.matchSystem !== undefined) next.matchSystem = body.matchSystem;
  if (body.customIntensity !== undefined) next.intensity = body.customIntensity;
  if (body.customBaseColor !== undefined) {
    next.baseColor = body.customBaseColor;
    next.accentColor = nearestAccent(body.customBaseColor);
  }
  if (body.darkTheme !== undefined) next.darkTheme = body.darkTheme;
  if (body.lightTheme !== undefined) next.lightTheme = body.lightTheme;
  if (body.customDark !== undefined) next.customDark = normalizeCustomLook(body.customDark, 'dark');
  if (body.customLight !== undefined) next.customLight = normalizeCustomLook(body.customLight, 'light');
  return next;
}

export function useThemeSync(): void {
  const { settings, applyServerSettings, registerOnChange } = useTheme();
  const queryClient = useQueryClient();
  const { data: serverSettings, isSuccess } = useQuery(appearanceSettingsControllerGetSettingsOptions());
  const { mutateAsync: updateSettings } = useMutation({
    ...appearanceSettingsControllerUpdateSettingsMutation(),
    mutationKey: APPEARANCE_SAVE_KEY,
    onSuccess: () => queryClient.invalidateQueries({ queryKey: byOperation('appearanceSettingsControllerGetSettings') }),
  });
  const hasAppliedServerSettings = useRef(false);
  // The settings the server acknowledged: changes are sent as a diff against it,
  // and it only moves once a request succeeds, so a failed one is resent.
  const syncedSettings = useRef<ThemeSettings | null>(null);
  // The newest local settings, for the apply effect and the sync queue.
  const latestSettings = useRef(settings);

  useEffect(() => {
    latestSettings.current = settings;
  }, [settings]);

  // Apply server settings on initial load (server wins), and again when the server turns out to have themes after all
  // (it was upgraded while the app was open): picks are only sent once its theme fields are known.
  useEffect(() => {
    const gainedThemes = serverSettings?.customBaseColor !== undefined && syncedSettings.current?.themed === false;
    if (isSuccess && serverSettings && (!hasAppliedServerSettings.current || gainedThemes)) {
      hasAppliedServerSettings.current = true;
      const applied = settingsFromServer(serverSettings, latestSettings.current);
      syncedSettings.current = applied;
      applyServerSettings(applied);
    }
  }, [isSuccess, serverSettings, applyServerSettings]);

  // Register callback to sync changes to server
  useEffect(() => {
    // One request at a time, so every acknowledgement lands in order; a change
    // made while a request is in flight is sent when it settles.
    let syncing = false;
    let queued: ThemeSettings | null = null;
    // A settings save belongs to the session that made it: once this hook goes, an answer still on its way sends and
    // applies nothing.
    let stopped = false;

    const flush = () => {
      if (syncing || stopped) return;
      const next = queued;
      const previous = syncedSettings.current;
      if (!next || !previous) return;
      const body = changedFields(previous, next);
      if (Object.keys(body).length === 0) {
        queued = null;
        // Nothing is left to save, so an earlier failure no longer stands (the person went back).
        const cache = queryClient.getMutationCache();
        cache.findAll({ mutationKey: APPEARANCE_SAVE_KEY, status: 'error' }).forEach((failed) => cache.remove(failed));
        return;
      }

      syncing = true;
      queued = null;
      void updateSettings({ body })
        .then((answer) => {
          if (stopped) return;
          const acknowledged = acknowledgedSettings(syncedSettings.current ?? previous, body);
          syncing = false;
          if (queued) {
            // The answer is already out of date: the newer change is sent first.
            syncedSettings.current = acknowledged;
            flush();
            return;
          }
          const applied = settingsFromServer(answer, acknowledged);
          syncedSettings.current = applied;
          latestSettings.current = applied;
          applyServerSettings(applied);
        })
        .catch(() => {
          // The server kept its old values: leave the acknowledged settings
          // behind, so the next change (or the one already queued) resends them.
          syncing = false;
          if (!stopped && latestSettings.current !== next) {
            queued = latestSettings.current;
            flush();
          }
        });
    };

    const unregister = registerOnChange((next: ThemeSettings) => {
      // Only sync if we've already applied server settings (avoid syncing on initial load)
      if (!hasAppliedServerSettings.current) return;
      queued = next;
      flush();
    });

    return () => {
      stopped = true;
      queued = null;
      unregister();
    };
  }, [registerOnChange, applyServerSettings, updateSettings, queryClient]);
}
