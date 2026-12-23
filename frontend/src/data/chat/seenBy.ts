/**
 * "Seen by" in a DM or group DM, after the native client (`messages/seen.rs`): one line under the reader's own
 * newest sent message, naming who has read up to it. The server gives only the other members' read watermarks
 * (never the reader's own), and the `readReceiptUpdated` handler keeps that cache live.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useMemo } from 'react';
import { useQuery } from '@tanstack/react-query';
import { readReceiptsControllerGetDmPeerReadsOptions } from '../../api-client/@tanstack/react-query.gen';
import type { DmGroupResponseDto, DmPeerReadDto } from '../../api-client/types.gen';
import { useDmGroup } from '../../hooks/useDmGroup';
import type { Message } from '../../types/message.type';
import { findLastEditableMessage } from './lastEditable';

/** Names the line spells out before "+N". */
export const SEEN_LINE_NAMES = 2;
/** Names the full list shows before "+N more", as classic's tooltip. */
export const SEEN_LIST_NAMES = 15;

export interface SeenReader {
  id: string;
  name: string;
  avatarFileId: string | null;
}

export interface SeenBy {
  /** The message the line goes under. */
  messageId: string;
  /** "Seen by Ava, Ben": up to two names. */
  names: string;
  /** "+3": the readers not named on the line. */
  more: string | null;
  /** "Seen by 4" (with one reader, "Seen by Ava"). */
  title: string;
  /** Who, earliest first, up to 15. */
  readers: readonly SeenReader[];
  /** Everyone who has seen it, named or not. */
  total: number;
}

/**
 * Who has seen `message` (the reader's own). Null when nobody has, or nobody who has can be named yet. Pure.
 */
export function toSeenBy(
  message: Pick<Message, 'id' | 'sentAt'>,
  peers: readonly DmPeerReadDto[],
  members: DmGroupResponseDto['members'],
  me: string,
): SeenBy | null {
  const sent = Date.parse(message.sentAt);
  const read = peers
    .filter((peer) => peer.userId !== me && Date.parse(peer.lastReadAt) >= sent)
    .sort((a, b) => Date.parse(a.lastReadAt) - Date.parse(b.lastReadAt));
  const readers: SeenReader[] = [];
  for (const peer of read) {
    const user = members.find((member) => member.userId === peer.userId)?.user;
    if (user === undefined) continue;
    readers.push({ id: user.id, name: user.displayName?.trim() || user.username, avatarFileId: user.avatarUrl ?? null });
    if (readers.length === SEEN_LIST_NAMES) break;
  }
  if (readers.length === 0) return null;
  const total = read.length;
  const named = readers.slice(0, SEEN_LINE_NAMES).map((reader) => reader.name);
  return {
    messageId: message.id,
    names: `Seen by ${named.join(', ')}`,
    more: total > named.length ? `+${total - named.length}` : null,
    title: total === 1 ? `Seen by ${readers[0].name}` : `Seen by ${total}`,
    readers,
    total,
  };
}

/**
 * The conversation's "Seen by" (`messages` oldest first). Stable while nothing it shows changes. Null while the
 * loaded window does not reach the present: your newest message in it may not be your newest.
 */
export function useSeenBy(dmGroupId: string, messages: Message[], me: string, reachesPresent: boolean): SeenBy | null {
  const { data: peers } = useQuery({
    ...readReceiptsControllerGetDmPeerReadsOptions({ path: { directMessageGroupId: dmGroupId } }),
    staleTime: 60_000,
  });
  const { data: group } = useDmGroup(dmGroupId);
  const target = useMemo(
    () => (reachesPresent ? findLastEditableMessage([...messages].reverse(), me) : null),
    [messages, me, reachesPresent],
  );
  return useMemo(
    () => (target === null || peers === undefined || group === undefined ? null : toSeenBy(target, peers, group.members ?? [], me)),
    [target, peers, group, me],
  );
}
