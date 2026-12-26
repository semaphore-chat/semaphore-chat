/**
 * The Lounge's invite screen (shell/lounge/auth/JoinInviteScreen.tsx) on the
 * real kit: the lookup still loading, a code that cannot be used, a signed-in
 * member accepting (and being refused), a signed-out visitor registering, and
 * the light theme.
 */
import { Route, Routes } from 'react-router-dom';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { ErrorCode } from '@semaphore-chat/shared';
import { JoinInviteScreen } from '../../shell/lounge/auth/JoinInviteScreen';
import { clearTokens } from '../../utils/tokenService';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { AutoFill, type AutoFillProps } from '../fixtures/AutoFill';
import { PublicShell } from '../fixtures/PublicShell';
import { configureMockAuth } from '../fixtures/auth';
import { KitFrameStage } from '../fixtures/kitStory';
import { makeHandlers } from '../fixtures/handlers';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { withHangingEndpoint } from '../fixtures/edge/states';
import { clickButtonByText, useDriver } from '../fixtures/edge/chat';
import { oidcSettings } from '../fixtures/oidcSettings';

const INVITE = {
  code: 'join-me',
  uses: 2,
  maxUses: 10 as number | null,
  validUntil: '2999-12-12T10:00:00.000Z' as string | null,
  disabled: false,
  createdBy: { username: 'owner' } as { username: string } | null,
  allowsSignUp: true,
};

const signedOutRefresh = http.post('/api/auth/refresh', () =>
  HttpResponse.json({ message: 'Unauthorized' }, { status: 401 }),
);

const inviteLookup = (invite = INVITE): HttpHandler =>
  http.get('/api/invite/public/:code', () => HttpResponse.json(invite));

const refusedLookup = (errorCode: ErrorCode, message: string): HttpHandler =>
  http.get('/api/invite/public/:code', () =>
    HttpResponse.json({ statusCode: 404, errorCode, message }, { status: 404 }),
  );

const acceptInto = (body: { joined: { id: string; name: string }[] }): HttpHandler =>
  http.post('/api/invite/:code/accept', () => HttpResponse.json({ ...body, skipped: [] }));

const acceptRefused = http.post('/api/invite/:code/accept', () =>
  HttpResponse.json(
    { statusCode: 404, message: 'No invite found for the provided code.' },
    { status: 404 },
  ),
);

const ClickAccept = () => {
  useDriver([() => clickButtonByText(/accept invite/i)]);
  return null;
};

interface StoryOptions {
  mode?: ModeName;
  signedIn?: boolean;
  invite?: HttpHandler;
  accept?: HttpHandler;
  fill?: AutoFillProps;
  clickAccept?: boolean;
}

function story({ mode = 'dark', signedIn = false, invite, accept, fill, clickAccept }: StoryOptions = {}): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => {
    if (signedIn) configureMockAuth();
    else clearTokens();
    return (
      <PublicShell path="/join/join-me">
        <KitFrameStage mode={mode}>
          <Routes>
            <Route path="/join/:inviteCode" element={<JoinInviteScreen />} />
            <Route path="/" element={<div />} />
            <Route path="/login" element={<div />} />
          </Routes>
          {fill && <AutoFill {...fill} />}
          {clickAccept && <ClickAccept />}
        </KitFrameStage>
      </PublicShell>
    );
  };
  Screen.msw = [
    ...(invite ? [invite] : [inviteLookup()]),
    ...(accept ? [accept] : []),
    signedOutRefresh,
    ...makeHandlers(bigCommunityScenario),
  ];
  return Screen;
}

const VALID = {
  username: 'newcomer',
  email: 'newcomer@example.com',
  password: 'correct-horse',
  confirmPassword: 'correct-horse',
};

/** Signed in: who invited you, the uses and expiry, and "Accept invite". */
export const JoinInviteSignedIn = story({
  signedIn: true,
  accept: acceptInto({ joined: [{ id: 'community-1', name: 'Design Guild' }] }),
});

