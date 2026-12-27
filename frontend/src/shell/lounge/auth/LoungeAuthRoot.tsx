/**
 * The Lounge's auth screens: the kit's theme fed from the user's appearance settings, around one
 * screen (signing in, registering, asking for a reset link, choosing a new password). Its own lazy
 * chunk (shell/loungeAuthChunk.ts), apart from the signed-in shell's (which main.tsx starts loading on
 * every page load).
 *
 * Import boundary (design §2): like shell/lounge/**, this chunk imports the kit through its index,
 * src/data and the router; never components/, pages/ or MUI.
 */
import type { ComponentType, JSX } from 'react';
import { KitProvider } from '../../../kit';
import { useAppearance } from '../../../hooks/useAppearance';
import { useThemeColorOverride } from '../../../hooks/useThemeColorMeta';
import type { AuthScreenId } from '../../AuthRoute';
import { AuthBanners } from './AuthBanners';
import { DesktopLoginScreen } from './DesktopLoginScreen';
import { ForgotPasswordScreen } from './ForgotPasswordScreen';
import { JoinInviteScreen } from './JoinInviteScreen';
import { LinkScreen } from './LinkScreen';
import { LoginScreen } from './LoginScreen';
import { OidcScreen } from './OidcScreen';
import { OnboardingScreen } from './OnboardingScreen';
import { RegisterScreen } from './RegisterScreen';
import { ResetPasswordScreen } from './ResetPasswordScreen';

export const LOUNGE_AUTH_MARKER = 'semaphore-lounge-auth';

const SCREENS: Record<AuthScreenId, ComponentType> = {
  login: LoginScreen,
  register: RegisterScreen,
  joinInvite: JoinInviteScreen,
  forgotPassword: ForgotPasswordScreen,
  resetPassword: ResetPasswordScreen,
  onboarding: OnboardingScreen,
  desktopLogin: DesktopLoginScreen,
  oidc: OidcScreen,
  link: LinkScreen,
};

export interface LoungeAuthRootProps {
  screen: AuthScreenId;
}

/** The browser's own bar follows the sign-in screens' frame, as it does the shell's. */
function BrowserBar({ color }: { color: string }): null {
  useThemeColorOverride(color);
  return null;
}

export default function LoungeAuthRoot({ screen }: LoungeAuthRootProps): JSX.Element {
  const { baseColor, mode, intensity, palettes } = useAppearance();
  const Screen = SCREENS[screen];
  return (
    <KitProvider base={baseColor} mode={mode} intensity={intensity} palettes={palettes}>
      <BrowserBar color={palettes[mode].frame} />
      {/* `display: contents`: a marker for tests and the bundle check, with no box of its own. */}
      <div data-lounge-auth={LOUNGE_AUTH_MARKER} style={{ display: 'contents' }}>
        <AuthBanners>
          <Screen />
        </AuthBanners>
      </div>
    </KitProvider>
  );
}
