/**
 * The line that says whose replay includes voices (`data/replayNotice`), in the call bar and in the call view's
 * controls. One sentence per person, one Settings link and one Dismiss. It takes no focus and makes no sound;
 * screen readers are told once by `ReplayNoticeHost`, so the alert itself is a quiet note.
 */
import { useCallback, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert, useAnnounce } from '../../../../kit';
import { replayLine, useReplayNotice, useReplayNoticeHost, type ReplayPerson } from '../../../../data/replayNotice';
import { userSettingsPath } from '../../screens/settings/sections';

export interface ReplayNoticeViewProps {
  people: readonly ReplayPerson[];
  onSettings(): void;
  onDismiss(): void;
}

export function ReplayNoticeView({ people, onSettings, onDismiss }: ReplayNoticeViewProps): JSX.Element | null {
  if (people.length === 0) return null;
  return (
    <div data-testid="lounge-replay-notice">
      <Alert severity="info" announce={false} action={{ label: 'Settings', onClick: onSettings }} onClose={onDismiss}>
        {people.map((person) => (
          <div key={person.id}>{replayLine(person.name)}</div>
        ))}
      </Alert>
    </div>
  );
}

export function ReplayNotice(): JSX.Element | null {
  const { people, dismiss } = useReplayNotice();
  const navigate = useNavigate();
  return (
    <ReplayNoticeView people={people} onDismiss={dismiss} onSettings={() => navigate(userSettingsPath('privacy'))} />
  );
}

/** For the frame: renders nothing. */
export function ReplayNoticeHost(): null {
  const announce = useAnnounce();
  useReplayNoticeHost(useCallback((text: string) => announce(text), [announce]));
  return null;
}
