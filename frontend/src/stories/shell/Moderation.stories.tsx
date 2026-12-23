/**
 * Moderation from a member list (`pieces/moderation`): the row's menu (a Sheet on a phone) by permission and state,
 * and the ban, kick, timeout and remove-timeout dialogs, with a long name and a refusal.
 */
import { useState, type JSX } from 'react';
import { Button, useWidthRange, type RowActionsRequest } from '../../kit';
import type { MemberModeration } from '../../data/memberModeration';
import { ModerationDialogView, type ModerationDialogViewProps } from '../../shell/lounge/pieces/moderation/ModerationDialog';
import { PersonActionsView } from '../../shell/lounge/pieces/moderation/PersonActions';
import type { ModeName } from '../../theme/derive/derivePalette';
import { ClickOnMount } from '../fixtures/interactions';
import { KitStage } from '../fixtures/kitStory';

const noop = () => undefined;
const LONG_NAME = 'Maximilian Alexander von Extraordinarily-Long-Name of the Fourth Release Team';

const ready = (over: Partial<MemberModeration['options']> = {}, timedOut = false): MemberModeration => ({
  status: 'ready',
  options: { kick: true, timeout: true, ban: true, removeTimeout: true, outranks: true, ...over },
  timedOut,
});

interface ActionsProps {
  mode?: ModeName;
  name?: string;
  moderation?: MemberModeration;
  own?: boolean;
}

function Actions({ mode = 'dark', name = 'dropbear', moderation = ready(), own = false }: ActionsProps): JSX.Element {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const touch = useWidthRange() === 'phone';
  const request: RowActionsRequest | null = anchor === null ? null : { via: 'keyboard', anchor };
  return (
    <KitStage mode={mode}>
      <Button ref={(node) => setAnchor(node)}>{name}</Button>
      {request !== null && (
        <PersonActionsView
          open
          name={name}
          request={request}
          touch={touch}
          onViewProfile={noop}
          onMessage={own ? undefined : noop}
          moderation={moderation}
          onModerate={noop}
          onClose={noop}
        />
      )}
    </KitStage>
  );
}

/** Every permission over someone below you (a Sheet on a phone). */
export const Menu = () => <Actions />;
export const MenuLight = () => <Actions mode="light" />;
/** Only the timeout permission. */
export const TimeoutOnly = () => <Actions moderation={ready({ kick: false, ban: false })} />;
/** No moderation: your rank or above, or no permission. */
export const NoModeration = () => <Actions moderation={ready({ kick: false, timeout: false, ban: false })} />;
/** Your own row. */
export const Yourself = () => <Actions own moderation={ready({ kick: false, timeout: false, ban: false })} />;
/** Timed out already: Remove timeout. */
export const TimedOut = () => <Actions moderation={ready({}, true)} />;
/** What you may do is still being asked, and could not be asked. */
export const Checking = () => <Actions moderation={{ ...ready(), status: 'loading' }} />;
export const CheckFailed = () => <Actions moderation={{ ...ready(), status: 'error' }} />;
export const LongName = () => <Actions name={LONG_NAME} />;

type DialogProps = Partial<ModerationDialogViewProps> & { mode?: ModeName; temporary?: boolean };

/** The Temporary radio, pressed once on mount. */
const findTemporary = (): HTMLElement | undefined =>
  Array.from(document.querySelectorAll('label')).find((label) => label.textContent?.trim() === 'Temporary');

function ModerationDialogStory({ mode = 'dark', temporary = false, ...props }: DialogProps): JSX.Element {
  return (
    <KitStage mode={mode}>
      {temporary && <ClickOnMount find={findTemporary} />}
      <ModerationDialogView open kind="ban" name="dropbear" community="Couch Co-op" busy={false} error={null} onConfirm={noop} onClose={noop} {...props} />
    </KitStage>
  );
}

/** A ban: permanent until Temporary is picked. */
export const Ban = () => <ModerationDialogStory />;
export const BanTemporary = () => <ModerationDialogStory temporary />;
export const BanLight = () => <ModerationDialogStory mode="light" />;
export const Kick = () => <ModerationDialogStory kind="kick" />;
export const Timeout = () => <ModerationDialogStory kind="timeout" />;
export const RemoveTimeout = () => <ModerationDialogStory kind="remove-timeout" />;
/** While it is sent. */
export const Sending = () => <ModerationDialogStory kind="kick" busy />;
/** The server refused: its words, and the dialog stays. */
export const Refused = () => <ModerationDialogStory kind="kick" error="Cannot kick a user with equal or higher role" />;
export const LongNameDialog = () => <ModerationDialogStory kind="timeout" name={LONG_NAME} />;
export const LongCommunityName = () => (
  <ModerationDialogStory kind="kick" community="The Extraordinarily Long Community of Weekend Release Engineers and Friends" />
);
/** Lifting a timeout without outranking them. */
export const ReleaseOnly = () => <Actions moderation={ready({ kick: false, timeout: false, ban: false, outranks: false }, true)} />;
