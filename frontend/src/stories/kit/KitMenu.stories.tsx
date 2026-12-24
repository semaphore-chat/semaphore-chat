import { useState } from 'react';
import { Button, Menu, type MenuEntry, type MenuProps, type MenuRowItem } from '../../kit';
import type { IntensityName, ModeName } from '../../theme/derive/derivePalette';
import { tokens } from '../../theme/generated/tokens';
import { KitStage } from '../fixtures/kitStory';
import { PageBehind } from './kitOverlayAnchor';
import { useAnchor } from './useAnchor';

const noop = () => undefined;

const ITEMS: MenuEntry[] = [
  { id: 'reply', label: 'Reply', icon: 'Reply', shortcut: ['R'], onSelect: noop },
  { id: 'thread', label: 'Start thread', icon: 'MessageSquare', shortcut: ['T'], onSelect: noop },
  { id: 'pin', label: 'Pin message', icon: 'Pin', disabled: true, onSelect: noop },
  { id: 'copy', label: 'Copy link', icon: 'Link', onSelect: noop },
  { id: 'd1', divider: true },
  { id: 'delete', label: 'Delete message', icon: 'Trash2', tone: 'danger', shortcut: ['Shift', 'D'], onSelect: noop },
];

function OpenMenu({
  placement,
  items = ITEMS,
  anchorAt = 'start',
}: { placement?: MenuProps['placement']; items?: MenuEntry[]; anchorAt?: 'start' | 'end' | 'bottom-end' }) {
  const [anchor, ref] = useAnchor();
  const [open, setOpen] = useState(true);
  const justify = anchorAt === 'start' ? 'flex-start' : 'flex-end';
  return (
    <>
      <div
        style={{
          display: 'flex',
          justifyContent: justify,
          alignItems: anchorAt === 'bottom-end' ? 'flex-end' : 'flex-start',
          flex: 1,
          width: '100%',
        }}
      >
        <Button ref={ref} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(true)}>
          Message options
        </Button>
      </div>
      <Menu
        open={open}
        anchor={anchor}
        onClose={() => setOpen(false)}
        label="Message options"
        items={items}
        placement={placement}
      />
    </>
  );
}

const Page = ({ mode, base, intensity, children }: { mode: ModeName; base?: string; intensity?: IntensityName; children: React.ReactNode }) => (
  <KitStage mode={mode} base={base} intensity={intensity}>
    <PageBehind />
    {children}
  </KitStage>
);

/** Icons, shortcuts, a divider, a danger item and a disabled item. */
export const Open = () => (
  <Page mode="dark">
    <OpenMenu />
  </Page>
);

export const OpenLight = () => (
  <Page mode="light">
    <OpenMenu />
  </Page>
);

export const OpenTinted = () => (
  <Page mode="dark" base="#0d9488" intensity="vibrant">
    <OpenMenu />
  </Page>
);

/** The anchor at the bottom right: the menu opens upward and ends at the anchor's right edge. */
export const Placements = () => (
  <KitStage mode="dark">
    <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: `calc(100dvh - ${4 * tokens.layout.gutter}px)` }}>
      <OpenMenu placement="top-end" anchorAt="bottom-end" />
    </div>
  </KitStage>
);

const QUICK: MenuRowItem[] = [
  { id: '👍', glyph: '👍', label: 'Remove your thumbs up reaction', selected: true, onSelect: noop },
  { id: '❤️', glyph: '❤️', label: 'React with heart', selected: false, onSelect: noop },
  { id: '😂', glyph: '😂', label: 'React with laughing', selected: false, onSelect: noop },
  { id: '😮', glyph: '😮', label: 'React with surprised', selected: false, onSelect: noop },
  { id: '😢', glyph: '😢', label: 'React with sad', selected: false, onSelect: noop },
  { id: '🎉', glyph: '🎉', label: 'React with party', selected: false, onSelect: noop },
];
const withRow = (row: MenuRowItem[]): MenuEntry[] => [
  { id: 'quick', label: 'Quick reactions', row },
  { id: 'd0', divider: true },
  ...ITEMS,
];

/** A row of quick reactions on top, one already used. Focus starts below it, on the first ordinary item. */
export const ReactionRow = () => (
  <Page mode="dark">
    <OpenMenu items={withRow(QUICK)} />
  </Page>
);

export const ReactionRowLight = () => (
  <Page mode="light">
    <OpenMenu items={withRow(QUICK)} />
  </Page>
);

/** An item that cannot be chosen is dimmed and skipped by Left and Right. */
export const ReactionRowUnavailable = () => (
  <Page mode="dark">
    <OpenMenu items={withRow(QUICK.map((item, i) => (i === 1 || i === 5 ? { ...item, disabled: true } : item)))} />
  </Page>
);

/** No ordinary item can be chosen: focus starts on the menu itself, never on the row. */
export const ReactionRowOthersUnavailable = () => (
  <Page mode="dark">
    <OpenMenu items={withRow(QUICK).map((entry) => ('row' in entry || 'divider' in entry ? entry : { ...entry, disabled: true }))} />
  </Page>
);

/** A row with no items draws nothing. */
export const ReactionRowEmpty = () => (
  <Page mode="dark">
    <OpenMenu items={withRow([])} />
  </Page>
);
