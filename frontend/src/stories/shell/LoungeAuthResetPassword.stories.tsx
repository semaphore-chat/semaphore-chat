/**
 * The Lounge's reset-password screen (shell/lounge/auth/ResetPasswordScreen.tsx) on the real kit:
 * the form, a link that cannot be a token, a refused token, the changed state, the field rules, and
 * the light theme.
 */
import { http, HttpResponse, type HttpHandler } from 'msw';
import { ResetPasswordScreen } from '../../shell/lounge/auth/ResetPasswordScreen';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { AutoFill, type AutoFillProps } from '../fixtures/AutoFill';
import { PublicShell } from '../fixtures/PublicShell';
import { KitFrameStage } from '../fixtures/kitStory';
import { makeHandlers } from '../fixtures/handlers';
import { bigCommunityScenario } from '../fixtures/scenarios';

/** A token as the server issues it: 32 random bytes as 64 lowercase hex characters. */
const TOKEN = '9f'.repeat(32);
const PATH = `/reset-password?token=${TOKEN}`;

interface StoryOptions {
  mode?: ModeName;
  path?: string;
  reset?: HttpHandler;
  fill?: AutoFillProps;
}

function story({ mode = 'dark', path = PATH, reset, fill }: StoryOptions = {}): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <PublicShell path={path}>
      <KitFrameStage mode={mode}>
        <ResetPasswordScreen />
      </KitFrameStage>
      {fill && <AutoFill {...fill} />}
    </PublicShell>
  );
  Screen.msw = [...(reset ? [reset] : []), ...makeHandlers(bigCommunityScenario)];
  return Screen;
}

const VALID = { newPassword: 'brand-new-password', confirmPassword: 'brand-new-password' };

/** The form, from a link whose token has the server's shape. */
export const ResetPassword = story();

/** A link with no token (or one that cannot be a token): nothing is sent to the server. */
export const InvalidLink = story({ path: '/reset-password' });

/** The server refused the token: expired, or already used. */
export const ExpiredLink = story({
  reset: http.post('/api/auth/reset-password', () =>
    HttpResponse.json(
      { statusCode: 400, message: 'Invalid or expired reset token' },
      { status: 400 },
    ),
  ),
  fill: { submit: 'Reset password', fields: VALID },
});

/** The password changed: no automatic jump, and Sign in leaves the token URL behind. */
export const PasswordChanged = story({
  reset: http.post('/api/auth/reset-password', () => HttpResponse.json({ message: 'ok' })),
  fill: { submit: 'Reset password', fields: VALID },
});

/** The password rules and the mismatched confirmation, after leaving the fields. */
export const FieldErrors = story({
  fill: {
    blur: true,
    fields: { newPassword: 'short', confirmPassword: 'different' },
  },
});

/** The screen in the light theme. */
export const Light = story({ mode: 'light' });
