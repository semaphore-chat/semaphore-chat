/**
 * The one builder of a person's moderation actions, for every menu that offers them (the member lists, the voice user
 * menu, Community settings > Members): Kick, Time out (or Remove timeout while they're timed out) and Ban, in the
 * native client's order. Only what the reader may do to this person is listed; while that is being asked, one
 * disabled line stands for them.
 */
import type { IconName, MenuEntry } from '../../../../kit';
import type { MemberModeration } from '../../../../data/memberModeration';
import type { ModerationKind } from './moderationRequest';

export type ModerationEntry = Extract<MenuEntry, { onSelect: () => void }>;

export function moderationEntries(moderation: MemberModeration, onModerate: (kind: ModerationKind) => void): ModerationEntry[] {
  const { status, options, timedOut } = moderation;
  if (status !== 'ready') {
    const label = status === 'loading' ? 'Checking permissions…' : "Couldn't check what you can do";
    return [{ id: 'moderation-status', label, disabled: true, onSelect: () => undefined }];
  }
  const entry = (kind: ModerationKind, label: string, icon: IconName, danger = false): ModerationEntry => ({
    id: kind,
    label,
    icon,
    tone: danger ? 'danger' : 'default',
    onSelect: () => onModerate(kind),
  });
  return [
    ...(options.kick ? [entry('kick', 'Kick', 'UserMinus')] : []),
    ...(timedOut
      ? options.removeTimeout
        ? [entry('remove-timeout', 'Remove timeout', 'TimerOff')]
        : []
      : options.timeout
        ? [entry('timeout', 'Time out', 'Timer')]
        : []),
    ...(options.ban ? [entry('ban', 'Ban', 'Ban', true)] : []),
  ];
}
