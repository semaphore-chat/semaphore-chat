/**
 * Signing in with a code on the device that isn't signed in (`/#/link`, shell/lounge/auth/LinkScreen.tsx): every
 * step of data/codeSignIn, drawn from a view given here. The camera's picture is a drawn one: no story opens a
 * camera.
 */
import { useState } from 'react';
import { encodeQR } from 'qr';
import type { CodeSignIn, CodeSignInView } from '../../data/codeSignIn';
import { setCodeSignInNotice } from '../../data/codeSignInNotice';
import * as words from '../../data/deviceLinkWords';
import { ToastRegion } from '../../kit/display/ToastRegion';
import { LinkCard } from '../../shell/lounge/auth/LinkScreen';
import { useCodeSignInToast } from '../../shell/lounge/frame/useCodeSignInToast';
import { colourParams } from '../../theme/generated/colourParams';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { PublicShell } from '../fixtures/PublicShell';
import { KitFrameStage } from '../fixtures/kitStory';

const SERVER = 'chat.example.com';
const LONG_SERVER = 'semaphore.the-very-long-name-of-a-cooperative-society.example.organization';

/** A stand-in for what a camera would see: a code on a screen, slightly off centre. */
function fakeCamera(): MediaStream {
  const canvas = document.createElement('canvas');
  canvas.width = 640;
  canvas.height = 360;
  const context = canvas.getContext('2d');
  const rows = encodeQR('https://chat.example.com', 'raw', { border: 4 });
  const module = 7;
  const draw = () => {
    if (!context) return;
    context.fillStyle = colourParams.code.ink;
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.fillStyle = colourParams.code.paper;
    context.fillRect(200, 60, rows.length * module, rows.length * module);
    context.fillStyle = colourParams.code.ink;
    rows.forEach((row, y) =>
      row.forEach((dark, x) => {
        if (dark) context.fillRect(200 + x * module, 60 + y * module, module, module);
      }),
    );
  };
  draw();
  const stream = canvas.captureStream(10);
  const timer = setInterval(() => {
    if (stream.getTracks().every((track) => track.readyState === 'ended')) clearInterval(timer);
    else draw();
  }, 100);
  return stream;
}

function Card({ view, passwordSignIn = true }: { view: CodeSignInView; passwordSignIn?: boolean }) {
  const [videoRef] = useState(() => (video: HTMLVideoElement | null) => {
    if (!video || view.step !== 'scan' || view.camera !== 'on') return;
    video.muted = true;
    video.srcObject = fakeCamera();
    void video.play();
  });
  const nothing = () => undefined;
  const link: CodeSignIn = {
    view,
    passwordSignIn,
    submit: nothing,
    scan: nothing,
    videoRef,
    signInHere: nothing,
    openInApp: nothing,
    restart: nothing,
    retry: nothing,
    forget: nothing,
  };
  return <LinkCard link={link} brand="Home server" onPassword={nothing} onOpenApp={nothing} />;
}

function story(view: CodeSignInView, passwordSignIn?: boolean): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <PublicShell path="/link">
      <KitFrameStage mode="dark">
        <Card view={view} passwordSignIn={passwordSignIn} />
      </KitFrameStage>
    </PublicShell>
  );
  return Screen;
}

const enter = (over: Partial<Extract<CodeSignInView, { step: 'enter' }>> = {}): CodeSignInView => ({
  step: 'enter',
  alert: null,
  canScan: true,
  insecure: false,
  ...over,
});
const scan = (over: Partial<Extract<CodeSignInView, { step: 'scan' }>> = {}): CodeSignInView => ({
  step: 'scan',
  camera: 'on',
  hint: null,
  ...over,
});
const confirm = (over: Partial<Extract<CodeSignInView, { step: 'confirm' }>> = {}): CodeSignInView => ({
  step: 'confirm',
  server: SERVER,
  insecure: false,
  android: false,
  iPhone: false,
  ...over,
});
const waiting = (over: Partial<Extract<CodeSignInView, { step: 'waiting' }>> = {}): CodeSignInView => ({
  step: 'waiting',
  server: SERVER,
  digits: '482 913',
  secondsLeft: 107,
  alert: null,
  ...over,
});
const failed = (message: string): CodeSignInView => ({ step: 'failed', message });

export const Enter = story(enter());
export const EnterNoCamera = story(enter({ canScan: false }));
export const EnterNotACode = story(enter({ alert: words.NOT_A_SIGN_IN_CODE }));
export const EnterPlainHttp = story(enter({ canScan: false, insecure: true }));
export const PasswordsOff = story(enter(), false);

export const ScanStarting = story(scan({ camera: 'starting' }));
export const Scanning = story(scan());
export const ScanNotOurCode = story(scan({ hint: words.NOT_A_SIGN_IN_CODE }));
export const ScanOtherServer = story(scan({ hint: words.otherServer(LONG_SERVER) }));
export const CameraRefused = story(scan({ camera: 'refused' }));
export const CameraMissing = story(scan({ camera: 'none' }));
export const CameraInUse = story(scan({ camera: 'busy' }));
export const CameraFailed = story(scan({ camera: 'failed' }));

export const OpenedLink = story(confirm());
export const OpenedLinkAndroid = story(confirm({ android: true }));
export const OpenedLinkIPhone = story(confirm({ iPhone: true }));
export const OpenedLinkPlainHttpLongServer = story(confirm({ server: LONG_SERVER, insecure: true }));

export const Connecting = story({ step: 'connecting', server: SERVER, alert: null });
export const ConnectingRetrying = story({
  step: 'connecting',
  server: SERVER,
  alert: words.cantReachRetrying(SERVER),
});
export const Waiting = story(waiting());
export const WaitingLongServer = story(waiting({ server: LONG_SERVER }));
export const WaitingOffline = story(waiting({ alert: words.cantReachRetrying(SERVER) }));
export const SigningIn = story({ step: 'signingIn', server: SERVER });
export const AlreadySignedIn = story({ step: 'signedIn' });

export const SwitchedOff = story({ step: 'unavailable', message: words.SHOW_CODE_OFF, retry: false });
export const ServerTooOld = story({ step: 'unavailable', message: words.CODE_SERVER_TOO_OLD, retry: false });
export const Unreachable = story({ step: 'unavailable', message: words.cantReach(SERVER), retry: true });

export const Refused = story(failed(words.CODE_REFUSED));
export const AlreadyUsed = story(failed(words.CODE_USED));
export const Expired = story(failed(words.CODE_USED_UP));
export const NewerVersion = story(failed(words.CODE_NEEDS_NEWER_APP));
export const TooManyTries = story(failed(words.TOO_MANY_TRIES));
export const DidNotFinish = story(failed(words.CODE_DID_NOT_FINISH));

/** The notice the shell shows after the sign-in, naming the account: a long display name and the username. */
function SignedInToast() {
  useState(() => setCodeSignInNotice({ name: words.accountName('ana-l', 'Ana Lopez from the cooperative society') }));
  useCodeSignInToast();
  return <ToastRegion />;
}

export const SignedInNotice: LadleStoryComponent = () => (
  <PublicShell path="/link">
    <KitFrameStage mode="dark">
      <SignedInToast />
    </KitFrameStage>
  </PublicShell>
);
