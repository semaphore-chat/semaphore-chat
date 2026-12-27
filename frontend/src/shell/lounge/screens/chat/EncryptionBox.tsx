/**
 * What stands in the composer's place of an encrypted chat where a send would not go (#1576): each
 * says why, and offers the way out there is.
 */
import type { JSX, ReactNode } from 'react';
import { Button, ChatLine, Composer, Stack } from '../../../../kit';
import type { ChatEncryption } from '../../../../data/chat/useChatEncryption';
import * as words from '../../../../data/chat/encryptionWords';
import * as deviceWords from '../../../../data/e2eeDeviceWords';
import { useStartOver } from '../../../../data/startOver';
import { StartOverDialog } from '../../pieces/devices/StartOverDialog';

const none = () => {};

/** A one-line notice where the field would be. */
function Notice({ text, action }: { text: string; action?: { label: string; onClick: () => void } }): JSX.Element {
  return <Composer label={text} value="" onChange={none} onSubmit={none} notice={{ text, icon: 'MessageSquareLock', action }} />;
}

function Choice({ title, text, children }: { title: string; text?: string; children?: ReactNode }): JSX.Element {
  return (
    <ChatLine variant="card" title={title} {...(text === undefined ? {} : { text })}>
      {children !== undefined && (
        <Stack direction="row" gap="sm" wrap justify="center">
          {children}
        </Stack>
      )}
    </ChatLine>
  );
}

export function EncryptionBox({ encryption, me, name }: { encryption: ChatEncryption; me: string; name: string }): JSX.Element | null {
  const { box, snapshot, busy } = encryption;
  const startOver = useStartOver();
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
      case 'asked': {
        const { user, device } = box.asked;
        const title =
          user !== me ? words.offLine(name) : device === snapshot.deviceId ? words.OFF_BY_ME : words.OFF_ELSEWHERE;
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
            <Choice title={deviceWords.DISAGREE} text="This can happen after the server was restored, or if someone has a device you removed.">
              <Button variant="soft" onClick={startOver.open}>
                {deviceWords.START_OVER}
              </Button>
            </Choice>
          );
        return (
          <Choice title="Your encrypted chats were started over on another device.">
            <Button variant="soft" loading={busy} onClick={() => void encryption.thatWasMe()}>
              {words.THAT_WAS_ME}
            </Button>
            <Button variant="soft" onClick={startOver.open}>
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
      <StartOverDialog startOver={startOver} />
    </>
  );
}
