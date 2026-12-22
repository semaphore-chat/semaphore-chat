import { useEffect, useRef, useState } from 'react';
import { Icon, IconButton, Menu, Sheet, Text, type IconButtonSize, type IconButtonVariant } from '../../kit';
import { KitStage, Row } from '../fixtures/kitStory';
import { tokens } from '../../theme/generated/tokens';

const VARIANTS: IconButtonVariant[] = ['ghost', 'soft', 'primary', 'danger'];
const SIZES: IconButtonSize[] = ['sm', 'md', 'lg'];

const Grid = () => (
  <>
    {VARIANTS.map((variant) => (
      <Row key={variant} label={variant}>
        {SIZES.map((size) => (
          <IconButton key={size} icon="Settings" label="Settings" variant={variant} size={size} />
        ))}
      </Row>
    ))}
  </>
);

/** Four variants in three sizes, dark mode. */
export const Variants = () => (
  <KitStage mode="dark">
    <Grid />
  </KitStage>
);

/** Default, selected, disabled and loading, per variant. */
export const States = () => (
  <KitStage mode="dark">
    {VARIANTS.map((variant) => (
      <Row key={variant} label={variant}>
        <IconButton icon="Mic" label="Mute" variant={variant} />
        <IconButton icon="Mic" label="Mute" variant={variant} selected />
        <IconButton icon="Mic" label="Mute" variant={variant} disabled />
        <IconButton icon="Mic" label="Mute" variant={variant} loading />
      </Row>
    ))}
  </KitStage>
);

/** Keyboard focus ring. */
export const Focused = () => {
  const ref = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    ref.current?.focus();
  }, []);
  return (
    <KitStage mode="dark">
      <Row label="soft, focused">
        <IconButton ref={ref} icon="Settings" label="Settings" variant="soft" />
      </Row>
      <Grid />
    </KitStage>
  );
};

/** The grid in light mode. */
export const VariantsLight = () => (
  <KitStage mode="light">
    <Grid />
    <Row label="selected">
      <IconButton icon="Mic" label="Mute" selected />
    </Row>
  </KitStage>
);

/** The grid in the tinted palette (teal, vibrant). */
export const VariantsTinted = () => (
  <KitStage mode="dark" base="#0d9488" intensity="vibrant">
    <Grid />
    <Row label="selected">
      <IconButton icon="Mic" label="Mute" selected />
    </Row>
  </KitStage>
);

/** `badge` (a count over the corner, worded by `badgeMeaning`) and `current` (the Dock's ring), on each variant. */
export const BadgeAndCurrent = () => (
  <KitStage mode="dark">
    {VARIANTS.map((variant) => (
      <Row key={variant} label={variant}>
        <IconButton icon="Inbox" label="Inbox" variant={variant} badge={9} />
        <IconButton icon="Inbox" label="Inbox" variant={variant} badge={128} />
        <IconButton icon="Inbox" label="Inbox" variant={variant} current />
        <IconButton icon="Inbox" label="Inbox" variant={variant} current badge={3} />
        <IconButton icon="AtSign" label="Mentions" variant={variant} badge={1} badgeMeaning="mentions" />
      </Row>
    ))}
  </KitStage>
);

/** The same, light. */
export const BadgeAndCurrentLight = () => (
  <KitStage mode="light">
    <Row label="primary">
      <IconButton icon="Inbox" label="Inbox" variant="primary" badge={9} />
      <IconButton icon="Inbox" label="Inbox" variant="primary" current badge={3} />
      <IconButton icon="LayoutGrid" label="All communities" variant="soft" current />
    </Row>
  </KitStage>
);

/** A current button with keyboard focus: the focus ring sits outside the current ring, on the surface. */
function CurrentFocusedStage({ mode, base, intensity }: { mode: 'dark' | 'light'; base?: string; intensity?: 'minimal' | 'balanced' | 'vibrant' }) {
  const ref = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    ref.current?.focus();
  }, []);
  return (
    <KitStage mode={mode} base={base} intensity={intensity}>
      <Row label="current + badge, focused; then current, not focused">
        <IconButton ref={ref} icon="Inbox" label="Inbox" variant="primary" current badge={9} />
        <IconButton icon="Inbox" label="Inbox" variant="primary" current badge={9} />
        <IconButton icon="LayoutGrid" label="All communities" variant="soft" current />
      </Row>
    </KitStage>
  );
}

