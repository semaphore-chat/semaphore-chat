/** Stories of signing in with the instance's own provider: its public settings. */
import { http, HttpResponse, type HttpHandler } from 'msw';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import type { PublicSettingsResponseDto } from '../../api-client/types.gen';

const PROVIDER_BUTTON = 'Sign in with Authentik';

interface OidcSettings {
  passwordSignIn?: boolean;
  autoLaunch?: boolean;
  registrationMode?: PublicSettingsResponseDto['registrationMode'];
  buttonText?: string;
}

export const oidcSettings = ({
  passwordSignIn = true,
  autoLaunch = false,
  registrationMode = 'INVITE_ONLY',
  buttonText = PROVIDER_BUTTON,
}: OidcSettings = {}): HttpHandler =>
  http.get('/api/instance/settings/public', () =>
    HttpResponse.json({
      name: 'Semaphore Chat',
      deviceLinkSignIn: true,
      registrationMode,
      maxFileSizeBytes: 25 * 1024 * 1024,
      attachmentTypeCaps: {
        imageBytes: 25 * 1024 * 1024,
        videoBytes: 25 * 1024 * 1024,
        audioBytes: 25 * 1024 * 1024,
        documentBytes: 25 * 1024 * 1024,
      },
      maxMessageLength: MAX_MESSAGE_LENGTH,
      gifSearchEnabled: false,
      passwordResetEnabled: true,
      desktopBrowserLogin: true,
      appBrowserLogin: true,
      apiLevel: 1,
      passwordSignIn,
      deviceLinkSignIn: true,
      // The page's own address: another one would send the browser away.
      oidc: { buttonText, autoLaunch, startUrl: `${window.location.origin}/#/login` },
    } satisfies PublicSettingsResponseDto),
  );
