/**
 * The inbox's last messages of encrypted chats (#1576): which DMs get the icon, and the words this tab could open.
 * Opened text stays in memory, as the chat's does.
 *
 * Headless: no UI imports.
 */
import { useCallback, useEffect, useState } from 'react';
import type { DmGroupResponseDto } from '../../api-client/types.gen';
import { openMessages, subscribeOpenedLate } from '../../e2ee/chat/opener';
import { openedOf } from '../../e2ee/chat/openedStore';
import { EMPTY_MESSAGE_FIELDS, type Message, type Span } from '../../types/message.type';
import { useE2eeView } from '../e2eeDevices';
import { encryptedChat } from './encryptionModel';

export interface EncryptedPreview {
  readonly encrypted: boolean;
  /** The last message's opened text; null while it isn't open here (or isn't encrypted). */
  readonly spans: readonly Span[] | null;
  /** The opened last message names a file. */
  readonly files?: boolean;
}

const openedLast = (group: DmGroupResponseDto) => {
  const last = group.lastMessage;
  const opened = last?.sealed ? openedOf(last.id) : undefined;
  return opened && opened.sealed === last!.sealed ? opened : undefined;
};

const openedWords = (group: DmGroupResponseDto): readonly Span[] | null => openedLast(group)?.spans ?? null;

export function useEncryptedPreviews(
  groups: readonly DmGroupResponseDto[] | undefined,
): (group: DmGroupResponseDto) => EncryptedPreview {
  const { chats, saves } = useE2eeView();
  const [opened, setOpened] = useState(0);
  useEffect(() => subscribeOpenedLate(() => setOpened((n) => n + 1)), []);
  useEffect(() => {
    let current = true;
    for (const group of groups ?? []) {
      const last = group.lastMessage;
      if (!last?.sealed || openedWords(group) !== null) continue;
      const row = {
        ...EMPTY_MESSAGE_FIELDS,
        id: last.id,
        authorId: last.authorId,
        directMessageGroupId: group.id,
        spans: [],
        attachments: [],
        reactions: [],
        sentAt: last.sentAt,
        sealed: last.sealed,
        revision: last.revision,
      } as unknown as Message;
      void openMessages(group.id, [row]).then(([result]) => {
        if (current && result?.sealedState?.state === 'open') setOpened((n) => n + 1);
      });
    }
    return () => {
      current = false;
    };
    // `saves`: a key or a list arrived
  }, [groups, saves]);
  return useCallback(
    (group) => {
      const view = chats[group.id];
      return {
        encrypted: view ? encryptedChat(view) : group.lastMessage?.revision !== undefined,
        spans: openedWords(group),
        ...(openedLast(group)?.files?.length ? { files: true } : {}),
      };
    },
    // `opened` counts texts that arrived
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [chats, opened],
  );
}
