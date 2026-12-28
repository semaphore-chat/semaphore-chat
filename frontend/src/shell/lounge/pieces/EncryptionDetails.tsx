/** Turning encryption on and off, in the details of a 1:1 (#1576). */
import { useEffect, useRef, useState, type JSX } from 'react';
import { Button, Card, ChatLine, Icon, ListRow, Stack, Text, useToasts } from '../../../kit';
import { useChatEncryption } from '../../../data/chat/useChatEncryption';
import { askedTitle } from '../../../data/chat/encryptionModel';
import * as words from '../../../data/chat/encryptionWords';
import { TurnOffDialog, TurnOnDialog } from '../screens/chat/EncryptionDialogs';

interface Props {
  chat: string;
  other: string;
  me: string;
  name: string;
}

/** Each chat its own: what one saw of a failure is never dismissed as another's. */
export function EncryptionDetails(props: Props): JSX.Element {
  return <ChatEncryptionDetails key={props.chat} {...props} />;
}

function ChatEncryptionDetails({ chat, other, me, name }: Props): JSX.Element | null {
  const toasts = useToasts();
  const encryption = useChatEncryption({
    chat,
    other,
    me,
    kind: { isGroup: false, others: 1 },
    onFailed: (message) => void toasts.show({ tone: 'danger', message }),
  });
  const { details, busy, snapshot } = encryption;
  const [asking, setAsking] = useState<'on' | 'off' | null>(null);
  // A failure was seen here: the next visit starts afresh
  const seen = useRef<number[]>([]);
  seen.current = snapshot.tells
    .filter((tell) => (tell.what.type === 'could_not_turn_on' || tell.what.type === 'could_not_turn_off') && tell.what.chat === chat)
    .map((tell) => tell.id);
  const dismiss = encryption.dismiss;
  const dismissRef = useRef(dismiss);
  dismissRef.current = dismiss;
  useEffect(() => () => seen.current.forEach((id) => dismissRef.current(id)), [chat]);

  if (details === null) return null;
  const retry = (on: boolean) => (
    <Button variant="soft" size="sm" loading={busy} onClick={() => void encryption.turn(on)}>
      {words.TRY_AGAIN}
    </Button>
  );
  const content = (() => {
    switch (details.state) {
      case 'off':
        return (
          <ListRow
            size="lg"
            wrap
            leading={<Icon name="MessageSquareLock" />}
            primary={words.TURN_ON_ROW}
            secondary={words.TURN_ON_ROW_HINT}
            onClick={() => setAsking('on')}
          />
        );
      case 'not_ready':
        return (
          <ListRow
            size="lg"
            wrap
            disabled
            leading={<Icon name="MessageSquareLock" />}
            primary={words.TURN_ON_ROW}
            secondary={details.who === 'me' ? words.SAY_YES_FIRST : words.needsUpdate(name)}
            onClick={() => {}}
          />
        );
      case 'failed_on':
        return (
          <Card>
            <Text as="p">
              {{ other: words.COULD_NOT_TURN_ON, often: words.CHANGED_TOO_OFTEN, full: words.CANT_CHANGE_ANY_MORE }[details.reason]}
            </Text>
            {details.reason === 'other' && <Stack direction="row" gap="sm">{retry(true)}</Stack>}
          </Card>
        );
      case 'asked': {
        const title = askedTitle(details.asked, { me, name, deviceId: snapshot.deviceId });
        return (
          <ChatLine variant="card" title={title} text={words.STOPPED_SENDING}>
            {details.canChoose && (
              <>
                <Button variant="soft" size="sm" loading={busy} onClick={() => void encryption.writeReadable()}>
                  {words.WRITE_WITHOUT}
                </Button>
                <Button variant="primary" size="sm" disabled={busy} onClick={() => void encryption.turn(true)}>
                  {words.TURN_BACK_ON}
                </Button>
              </>
            )}
          </ChatLine>
        );
      }
      case 'turning':
        return (
          <Card>
            <Text as="p">{details.to === 'on' ? words.TURNING_ON : words.TURNING_OFF}</Text>
            <Stack direction="row" gap="sm">
              <Button variant="soft" size="sm" loading={busy} onClick={() => void encryption.cancelTurn()}>
                {words.CANCEL}
              </Button>
            </Stack>
          </Card>
        );
      case 'on':
        return (
          <Card>
            <Stack direction="row" gap="sm">
              <Icon name="MessageSquareLock" tone="accent" />
              <Stack gap="xs" fill>
                <Text variant="bodyStrong">{words.ON_TITLE}</Text>
              </Stack>
            </Stack>
            <Text as="p" variant="meta" tone="secondary">
              {words.KEEP_A_COPY}
            </Text>
            {details.offFailed && (
              <Text as="p" tone="danger">
                {words.COULD_NOT_TURN_OFF}
              </Text>
            )}
            {details.canTurnOff && (
              <Stack direction="row" gap="sm">
                {details.offFailed ? (
                  retry(false)
                ) : (
                  <Button variant="soft" size="sm" loading={busy} onClick={() => setAsking('off')}>
                    {words.TURN_OFF}
                  </Button>
                )}
              </Stack>
            )}
          </Card>
        );
    }
  })();
  return (
    <>
      {content}
      <TurnOnDialog name={name} open={asking === 'on'} onClose={() => setAsking(null)} onConfirm={() => void encryption.turn(true)} />
      <TurnOffDialog name={name} open={asking === 'off'} onClose={() => setAsking(null)} onConfirm={() => void encryption.turn(false)} />
    </>
  );
}
