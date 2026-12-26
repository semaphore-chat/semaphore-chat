/**
 * A dialog that is a bottom sheet on a phone (the channel editor's and create dialog's frame, #848 C4 U3a part 2): the
 * kit's Dialog at compact and wide, its Sheet below, with the same title, description, body and actions.
 */
import { useRef, type JSX, type ReactNode } from 'react';
import { Dialog, Sheet, Stack, Text, useWidthRange, type DialogCloseReason, type SheetCloseReason } from '../../../../kit';

export interface AdaptiveDialogProps {
  open: boolean;
  onClose(reason: DialogCloseReason | SheetCloseReason): void;
  title: string;
  description?: string;
  children: ReactNode;
  actions: ReactNode;
  size?: 'sm' | 'md' | 'lg';
  /** The Dialog's `scroll`; a Sheet always keeps its actions in view. */
  scroll?: 'dialog' | 'body';
  /**
   * Stay a dialog (or a sheet) as it is now, whatever the width does: swapping them remounts the content, which
   * would lose what it holds (a replay trim).
   */
  keepShape?: boolean;
}

export function AdaptiveDialog({
  open,
  onClose,
  title,
  description,
  children,
  actions,
  size = 'sm',
  scroll,
  keepShape = false,
}: AdaptiveDialogProps): JSX.Element {
  const narrow = useWidthRange() === 'phone';
  const held = useRef(narrow);
  if (!keepShape) held.current = narrow;
  const phone = held.current;
  if (phone) {
    return (
      <Sheet open={open} onClose={onClose} title={title} actions={actions}>
        <Stack gap="md">
          {description !== undefined && (
            <Text tone="secondary" as="p">
              {description}
            </Text>
          )}
          {children}
        </Stack>
      </Sheet>
    );
  }
  return (
    <Dialog open={open} onClose={onClose} title={title} description={description} actions={actions} size={size} scroll={scroll}>
      {children}
    </Dialog>
  );
}
