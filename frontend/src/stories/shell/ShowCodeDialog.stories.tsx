/**
 * Settings > Sessions > "Sign in on your phone" (#1170): every step of the dialog. The row above it shows in the
 * `user-settings--sessions` stories.
 */
import type { JSX } from 'react';
import { ShowCodeDialog } from '../../shell/lounge/screens/settings/ShowCode';
import type { ShowCode, ShowCodeView } from '../../data/deviceLink';
import * as words from '../../data/deviceLinkWords';
import type { ModeName } from '../../theme/derive/derivePalette';
import { KitStage } from '../fixtures/kitStory';

export default { title: 'Shell / Sign-in code dialog' };

const nothing = () => {};

function dialog(view: ShowCodeView, mode: ModeName = 'dark') {
  const code: ShowCode = { view, open: nothing, prove: nothing, proveAtProvider: nothing, approve: nothing, close: nothing };
  const Story = (): JSX.Element => (
    <KitStage mode={mode}>
      <ShowCodeDialog code={code} onSeeDevices={nothing} />
    </KitStage>
  );
  return Story;
}

const prove = { step: 'prove', password: true, providerButton: null, busy: false, alert: null } as const;
const waiting = {
  step: 'waiting',
  qrText: `https://chat.example.com/#/link?v=1&s=${'Ab3_'.repeat(10)}xyz`,
  letters: 'KXRT-WMPB',
  server: 'chat.example.com',
  alert: null,
} as const;
const scanned = {
  step: 'scanned',
  kind: 'phone',
  deviceName: 'Pixel 8',
  digits: '482 913',
  approving: false,
  ready: true,
  alert: null,
} as const;

export const Checking = dialog({ step: 'checking' });
export const CheckFailed = dialog({ step: 'checkFailed' });

export const Prove = dialog(prove);
export const ProveLight = dialog(prove, 'light');
export const ProveWithProvider = dialog({ ...prove, providerButton: 'Sign in with Authentik' });
export const ProveProviderOnly = dialog({ ...prove, password: false, providerButton: 'Sign in with Authentik' });
export const ProveBusy = dialog({ ...prove, busy: true });
export const ProveWrongPassword = dialog({ ...prove, alert: words.WRONG_PASSWORD });
export const ProveRateLimited = dialog({ ...prove, alert: words.TOO_MANY_TRIES });

export const ProvePasswordsJustOff = dialog({
  ...prove,
  password: false,
  providerButton: 'Sign in with Authentik',
  alert: 'Password sign-in is turned off on this server. Use the other sign-in button.',
});

export const Waiting = dialog(waiting);
export const WaitingLight = dialog(waiting, 'light');
export const WaitingOffline = dialog({ ...waiting, alert: words.SHOW_CODE_OFFLINE });
export const WaitingLongAddress = dialog({ ...waiting, server: 'semaphorechatforthewholeextendedfamily.example-homelab.net:8443' });

export const Scanned = dialog(scanned);
export const ScannedLight = dialog(scanned, 'light');
export const ScannedComputer = dialog({ ...scanned, kind: 'computer', deviceName: 'Semaphore Chat on Windows' });
export const ScannedLongName = dialog({
  ...scanned,
  deviceName: 'AdaLovelacesExtraordinarilyLongAndUnbrokenPhoneNameThatGoesOnAndOn',
});
export const ScannedJustNow = dialog({ ...scanned, ready: false });
export const ScannedNoNumber = dialog({ ...scanned, digits: '' });
export const Approving = dialog({ ...scanned, approving: true });
export const ApprovingUnreachable = dialog({ ...scanned, alert: words.SHOW_CODE_UNREACHABLE });

export const Done = dialog({ step: 'done', kind: 'phone', deviceName: 'Pixel 8' });
export const DoneLight = dialog({ step: 'done', kind: 'phone', deviceName: 'Pixel 8' }, 'light');
export const Expired = dialog({ step: 'expired' });
export const CouldNotTell = dialog({ step: 'couldNotTell', kind: 'phone' });
export const NoWayToProve = dialog({ step: 'noWayToProve', passwordsOff: false });
export const NoWayToProvePasswordsOff = dialog({ step: 'noWayToProve', passwordsOff: true });
export const LocalAddress = dialog({ step: 'localAddress', host: 'localhost' });
export const Off = dialog({ step: 'off', justNow: false });
export const JustTurnedOff = dialog({ step: 'off', justNow: true });
