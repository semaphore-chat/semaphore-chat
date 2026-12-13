/**
 * The browser half of "Sign in with browser" for the native apps (#442,
 * #1170): the page the app opens at /#/desktop-login, where a signed-in user
 * confirms signing the app in as themselves. The Android stories open the
 * link the Android app sends (`return=android`).
 */
import { http, HttpResponse } from 'msw';
import { buildScenario } from '../fixtures/builder';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { defineScreen, type LadleStoryComponent } from '../fixtures/screenStory';
import { SandboxShell } from '../fixtures/SandboxShell';
import { makeHandlers } from '../fixtures/handlers';
import { ClickOnMount } from '../fixtures/interactions';
import DesktopLoginPage from '../../pages/DesktopLoginPage';

const LINK = `/desktop-login?challenge=${'c'.repeat(43)}&state=${'s'.repeat(43)}&port=51234`;

/** Signed in in the browser: confirm signing the desktop app in as this account. */
export const Confirm = defineScreen(bigCommunityScenario, LINK);

/** A long display name and username wrap inside the card (phone width too). */
const longNameScenario = buildScenario({
  seed: 'desktop-login-long-name',
  meOverrides: {
    displayName: 'Maximiliana Wolfeschlegelsteinhausenbergerdorff the Third',
    username: 'maximiliana_wolfeschlegelsteinhausenbergerdorff',
  },
});
export const ConfirmLongName = defineScreen(longNameScenario, LINK);

/** The server refused to approve (e.g. a session from before sessions were tracked). */
const clickApprove = (label = 'Sign in to the desktop app') => () =>
  Array.from(document.querySelectorAll('button')).find(
    // It stays disabled until the current user has loaded: a click before then does nothing.
    (button) => button.textContent === label && !button.disabled,
  );
const ApproveWithPassword = () => (
  <SandboxShell path={LINK} overlay={<ClickOnMount find={clickApprove()} />}>
    <DesktopLoginPage redirect={() => {}} initialPassword="correct horse" />
  </SandboxShell>
);
export const ApproveFailed: LadleStoryComponent = () => <ApproveWithPassword />;
ApproveFailed.msw = [
  http.post('/api/auth/desktop/authorize', () =>
    HttpResponse.json({ message: 'Sign in again to approve this' }, { status: 401 }),
  ),
  ...makeHandlers(bigCommunityScenario),
];

/** The account password is asked for again, and this one was wrong. */
export const WrongPassword: LadleStoryComponent = () => <ApproveWithPassword />;
WrongPassword.msw = [
  http.post('/api/auth/desktop/authorize', () =>
    HttpResponse.json({ statusCode: 403, message: 'Wrong password' }, { status: 403 }),
  ),
  ...makeHandlers(bigCommunityScenario),
];

/** A damaged or incomplete link (missing challenge). */
export const BrokenLink = defineScreen(bigCommunityScenario, '/desktop-login?state=abc&port=1');

/** After confirming: the browser is on its way back to the app. */
export const HandingOver: LadleStoryComponent = () => (
  <SandboxShell path={LINK} overlay={null}>
    <DesktopLoginPage redirect={() => {}} initialPhase="handing-over" />
  </SandboxShell>
);
HandingOver.msw = makeHandlers(bigCommunityScenario);

/** Cancelled in the browser: the app stops waiting. */
export const Cancelled: LadleStoryComponent = () => (
  <SandboxShell path={LINK} overlay={null}>
    <DesktopLoginPage redirect={() => {}} initialPhase="cancelled" />
  </SandboxShell>
);
Cancelled.msw = makeHandlers(bigCommunityScenario);

const ANDROID_LINK = `/desktop-login?challenge=${'c'.repeat(43)}&state=${'s'.repeat(43)}&return=android`;

/** The Android app's link: confirm signing the Android app on this phone in. */
export const AndroidConfirm = defineScreen(bigCommunityScenario, ANDROID_LINK);

/**
 * Approved for the Android app: the browser was sent to the app, and "Return to the app" hands the
 * code over again if it didn't open.
 */
export const AndroidReturnToApp: LadleStoryComponent = () => (
  <SandboxShell
    path={ANDROID_LINK}
    overlay={<ClickOnMount find={clickApprove('Sign in to the Android app')} />}
  >
    <DesktopLoginPage redirect={() => {}} initialPassword="correct horse" />
  </SandboxShell>
);
AndroidReturnToApp.msw = [
  http.post('/api/auth/desktop/authorize', () =>
    HttpResponse.json({ code: 'k'.repeat(43), expiresInSeconds: 60 }),
  ),
  ...makeHandlers(bigCommunityScenario),
];

/** Cancelled for the Android app: the app stops waiting. */
export const AndroidCancelled: LadleStoryComponent = () => (
  <SandboxShell path={ANDROID_LINK} overlay={null}>
    <DesktopLoginPage redirect={() => {}} initialPhase="cancelled" />
  </SandboxShell>
);
AndroidCancelled.msw = makeHandlers(bigCommunityScenario);
