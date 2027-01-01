/**
 * useMessageActions Hook
 *
 * Encapsulates message editing and deletion logic.
 * Provides handlers and state management for message actions.
 */

import { useState, useCallback, useRef, useEffect, useMemo } from "react";
import { useMutation, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { findCachedChannel } from "../../hooks/useChannelMentionTarget";
import {
  messagesControllerUpdateMutation,
  messagesControllerRemoveMutation,
  messagesControllerAddReactionMutation,
  messagesControllerRemoveReactionMutation,
  channelsControllerFindOneOptions,
  channelsControllerGetMentionableChannelsOptions,
  aliasGroupsControllerGetCommunityAliasGroupsOptions,
} from "../../api-client/@tanstack/react-query.gen";
import type { Message as MessageType, FileMetadata, Span } from "../../types/message.type";
import { SpanType } from "../../types/message.type";
import {
  spansToText,
  parseMessageWithMentions,
  ownMentionsOf,
  type ChannelMention,
  type AliasMention,
} from "../../utils/mentionParser";
import {
  moderationControllerPinMessageMutation,
  moderationControllerUnpinMessageMutation,
} from "../../api-client/@tanstack/react-query.gen";

import { applyToMessage, replacedBy } from "../../socket-hub/messageSync";
import { logger } from "../../utils/logger";
import { serverErrorMessage } from "../../utils/serverErrorMessage";
import { draftLength, tooLongText, useMessageLimit, type DraftLength } from "./messageLimit";
import { byOperation } from '../../utils/operationKey';
import { editDm, guardDm, reactDm, reactsSealed } from './dmSend';
import { CANT_REACT } from './encryptionWords';
import { ChatEncryptedError } from '../../e2ee/chat/post';
import { shownReactions } from '../../e2ee/chat/reactions';
import { fitsEncrypted } from "../../e2ee/chat/outbox";
import { TOO_LONG } from "./encryptionWords";
import type { CreateMessageSpanDto } from "../../api-client/types.gen";

/** Said when a refused edit gives no reason of its own. */
export const EDIT_FAILED_TEXT = "Couldn't save your edit. Try again.";

/** The channels and alias groups an edit's text can name, besides the message's own. */
export interface EditMentionLists {
  channels: ChannelMention[];
  aliases: AliasMention[];
}

const NO_LISTS: EditMentionLists = { channels: [], aliases: [] };

/**
 * The lists the composer resolves a send against, for a message in a community channel (none in a DM). A list that
 * cannot be fetched is empty: the message's own mentions are kept without it.
 */
async function loadEditMentionLists(queryClient: QueryClient, channelId: string | null | undefined): Promise<EditMentionLists> {
  if (!channelId) return NO_LISTS;
  try {
    const { communityId } = await queryClient.ensureQueryData(channelsControllerFindOneOptions({ path: { id: channelId } }));
    const [channels, aliases] = await Promise.all([
      queryClient
        .ensureQueryData(channelsControllerGetMentionableChannelsOptions({ path: { communityId } }))
        .catch(() => []),
      queryClient
        .ensureQueryData(aliasGroupsControllerGetCommunityAliasGroupsOptions({ path: { communityId } }))
        .catch(() => []),
    ]);
    return { channels, aliases };
  } catch (error) {
    logger.error("Failed to load mention lists:", error);
    return NO_LISTS;
  }
}

/** The same lists, as far as they are already cached: for counting while typing, which fetches nothing. */
function cachedEditMentionLists(queryClient: QueryClient, channelId: string | null | undefined): EditMentionLists {
  if (!channelId) return NO_LISTS;
  const communityId =
    queryClient.getQueryData(channelsControllerFindOneOptions({ path: { id: channelId } }).queryKey)?.communityId ??
    findCachedChannel(queryClient, channelId)?.communityId;
  if (!communityId) return NO_LISTS;
  return {
    channels:
      queryClient.getQueryData(channelsControllerGetMentionableChannelsOptions({ path: { communityId } }).queryKey) ?? [],
    aliases:
      queryClient.getQueryData(aliasGroupsControllerGetCommunityAliasGroupsOptions({ path: { communityId } }).queryKey) ??
      [],
  };
}

/**
 * Pure: the spans an edit saves. The edited text is parsed back to spans, keeping the message's own mentions and
 * custom emoji (so editing never turns them back into literal text); never empty. `channelName` names the message's
 * own #channel mentions, as `spansToText` did for the edit field.
 */
export function editSpans(
  message: Pick<MessageType, "spans">,
  editText: string,
  channelName?: (channelId: string) => string | undefined,
  lists: EditMentionLists = NO_LISTS,
): Span[] {
  const mentionedUsers = message.spans
    .filter(span => span.type === SpanType.USER_MENTION && span.userId)
    .map(span => ({
      id: span.userId!,
      username: span.text?.replace('@', '') || 'user',
      displayName: span.text?.replace('@', '') || 'user',
    }));
  const messageEmojis = message.spans
    .filter(span => span.type === SpanType.EMOJI && span.emojiId)
    .map(span => ({
      id: span.emojiId!,
      name: (span.text || '').replace(/:/g, ''),
    }));
  const ownChannels = message.spans.flatMap(span => {
    const name = span.type === SpanType.CHANNEL_MENTION && span.channelId ? channelName?.(span.channelId) : undefined;
    return name ? [{ id: span.channelId!, name }] : [];
  });
  const ownAliases = message.spans
    .filter(span => span.type === SpanType.ALIAS_MENTION && span.aliasId)
    .map(span => ({ id: span.aliasId!, name: (span.text || '').replace('@', '') }));
  const parsed: Span[] = parseMessageWithMentions(
    editText,
    mentionedUsers,
    [...ownChannels, ...lists.channels],
    [...ownAliases, ...lists.aliases],
    messageEmojis,
    ownMentionsOf(message.spans, channelName),
  );
  return parsed.length > 0 ? parsed : [{ type: SpanType.PLAINTEXT, text: editText || '' }];
}

export interface UseMessageActionsReturn {
  isEditing: boolean;
  editText: string;
  editAttachments: FileMetadata[];
  stagedForDelete: boolean;
  isDeleting: boolean;
  showThreadDeleteConfirm: boolean;
  setEditText: (text: string) => void;
  handleEditClick: () => void;
  handleEditSave: () => Promise<void>;
  /** The edit against the server's message limit: the counter, and whether it is over (Save is off then). */
  editLength: DraftLength;
  /** Why the last save failed, in the server's words when it gave any; null otherwise. */
  editError: string | null;
  /** The text is too long for an encrypted chat; null otherwise. */
  editTooLong: string | null;
  /**
   * Another of my devices saved an edit meanwhile: what it says now, or null where that can't be opened here. The
   * edit stays open with mine; `handleEditSave` saves it on top of theirs.
   */
  editConflict: { readonly stored: string | null } | null;
  handleEditCancel: () => void;
  handleRemoveAttachment: (attachmentId: string) => void;
  handleDeleteClick: () => void;
  handleConfirmDelete: () => Promise<void>;
  /**
   * Deletes the message now, with no staging or animation delay, and rejects when the server refuses: for a
   * confirmation dialog that shows the failure (`useConfirmDestructive`). The cache is updated as
   * `handleConfirmDelete` does.
   */
  deleteMessage: () => Promise<void>;
  handleCancelDelete: () => void;
  handleConfirmThreadDelete: () => Promise<void>;
  handleCancelThreadDelete: () => void;
  /** Resolves with the words to say where an encrypted chat refused the change, else null. */
  handleReactionClick: (emoji: string) => Promise<string | null>;
  handleEmojiSelect: (emoji: string) => Promise<void>;
  handlePin: () => Promise<void>;
  handleUnpin: () => Promise<void>;
}

/**
 * Custom hook for managing message editing, deletion, and reactions
 */
export function useMessageActions(
  message: MessageType,
  currentUserId: string | undefined
): UseMessageActionsReturn {
  const queryClient = useQueryClient();

  // The reaction endpoints answer with the message's place and reactions only: the rest stays as it is.
  const applyReactions = (answer: { id: string; reactions: MessageType["reactions"] }) =>
    void applyToMessage(queryClient, message, (old) => ({ ...old, reactions: answer.reactions }));

  const { mutateAsync: updateMessageApi } = useMutation({
    ...messagesControllerUpdateMutation(),
    onSuccess: (updatedMessage) => {
      void applyToMessage(queryClient, updatedMessage, replacedBy(updatedMessage));
    },
  });

  const { mutateAsync: deleteMessageApi } = useMutation({
    ...messagesControllerRemoveMutation(),
    onSuccess: () => {
      void applyToMessage(queryClient, message, null);
    },
  });

  const { mutateAsync: addReactionApi } = useMutation({
    ...messagesControllerAddReactionMutation(),
    onSuccess: (updatedMessage) => {
      applyReactions(updatedMessage);
    },
  });

  const { mutateAsync: removeReactionApi } = useMutation({
    ...messagesControllerRemoveReactionMutation(),
    onSuccess: (updatedMessage) => {
      applyReactions(updatedMessage);
    },
  });

  const { mutateAsync: pinMessage } = useMutation({
    ...moderationControllerPinMessageMutation(),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: byOperation('moderationControllerGetPinnedMessages') });
    },
  });
  const { mutateAsync: unpinMessage } = useMutation({
    ...moderationControllerUnpinMessageMutation(),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: byOperation('moderationControllerGetPinnedMessages') });
    },
  });

  const [isEditing, setIsEditing] = useState(false);
  const [editText, setEditText] = useState("");
  const [editAttachments, setEditAttachments] = useState<FileMetadata[]>([]);
  const [editError, setEditError] = useState<string | null>(null);
  const [editConflict, setEditConflict] = useState<{ readonly stored: string | null } | null>(null);
  /** The revision the edit started from: the server refuses it if another was saved since. */
  const editBase = useRef<number | undefined>(undefined);
  const limit = useMessageLimit();
  const channelName = useCallback((id: string) => findCachedChannel(queryClient, id)?.name, [queryClient]);
  // The names the edit field was filled with: a rename mid-edit must not orphan the text.
  const [writtenNames, setWrittenNames] = useState(new Map<string, string | undefined>());
  const editChannelName = useCallback(
    (id: string) => (writtenNames.has(id) ? writtenNames.get(id) : channelName(id)),
    [writtenNames, channelName],
  );
  const editLength = useMemo(
    () =>
      isEditing
        ? draftLength(
            editSpans(message, editText, editChannelName, cachedEditMentionLists(queryClient, message.channelId)),
            limit,
          )
        : draftLength([], limit),
    [isEditing, message, editText, limit, editChannelName, queryClient],
  );
  const editTooLong = useMemo(
    () =>
      isEditing && message.sealedState && !fitsEncrypted(editSpans(message, editText), message.replyToId)
        ? TOO_LONG
        : null,
    [isEditing, message, editText],
  );
  // The save under way; cleared by cancel, which tells it to stop. Leaving the screen does not: it was asked for.
  const saveRef = useRef<{ done?: Promise<void> } | null>(null);
  const [stagedForDelete, setStagedForDelete] = useState(false);
  const [isDeleting, setIsDeleting] = useState(false);
  const [showThreadDeleteConfirm, setShowThreadDeleteConfirm] = useState(false);
  const deleteTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (deleteTimeoutRef.current) {
        clearTimeout(deleteTimeoutRef.current);
      }
    };
  }, []);

  const handleEditClick = useCallback(() => {
    // Convert all spans (including mentions) to editable text
    const names = new Map(
      message.spans.flatMap(span => (span.channelId ? [[span.channelId, channelName(span.channelId)] as const] : [])),
    );
    setWrittenNames(names);
    const fullText = spansToText(message.spans, id => names.get(id));
    setEditText(fullText);
    // Initialize edit attachments with current attachments
    setEditAttachments([...message.attachments]);
    setEditError(null);
    setEditConflict(null);
    editBase.current = message.revision ?? undefined;
    setIsEditing(true);
  }, [message.spans, message.attachments, message.revision, channelName]);

  const handleEditSave = useCallback((): Promise<void> => {
    if (!message.channelId && !message.directMessageGroupId) return Promise.resolve();
    // A second Enter while saving joins the save under way.
    if (saveRef.current) return saveRef.current.done ?? Promise.resolve();
    // The other device's text was never shown: nothing is saved over it
    if (editConflict && editConflict.stored === null) return Promise.resolve();
    const save: { done?: Promise<void> } = {};
    saveRef.current = save;
    const wanted = () => saveRef.current === save;

    save.done = (async () => {
      setEditError(null);
      setEditConflict(null);
      try {
        const lists = await loadEditMentionLists(queryClient, message.channelId);
        if (!wanted()) return;
        const parsedSpans = editSpans(message, editText, editChannelName, lists);
        // Over the limit the server refuses it: say so without asking.
        const length = draftLength(parsedSpans, limit);
        if (length.over) {
          setEditError(tooLongText(length.remaining));
          return;
        }

        // The API DTO requires every span field to be present (null when
        // unused); local Span uses optional fields instead. `specialKind`
        // is the one exception: the API accepts only the known @here /
        // @channel kinds, so an absent kind stays absent.
        const wireSpans: CreateMessageSpanDto[] = parsedSpans.map((span) => ({
          type: span.type,
          text: span.text ?? null,
          userId: span.userId ?? null,
          channelId: span.channelId ?? null,
          specialKind:
            span.specialKind === 'here' || span.specialKind === 'channel'
              ? (span.specialKind as CreateMessageSpanDto['specialKind'])
              : undefined,
          communityId: span.communityId ?? null,
          aliasId: span.aliasId ?? null,
          emojiId: span.emojiId ?? null,
        }));
        if (message.sealedState && !fitsEncrypted(parsedSpans, message.replyToId)) {
          setEditError(TOO_LONG);
          return;
        }
        const attachments = editAttachments.map(att => att.id);
        if (message.directMessageGroupId) {
          // A DM's edit goes the one way out of a DM (data/chat/dmSend.ts)
          const from = message.sealedState ? { ...message, revision: editBase.current } : message;
          const result = await editDm({ message: from, spans: wireSpans, attachments });
          if (result.type === 'failed') throw result.error;
          const stored = result.type === 'saved' ? result.message : result.stored;
          void applyToMessage(queryClient, stored, replacedBy(stored));
          // Another device saved meanwhile: its text is in the row, mine stays in the field
          if (result.type === 'conflict') {
            if (!wanted()) return;
            const open = !result.stored.sealedState || result.stored.sealedState.state === 'open';
            if (open) editBase.current = result.stored.revision ?? undefined;
            setEditConflict({ stored: open ? spansToText(result.stored.spans) : null });
            return;
          }
        } else {
          await updateMessageApi({
            path: { id: message.id },
            body: { spans: wireSpans, attachments },
          });
        }
        if (!wanted()) return;
        setIsEditing(false);
        setEditText("");
        setEditAttachments([]);
      } catch (error) {
        logger.error("Failed to update message:", error);
        if (wanted()) setEditError(serverErrorMessage(error, EDIT_FAILED_TEXT));
      } finally {
        if (wanted()) saveRef.current = null;
      }
    })();
    return save.done;
  }, [message, editText, editAttachments, updateMessageApi, limit, queryClient, editChannelName, editConflict]);

  const handleEditCancel = useCallback(() => {
    saveRef.current = null;
    setEditError(null);
    setEditConflict(null);
    setIsEditing(false);
    setEditText("");
    setEditAttachments([]);
  }, []);

  const handleRemoveAttachment = useCallback((attachmentId: string) => {
    setEditAttachments(prev => prev.filter(att => att.id !== attachmentId));
  }, []);

  const handleDeleteClick = useCallback(() => {
    if ((message.replyCount ?? 0) > 0) {
      setShowThreadDeleteConfirm(true);
    } else {
      setStagedForDelete(true);
    }
  }, [message.replyCount]);

  const handleConfirmDelete = useCallback(async () => {
    if (!message.channelId && !message.directMessageGroupId) return;

    setIsDeleting(true);

    // Wait for animation to complete before actually deleting
    deleteTimeoutRef.current = setTimeout(async () => {
      try {
        await deleteMessageApi({
          path: { id: message.id },
        });
      } catch (error) {
        logger.error("Failed to delete message:", error);
        setIsDeleting(false);
        setStagedForDelete(false);
      }
      deleteTimeoutRef.current = null;
    }, 300); // Match the animation duration
  }, [message.id, message.channelId, message.directMessageGroupId, deleteMessageApi]);

  const deleteMessage = useCallback(async () => {
    if (!message.channelId && !message.directMessageGroupId) return;
    await deleteMessageApi({ path: { id: message.id } });
  }, [message.id, message.channelId, message.directMessageGroupId, deleteMessageApi]);

  const handleCancelDelete = useCallback(() => {
    setStagedForDelete(false);
  }, []);

  const handleConfirmThreadDelete = useCallback(async () => {
    setShowThreadDeleteConfirm(false);
    await handleConfirmDelete();
  }, [handleConfirmDelete]);

  const handleCancelThreadDelete = useCallback(() => {
    setShowThreadDeleteConfirm(false);
  }, []);

  const addReaction = useCallback(async (emoji: string) => {
    if (message.directMessageGroupId) {
      // A readable reaction never goes into an encrypted chat
      const held = guardDm(message.directMessageGroupId, CANT_REACT);
      if (held) await held;
    }
    return addReactionApi({ body: { messageId: message.id, emoji } });
  }, [message.id, message.directMessageGroupId, addReactionApi]);

  /** Readable as ever, or sealed where the DM has to be (data/chat/dmSend.ts). */
  const changeReaction = useCallback(async (emoji: string, add: boolean): Promise<string | null> => {
    const remove = () => removeReactionApi({ body: { messageId: message.id, emoji } });
    const sealed = (refused?: 'encrypted' | 'unknown') =>
      reactDm({
        message,
        emoji,
        add,
        refused,
        apply: (change) => applyToMessage(queryClient, message, change),
        readable: {
          add: async () => (await addReaction(emoji)).reactions,
          remove: async () => (await remove()).reactions,
        },
      });
    if (reactsSealed(message)) return sealed();
    try {
      await (add ? addReaction(emoji) : remove());
      return null;
    } catch (error) {
      const refused =
        (error as { errorCode?: unknown } | null)?.errorCode === 'CHAT_ENCRYPTED'
          ? 'encrypted'
          : error instanceof ChatEncryptedError
            ? 'unknown'
            : null;
      if (add && message.directMessageGroupId && refused) return sealed(refused);
      throw error;
    }
  }, [message, queryClient, addReaction, removeReactionApi]);

  const handleReactionClick = useCallback(async (emoji: string) => {
    if (!currentUserId) return null;

    const reaction = shownReactions(message).find(r => r.emoji === emoji);
    const userHasReacted = reaction?.userIds?.includes(currentUserId) ?? false;

    try {
      return await changeReaction(emoji, !userHasReacted);
    } catch (error) {
      logger.error("Failed to update reaction:", error);
      return null;
    }
  }, [currentUserId, message, changeReaction]);

  const handleEmojiSelect = useCallback(async (emoji: string) => {
    try {
      await changeReaction(emoji, true);
    } catch (error) {
      logger.error("Failed to add reaction:", error);
    }
  }, [changeReaction]);

  const handlePin = useCallback(async () => {
    try {
      await pinMessage({ path: { messageId: message.id }, body: {} });
    } catch (error) {
      logger.error("Failed to pin message:", error);
    }
  }, [message.id, pinMessage]);

  const handleUnpin = useCallback(async () => {
    try {
      await unpinMessage({ path: { messageId: message.id }, body: {} });
    } catch (error) {
      logger.error("Failed to unpin message:", error);
    }
  }, [message.id, unpinMessage]);

  // Typing after a refused save: the old reason no longer applies.
  const changeEditText = useCallback((text: string) => {
    setEditText(text);
    setEditError(null);
  }, []);

  return {
    isEditing,
    editText,
    editAttachments,
    stagedForDelete,
    isDeleting,
    showThreadDeleteConfirm,
    setEditText: changeEditText,
    handleEditClick,
    handleEditSave,
    editLength,
    editError,
    editTooLong,
    editConflict,
    handleEditCancel,
    handleRemoveAttachment,
    handleDeleteClick,
    handleConfirmDelete,
    deleteMessage,
    handleCancelDelete,
    handleConfirmThreadDelete,
    handleCancelThreadDelete,
    handleReactionClick,
    handleEmojiSelect,
    handlePin,
    handleUnpin,
  };
}
