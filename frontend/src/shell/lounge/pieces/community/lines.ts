/**
 * The words the community pieces put together from data: pure, so tests and stories share them.
 */
import type { IconName } from '../../../../kit';
import type { CallBarModel } from '../../../../data/callBar';
import type { UserCardCall, UserCardMic } from './UserCard';
import type { ChannelItem } from './ChannelSection';

/** "9 online" (the count of the people online, shown with "Who's around"); null when no source knows the number (then no number is shown). */
export function aroundLine(aroundCount: number | null): string | null {
  return aroundCount === null ? null : `${aroundCount.toLocaleString()} online`;
}

/**
 * The header's members button (shown while the members are not beside the list): its visible words and its name.
 * "12 online" / "12 online, show members"; with no count, "Members" for both.
 */
export function membersButtonText(aroundCount: number | null): { text: string; label: string } {
  const line = aroundLine(aroundCount);
  return line === null ? { text: 'Members', label: 'Members' } : { text: line, label: `${line}, show members` };
}

/** What the card says about the call: deafened wins (you hear nothing and cannot speak), then the mic. */
export function callState(call: UserCardCall): { icon: IconName; text: string } {
  if (call.deafened) return { icon: 'HeadphoneOff', text: 'Deafened' };
  switch (call.mic) {
    case 'serverMuted':
      return { icon: 'MicOff', text: 'Muted by a moderator' };
    case 'blocked':
      return { icon: 'MicOff', text: 'Listening only' };
    case 'pushToTalk':
      return { icon: 'Mic', text: call.keyLabel ? `Push to talk (${call.keyLabel})` : 'Push to talk' };
    case 'muted':
      return { icon: 'MicOff', text: 'Muted' };
    default:
      return { icon: 'Mic', text: 'Mic on' };
  }
}

/** The card's call state from the call bar model. */
export function callFromModel(model: CallBarModel): UserCardCall {
  const mic: UserCardMic = model.mic.serverMuted
    ? 'serverMuted'
    : model.mic.blocked
      ? 'blocked'
      : model.mic.mode !== 'toggle'
        ? 'pushToTalk'
        : model.mic.on
          ? 'on'
          : 'muted';
  return { mic, deafened: model.deafened, keyLabel: model.mic.keyLabel };
}


/** The words a row adds to its name after the channel's: its kind, privacy and mention count. */
export function channelTrailingLabel(channel: ChannelItem, mentions: number): string {
  return [
    channel.announcement ? 'announcement channel' : null,
    channel.isPrivate ? 'private' : null,
    mentions > 0 ? (mentions === 1 ? '1 mention' : `${mentions} mentions`) : null,
  ]
    .filter(Boolean)
    .join(', ');
}