export const CurrentFocused = () => <CurrentFocusedStage mode="dark" />;
export const CurrentFocusedLight = () => <CurrentFocusedStage mode="light" />;
export const CurrentFocusedTinted = () => <CurrentFocusedStage mode="dark" base="#0d9488" intensity="vibrant" />;

/** Badge and current on a tinted palette. */
export const BadgeAndCurrentTinted = () => (
  <KitStage mode="dark" base="#0d9488" intensity="vibrant">
    <Row label="primary, soft">
      <IconButton icon="Inbox" label="Inbox" variant="primary" badge={9} />
      <IconButton icon="Inbox" label="Inbox" variant="primary" current badge={3} />
      <IconButton icon="LayoutGrid" label="All communities" variant="soft" current />
    </Row>
  </KitStage>
);

/** `aria-disabled`: still a Tab stop with its name, dimmed, and a press says why instead of acting. */
function UnavailableDemo() {
  const [said, setSaid] = useState(0);
  return (
    <Row label="aria-disabled (focusable), then disabled">
      <IconButton
        icon="MicOff"
        label="Mute"
        selected
        aria-disabled
        tip="Muted by a moderator"
        onUnavailablePress={() => setSaid((n) => n + 1)}
      />
      <IconButton icon="MicOff" label="Mute" selected disabled />
      <Text variant="meta" tone="secondary">
        <span data-testid="unavailable-said">{said === 0 ? 'Nothing said yet' : `Said "Muted by a moderator" ${said}×`}</span>
      </Text>
    </Row>
  );
}

export const Unavailable = () => (
  <KitStage mode="dark">
    <UnavailableDemo />
  </KitStage>
);

export const UnavailableLight = () => (
  <KitStage mode="light">
    <UnavailableDemo />
  </KitStage>
);

/** The live hold: the button fills while held, and the counts show each start and end exactly once. */
function HoldDemo() {
  const [held, setHeld] = useState(false);
  const [counts, setCounts] = useState({ starts: 0, ends: 0 });
  return (
    <>
      <Row label="hold to talk">
        <IconButton
          icon="Mic"
          label="Hold to talk"
          size="lg"
          variant={held ? 'primary' : 'soft'}
          hold={{
            onStart: () => {
              setHeld(true);
              setCounts((c) => ({ ...c, starts: c.starts + 1 }));
            },
            onEnd: () => {
              setHeld(false);
              setCounts((c) => ({ ...c, ends: c.ends + 1 }));
            },
          }}
        />
        <Text variant="meta" tone="secondary">
          <span data-testid="hold-state">{held ? 'Holding' : 'Not holding'}</span>
          {` · starts ${counts.starts} · ends ${counts.ends}`}
        </Text>
      </Row>
      <Row label="disabled">
        <IconButton icon="MicOff" label="Hold to talk" size="lg" variant="soft" disabled hold={{ onStart: () => {}, onEnd: () => {} }} />
      </Row>
    </>
  );
}

/** `hold`: a press-and-hold control (hold to talk). Sliding off keeps the hold; lifting ends it. */
export const Hold = () => (
  <KitStage mode="dark">
    <HoldDemo />
  </KitStage>
);

/** `hold` in light mode. */
export const HoldLight = () => (
  <KitStage mode="light">
    <HoldDemo />
  </KitStage>
);

/** Hovers every button in the box, as a mouse would, so the tooltips show without a visitor. */
function useHovered() {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.querySelectorAll('button').forEach((button) => {
      button.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, pointerType: 'mouse' }));
    });
  }, []);
  return box;
}