/** Signed out: the registration form with the link's code, and the way to sign in. */
export const JoinInviteSignedOut = story();

/** The lookup is still in flight: a skeleton in the card. */
export const JoinInviteLoading = story({
  invite: withHangingEndpoint('get', '/api/invite/public/:code'),
});

/** The code is unknown or cannot be used: the invalid state and a way home. */
export const JoinInviteInvalid = story({
  invite: refusedLookup(ErrorCode.INVITE_NOT_FOUND, 'This invite link is invalid.'),
});

/** The invite's expiry has passed. */
export const JoinInviteExpired = story({
  invite: refusedLookup(ErrorCode.INVITE_EXPIRED, 'This invite has expired.'),
});

/** Every use is spent. */
export const JoinInviteExhausted = story({
  invite: refusedLookup(ErrorCode.INVITE_EXHAUSTED, 'This invite has reached its maximum number of uses.'),
});

/** An admin turned the invite off. */
export const JoinInviteDisabled = story({
  invite: refusedLookup(ErrorCode.INVITE_DISABLED, 'This invite has been disabled.'),
});

/** Signed in, and the accept is refused: the server's message above the button. */
export const JoinInviteAcceptFailed = story({
  signedIn: true,
  accept: acceptRefused,
  clickAccept: true,
});

/** The server refused the registration, with its own message. */
export const JoinInviteRegisterFailed = story({
  invite: inviteLookup(),
  fill: { submit: 'Join the community', fields: VALID },
});

JoinInviteRegisterFailed.msw = [
  http.post('/api/users', () =>
    HttpResponse.json({ message: 'Username is taken' }, { status: 400 }),
  ),
  inviteLookup(),
  signedOutRefresh,
  ...makeHandlers(bigCommunityScenario),
];

/** The screen in the light theme. */
export const Light = story({ mode: 'light' });

/** A very long unbroken creator name, signed out: it must wrap inside the card. */
export const JoinInviteLongCreator = story({
  invite: inviteLookup({ ...INVITE, createdBy: { username: 'an_extraordinarily_long_creator_username_without_any_break_points_at_all' } }),
});

/** The same long creator name, signed in. */
export const JoinInviteLongCreatorSignedIn = story({
  signedIn: true,
  invite: inviteLookup({ ...INVITE, createdBy: { username: 'an_extraordinarily_long_creator_username_without_any_break_points_at_all' } }),
});

/** Signed out, with a sign-in provider beside the registration form. */
export const JoinInviteWithProvider = story({ invite: inviteLookup() });
JoinInviteWithProvider.msw = [oidcSettings(), inviteLookup(), signedOutRefresh, ...makeHandlers(bigCommunityScenario)];

/** Password sign-in off: the provider is the only way to join. */
export const JoinInviteProviderOnly = story();
JoinInviteProviderOnly.msw = [
  oidcSettings({ passwordSignIn: false }),
  inviteLookup(),
  signedOutRefresh,
  ...makeHandlers(bigCommunityScenario),
];

/** A community's custom link on a server that isn't open: sign in, no register form. */
const customLinkStory = (settings: Parameters<typeof oidcSettings>[0], code = 'couch-co-op'): LadleStoryComponent => {
  const Screen = story();
  Screen.msw = [
    oidcSettings(settings),
    inviteLookup({ ...INVITE, code, maxUses: null, validUntil: null, createdBy: null, allowsSignUp: false }),
    signedOutRefresh,
    ...makeHandlers(bigCommunityScenario),
  ];
  return Screen;
};

export const CustomLinkInviteOnly = customLinkStory({ provider: false });
export const CustomLinkClosed = customLinkStory({ provider: false, registrationMode: 'CLOSED' });
/** The provider's button stays above Sign in. */
export const CustomLinkWithProvider = customLinkStory({});
export const CustomLinkProviderOnly = customLinkStory({ passwordSignIn: false });
export const CustomLinkClosedWithProvider = customLinkStory({ registrationMode: 'CLOSED' });
