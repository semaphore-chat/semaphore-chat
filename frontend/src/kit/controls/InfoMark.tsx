import { useState, type JSX } from 'react';
import type { IconName } from '../icons/generated';
import { Popover } from '../overlays/Popover';
import { Text } from '../typography/Text';
import { IconButton } from './IconButton';

export interface InfoMarkProps {
  icon: IconName;
  /** The sentence the mark stands for: its name, its tooltip, and what a press shows. */
  label: string;
}

/**
 * A mark on a person or a row that says one sentence: on hover and keyboard focus as a tooltip, and on a press
 * (the way on touch, which has no hover) in a small popover. Not for an action: that is an IconButton.
 */
export function InfoMark({ icon, label }: InfoMarkProps): JSX.Element {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [open, setOpen] = useState(false);
  return (
    <>
      <IconButton
        icon={icon}
        label={label}
        size="sm"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={(event) => {
          setAnchor(event.currentTarget);
          setOpen((now) => !now);
        }}
      />
      {anchor !== null && (
        <Popover open={open} anchor={anchor} onClose={() => setOpen(false)} label={label} padding="md">
          <Text>{label}</Text>
        </Popover>
      )}
    </>
  );
}
