/**
 * A mention's actions (Mark as read, Dismiss) as asked for on its row: a Menu at the cursor or beside the row for a
 * right-click or the keyboard, a Sheet for a long press.
 */
import { useState, type JSX } from 'react';
import { Icon, ListRow, Menu, Sheet, Stack, type IconName, type RowActionsRequest } from '../../../../kit';
import type { InboxMention } from '../../../../data/inbox';
import type { MentionAction } from './InboxRows';

export interface MentionActionsProps {
  mention: InboxMention;
  request: RowActionsRequest;
  onAction(id: string, action: MentionAction): void;
  onClose(): void;
}

export function MentionActions({ mention, request, onAction, onClose }: MentionActionsProps): JSX.Element {
  const [open, setOpen] = useState(true);
  const actions: { id: MentionAction; label: string; icon: IconName }[] = [
    ...(mention.read ? [] : [{ id: 'read' as const, label: 'Mark as read', icon: 'Check' as const }]),
    { id: 'dismiss', label: 'Dismiss', icon: 'X' },
  ];
  const close = () => {
    setOpen(false);
    onClose();
  };
  const choose = (action: MentionAction) => {
    close();
    onAction(mention.id, action);
  };
  if (request.via !== 'touch') {
    return (
      <Menu
        open={open}
        anchor={request.anchor}
        {...(request.via === 'pointer' ? { point: { x: request.x, y: request.y } } : {})}
        onClose={close}
        label={`Actions for ${mention.title}`}
        items={actions.map((action) => ({ id: action.id, label: action.label, icon: action.icon, onSelect: () => choose(action.id) }))}
      />
    );
  }
  return (
    <Sheet open={open} onClose={close} title={mention.title} opener={request.anchor}>
      <Stack gap="xs">
        {actions.map((action) => (
          <ListRow key={action.id} primary={action.label} leading={<Icon name={action.icon} size="md" tone="secondary" />} onClick={() => choose(action.id)} />
        ))}
      </Stack>
    </Sheet>
  );
}
