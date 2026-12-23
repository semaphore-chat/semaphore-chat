/**
 * "Delete community" (C4 U3a): the question, and the community's name typed to mean it, as Discord's "Delete Server"
 * (the kit's typed confirmation). Shown only with `DELETE_COMMUNITY`; the server checks it again. On success the
 * community is gone for everyone and the user lands home.
 */
import { useLayoutEffect, useRef } from 'react';
import { useConfirmDestructive, type ConfirmDestructive } from '../../../../kit';
import { useDeleteCommunity } from '../../../../data/communitySettings';
import { logger } from '../../../../utils/logger';

/** The question and the delete, for the community `communityId` named `name`. */
export function useDeleteCommunityConfirm({
  communityId,
  name,
  onDeleted,
}: {
  communityId: string;
  name: string;
  /** The community is gone: leave its screens. May be called after this screen has gone. */
  onDeleted: () => void;
}): ConfirmDestructive {
  const { remove } = useDeleteCommunity(communityId);
  const latest = useRef(onDeleted);
  useLayoutEffect(() => {
    latest.current = onDeleted;
  });
  const left = useRef<string | null>(null);
  const leave = () => {
    if (left.current === communityId) return;
    left.current = communityId;
    latest.current();
  };
  const confirm: ConfirmDestructive = useConfirmDestructive({
    title: `Delete ${name}?`,
    description: `This deletes ${name} for everyone: its channels, messages, roles and files. It can't be undone.`,
    confirmLabel: 'Delete community',
    phrase: { phrase: name, label: 'Community name' },
    run: async (signal) => {
      await remove();
      // A late answer (after the timeout, or the screen going): the kit drops it, so leave from here.
      if (!signal.aborted) return;
      confirm.dismiss();
      leave();
    },
    errorMessage: (error) => {
      logger.error('Failed to delete the community:', error);
      return "Couldn't delete the community. Try again.";
    },
    onDone: leave,
  });
  return confirm;
}