function TooltipDemo() {
  const box = useHovered();
  return (
    <div ref={box} style={{ display: 'flex', flexWrap: 'wrap', gap: tokens.space['3xl'] * 4, padding: `${tokens.space['3xl']}px ${tokens.space['3xl'] * 2}px` }}>
      <IconButton icon="Mic" label="Mute" variant="soft" />
      <IconButton icon="MicOff" label="Mute" tip="Muted by a moderator" variant="soft" aria-disabled />
      <IconButton icon="Trash2" label="Delete channel" variant="soft" disabled />
    </div>
  );
}

/** The tooltip: the label by default, `tip` instead of it, and on a disabled button. */
export const Tooltips = () => (
  <KitStage mode="dark">
    <TooltipDemo />
  </KitStage>
);

export const TooltipsLight = () => (
  <KitStage mode="light">
    <TooltipDemo />
  </KitStage>
);

function MenuOpenDemo() {
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const [open, setOpen] = useState(true);
  const box = useHovered();
  return (
    <div ref={box} style={{ padding: tokens.space['3xl'] }}>
      <IconButton ref={setAnchor} icon="Ellipsis" label="More" variant="soft" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(true)} />
      <Menu open={open && anchor !== null} anchor={anchor} onClose={() => setOpen(false)} label="More" items={[{ id: 'rename', label: 'Rename', onSelect: () => {} }]} />
    </div>
  );
}

/** Hovered while its menu is open: no tooltip over it. */
export const TooltipMenuOpen = () => (
  <KitStage mode="dark">
    <MenuOpenDemo />
  </KitStage>
);

function PlaygroundDemo() {
  const [menu, setMenu] = useState<HTMLButtonElement | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [sheet, setSheet] = useState(false);
  const [presses, setPresses] = useState({ button: 0, parent: 0 });
  const [order, setOrder] = useState(['Alpha', 'Beta']);
  const gap = tokens.space['3xl'] * 2;
  return (
    <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'flex-start', gap, padding: `${gap}px ${gap * 2}px` }}>
      <div style={{ display: 'flex', gap: tokens.space.xs }}>
        <IconButton icon="Mic" label="Mute" variant="soft" />
        <IconButton icon="Headphones" label="Deafen" variant="soft" />
      </div>
      {/* A clickable row around a disabled button: a press on the button must not reach it. */}
      {/* eslint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-static-element-interactions -- counts presses that should never arrive */}
      <div data-testid="parent" style={{ padding: tokens.space.lg }} onClick={() => setPresses((n) => ({ ...n, parent: n.parent + 1 }))}>
        <IconButton icon="Trash2" label="Delete channel" variant="soft" disabled onClick={() => setPresses((n) => ({ ...n, button: n.button + 1 }))} />
      </div>
      <Text variant="meta" tone="secondary">
        <span data-testid="presses">{`button ${presses.button}, parent ${presses.parent}`}</span>
      </Text>
      {/* A press moves the button away and disables it: the pointer never says it left. */}
      {order.map((name, index) => (
        <div key={name}>
          <IconButton icon="ChevronUp" label={`Move ${name} up`} variant="soft" disabled={index === 0} onClick={() => setOrder((now) => [...now].reverse())} />
        </div>
      ))}
      <div style={{ display: 'flex', gap }}>
        <Icon name="Lock" size="lg" label="Private channel" />
        <Icon name="Pin" size="lg" tip="Pinned" />
      </div>
      <IconButton ref={setMenu} icon="Ellipsis" label="More" variant="soft" aria-haspopup="menu" aria-expanded={menuOpen} onClick={() => setMenuOpen(true)} />
      <Menu open={menuOpen} anchor={menu} onClose={() => setMenuOpen(false)} label="More" items={[{ id: 'rename', label: 'Rename', onSelect: () => {} }]} />
      <IconButton icon="Users" label="Members" variant="soft" onClick={() => setSheet(true)} />
      <Sheet open={sheet} onClose={() => setSheet(false)} title="Members">
        Nobody else is here. <Icon name="Hash" size="lg" label="Text channel" />
      </Sheet>
    </div>
  );
}

/** Nothing hovered or open: the tooltips as a visitor (and the browser tests) meet them. */
export const TooltipPlayground = () => (
  <KitStage mode="dark">
    <PlaygroundDemo />
  </KitStage>
);
