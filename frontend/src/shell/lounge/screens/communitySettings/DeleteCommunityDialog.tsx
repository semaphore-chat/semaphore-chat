/**
 * "Delete community" (C4 U3a): the question, and the community's name typed to mean it, as Discord's "Delete Server"
 * (the kit's typed confirmation). Shown only with `DELETE_COMMUNITY`; the server checks it again. On success the
 * community is gone for everyone and the user lands home.
 */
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
  /** The community is gone: leave its screens. */
  onDeleted: () => void;
}): ConfirmDestructive {
  const { remove } = useDeleteCommunity(communityId);
  return useConfirmDestructive({
    title: `Delete ${name}?`,
    description: `This deletes ${name} for everyone: its channels, messages, roles and files. It can't be undone.`,
    confirmLabel: 'Delete community',
    phrase: { phrase: name, label: 'Community name' },
    run: () => remove(),
    errorMessage: (error) => {
      logger.error('Failed to delete the community:', error);
      return "Couldn't delete the community. Try again.";
    },
    onDone: onDeleted,
  });
}
