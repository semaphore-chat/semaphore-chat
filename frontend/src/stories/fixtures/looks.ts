/** The looks a themed story names, as settings and as the server's answer (`ThemedStage.tsx` draws them). */
import { http, HttpResponse, type HttpHandler } from 'msw';
import { defaultSettings, type ThemeSettings } from '../../theme/constants';

export type Looks = Partial<ThemeSettings>;

export const settingsOf = (looks: Looks): ThemeSettings => ({
  ...defaultSettings,
  accentColor: 'blue',
  baseColor: '#3b82f6',
  intensity: 'balanced',
  themed: true,
  ...looks,
});

/** The server holding the same looks, for the screens that read the settings themselves. */
export function looksHandler(looks: Looks): HttpHandler {
  const s = settingsOf(looks);
  return http.get('/api/appearance-settings', () =>
    HttpResponse.json({
      id: 'appearance-1',
      userId: 'me',
      themeMode: s.mode,
      accentColor: s.accentColor,
      intensity: s.intensity,
      baseColor: s.baseColor,
      darkTheme: s.darkTheme ?? null,
      lightTheme: s.lightTheme ?? null,
      customDark: s.customDark ?? null,
      customLight: s.customLight ?? null,
      customBaseColor: s.baseColor,
      customIntensity: s.intensity,
      matchSystem: s.matchSystem,
      loadRemoteContent: true,
      createdAt: '2025-01-01T00:00:00Z',
      updatedAt: '2025-01-01T00:00:00Z',
    }),
  );
}
