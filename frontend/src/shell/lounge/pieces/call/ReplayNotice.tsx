/**
 * The line that says whose replay includes voices (`data/replayNotice`), in the call bar and in the call view's
 * controls. One sentence per person, one Settings link and one Dismiss. It takes no focus and makes no sound;
 * screen readers are told once by `ReplayNoticeHost`, so the alert itself is a quiet note. In a short window or with
 * the keyboard up it is one line, with the names last (they are what may be cut), so the call's controls keep their room.
 */
import { useCallback, useRef, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert, useAnnounce, useKeyboardInset, useShortWindow } from '../../../../kit';
import { replayLine, useReplayNotice, useReplayNoticeHost, type ReplayPerson } from '../../../../data/replayNotice';
import { userSettingsPath } from '../../screens/settings/sections';

export interface ReplayNoticeViewProps {
  people: readonly ReplayPerson[];
  onSettings(): void;
  onDismiss(): void;
}

/** The neighbor that stays when the notice goes: the first button after it (the call's bar or controls). */
function controlAfter(from: HTMLElement): HTMLElement | null {
  for (let element: HTMLElement | null = from; element; element = element.parentElement) {
    const button = element.nextElementSibling?.querySelector<HTMLElement>('button');
    if (button) return button;
  }
  return null;
}

export function ReplayNoticeView({ people, onSettings, onDismiss }: ReplayNoticeViewProps): JSX.Element | null {
  const short = useShortWindow();
  const keyboard = useKeyboardInset() > 0;
  const oneLine = short || keyboard;
  const root = useRef<HTMLDivElement>(null);
  if (people.length === 0) return null;
  const dismiss = () => {
    // Only when the focus would go with the notice.
    if (root.current?.contains(document.activeElement)) controlAfter(root.current)?.focus();
    onDismiss();
  };
  return (
    <div ref={root} data-testid="lounge-replay-notice">
      <Alert
        severity="info"
        announce={false}
        oneLine={oneLine}
        action={{ label: 'Settings', onClick: onSettings }}
        onClose={dismiss}
      >
        {oneLine
          ? `Replay includes voices: ${people.map((person) => person.name).join(', ')}`
          : people.map((person) => <div key={person.id}>{replayLine(person.name)}</div>)}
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
