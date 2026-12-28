/**
 * What stands in the composer's place of an encrypted chat where a send would not go (#1576): each
 * says why, and offers the way out there is.
 */
import { useState, type JSX, type ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';
import { Button, ChatLine, Composer } from '../../../../kit';
import type { DevicesOffer } from '../../../../e2ee/rules';
import type { ChatEncryption } from '../../../../data/chat/useChatEncryption';
import { askedTitle } from '../../../../data/chat/encryptionModel';
import * as words from '../../../../data/chat/encryptionWords';
import * as deviceWords from '../../../../data/e2eeDeviceWords';
import { useStartOver } from '../../../../data/startOver';
import { StartOverDialog } from '../../pieces/devices/StartOverDialog';
import { userSettingsPath } from '../settings/sections';
import { NotMeDialog, UseDevicesDialog } from './EncryptionDialogs';

const none = () => {};

/** Above the box while encryption is being turned on or off: a send waits meanwhile. */
export function TurningNotice({ encryption }: { encryption: ChatEncryption }): JSX.Element | null {
  const turning = encryption.view?.turning;
  if (!turning) return null;
  return (
    <ChatLine variant="card" title={turning === 'on' ? words.TURNING_ON : words.TURNING_OFF}>
      <Button variant="soft" size="sm" loading={encryption.busy} onClick={() => void encryption.cancelTurn()}>
        {words.CANCEL}
      </Button>
    </ChatLine>
  );
}

/** A one-line notice where the field would be. */
function Notice({ text, action }: { text: string; action?: { label: string; onClick: () => void } }): JSX.Element {
  return <Composer label={text} value="" onChange={none} onSubmit={none} notice={{ text, icon: 'MessageSquareLock', action }} />;
}

function Choice({ title, text, children }: { title: string; text?: string; children?: ReactNode }): JSX.Element {
  return (
    <ChatLine variant="card" title={title} {...(text === undefined ? {} : { text })}>
      {children}
    </ChatLine>
  );
}

export function EncryptionBox({ encryption, me, name }: { encryption: ChatEncryption; me: string; name: string }): JSX.Element | null {
  const { box, snapshot, busy } = encryption;
  const startOver = useStartOver();
  /** What the dialog asks about, as it was when it was opened. */
  const [asking, setAsking] = useState<DevicesOffer | null>(null);
  const [notMe, setNotMe] = useState(false);
  const navigate = useNavigate();
  const mine = encryption.view?.offers?.find((offer) => offer.user === me);
  const write = (
    <Button variant="soft" loading={busy} onClick={() => void encryption.writeReadable()}>
      {words.WRITE_WITHOUT}
    </Button>
  );
  const retry = (
    <Button variant="soft" onClick={encryption.again}>
      {words.TRY_AGAIN}
    </Button>
  );
  const content = (() => {
    switch (box.kind) {
      case 'none':
        return null;
      case 'turning':
        return <TurningNotice encryption={encryption} />;
      case 'asked': {
        const title = askedTitle(box.asked, { me, name, deviceId: snapshot.deviceId });
        return (
          <Choice title={title} text={words.STOPPED_SENDING}>
            {write}
            <Button variant="primary" disabled={busy} onClick={() => void encryption.turn(true)}>
              {words.TURN_BACK_ON}
            </Button>
          </Choice>
        );
      }
      case 'finishing':
        return (
          <Choice title={words.FINISHING}>
            {retry}
            {write}
          </Choice>
        );
      case 'waiting':
        return (
          <>
            <ChatLine variant="card" icon="MessageSquareLock" title={words.WAITING_TITLE} text={words.WAITING_BODY}>
              <Button variant="soft" onClick={startOver.open}>
                {deviceWords.NO_DEVICES}
              </Button>
            </ChatLine>
            <Notice text={words.WAITING_BOX} />
          </>
        );
      case 'stopped':
        if (box.why === 'removed') return <Notice text={deviceWords.REMOVED} />;
        if (box.why === 'forked')
          return (
            <Choice title={deviceWords.DISAGREE} text={words.FORKED_HINT}>
              {mine && (
                <Button variant="soft" loading={busy} onClick={() => setAsking(mine)}>
                  {words.USE_SERVER_DEVICES}
                </Button>
              )}
              <Button variant="soft" onClick={startOver.open}>
                {deviceWords.START_OVER}
              </Button>
            </Choice>
          );
        return (
          <Choice title={words.STARTED_OVER_ELSEWHERE}>
            <Button variant="soft" loading={busy} onClick={() => void encryption.thatWasMe()}>
              {words.THAT_WAS_ME}
            </Button>
            <Button variant="soft" onClick={() => setNotMe(true)}>
              {words.NOT_ME}
            </Button>
          </Choice>
        );
      case 'no_keys':
        return (
          <Choice title={words.NO_KEYS}>
            {retry}
            {box.write && write}
          </Choice>
        );
      case 'too_old':
        return <Notice text={deviceWords.TOO_OLD_BROWSER} />;
      case 'too_new':
        return (
          <Choice title={words.UPDATE_TO_WRITE}>
            <Button variant="soft" onClick={() => window.location.reload()}>
              {deviceWords.RELOAD}
            </Button>
            {box.write && write}
          </Choice>
        );
    }
  })();
  // The dialog outlives its button: the box can change while it is open
  return (
    <>
      {content}
      <NotMeDialog
        open={notMe}
        onClose={() => setNotMe(false)}
        onDevices={() => void navigate(userSettingsPath('sessions'))}
        onStartOver={startOver.open}
      />
      <StartOverDialog startOver={startOver} />
      <UseDevicesDialog
        name={null}
        open={asking !== null}
        onClose={() => setAsking(null)}
        onConfirm={() => asking && void encryption.useServerDevices(asking)}
      />
    </>
  );
}
