import { useEffect, useId, useRef, type JSX, type ReactNode, type RefObject } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { shadow } from '../theme/shadow';
import { Modal, type DialogCloseReason } from './modal';
import { ModalTitle, actionsStack, gutterContainer, panelBase } from './modalParts';

export interface DialogProps {
  open: boolean;
  /**
   * Called on Escape (`'escape'`) and on a press on the scrim (`'scrim'`); the
   * parent decides whether to close. `'parentClosed'`: the layer the dialog was
   * opened from closed, so it has closed already; set `open` false.
   */
  onClose: (reason: DialogCloseReason) => void;
  /** Names the dialog. */
  title: string;
  /** Describes it, for assistive technology and the eye. */
  description?: string;
  children?: ReactNode;
  /** Kit Buttons. Put the safe action first: focus starts on the first one. */
  actions: ReactNode;
  /** Where focus starts instead, for a dialog whose first step is in its content (a field to type in). */
  initialFocus?: RefObject<HTMLElement | null>;
  size?: 'sm' | 'md' | 'lg';
  /**
   * What scrolls when the content is taller than the screen. `'dialog'`: the whole box. `'body'`: only the content,
   * so the title and the actions stay in view.
   */
  scroll?: 'dialog' | 'body';
}

const WIDTH = { sm: tokens.layout.dialogSm, md: tokens.layout.dialogMd, lg: tokens.layout.dialogLg } as const;

const Description = styled('p')(({ theme }) => ({
  margin: `${tokens.space.sm}px 0 0`,
  fontFamily: theme.typography.fontFamily,
  fontSize: `${tokens.text.body.size}px`,
  lineHeight: `${tokens.text.body.line}px`,
  color: kitTheme(theme).palette.textSecondary,
}));

const Body = styled('div')({ marginTop: `${tokens.space.lg}px` });

/** Scrolls on its own; the inset keeps the focus rings of what is inside from being clipped. */
const ScrollBody = styled('div')({
  flex: '0 1 auto',
  minHeight: 0,
  overflowY: 'auto',
  overscrollBehavior: 'contain',
  margin: `${tokens.space.lg - tokens.space.xs}px -${tokens.space.xs}px 0`,
  padding: `${tokens.space.xs}px`,
});

const Actions = styled('div')({
  display: 'flex',
  flexDirection: 'row',
  flexWrap: 'wrap',
  justifyContent: 'flex-end',
  gap: `${tokens.space.sm}px`,
  marginTop: `${tokens.space.xl}px`,
  ...actionsStack,
});

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled])';

/** Moves focus to `initialFocus`, else to the first control in the actions row, when the dialog opens. */
function Foot({ children, initialFocus }: { children: ReactNode; initialFocus?: RefObject<HTMLElement | null> }): JSX.Element {
  const ref = useRef<HTMLDivElement>(null);
  const first = useRef(initialFocus);
  useEffect(() => {
    (first.current?.current ?? ref.current?.querySelector<HTMLElement>(FOCUSABLE))?.focus();
  }, []);
  return <Actions ref={ref}>{children}</Actions>;
}

/**
 * A modal dialog over a dimmed page, a layer of the overlay stack (see
 * `Modal`): the page behind is inert and does not scroll, Tab cycles inside,
 * Escape and a press on the scrim call `onClose`, and focus returns to the
 * opener.
 *
 * A Popover, Tooltip, Menu or SelectField list opened from inside render within
 * the Dialog, so its focus trap lets focus into them; Escape closes the
 * innermost layer first.
 */
export function Dialog({
  open,
  onClose,
  title,
  description,
  children,
  actions,
  initialFocus,
  size = 'sm',
  scroll = 'dialog',
}: DialogProps): JSX.Element {
  const Content = scroll === 'body' ? ScrollBody : Body;
  const uid = useId();
  const titleId = `${uid}-title`;
  const descriptionId = description ? `${uid}-description` : undefined;
  return (
    <Modal
      kind="dialog"
      open={open}
      onClose={onClose}
      labelledBy={titleId}
      describedBy={descriptionId}
      // The container is the margin: the panel stays a gutter inside the viewport.
      container={gutterContainer}
      panel={(theme) => {
        const lounge = kitTheme(theme);
        return {
          ...panelBase(lounge, shadow(lounge, 'overlay')),
          maxWidth: `${WIDTH[size]}px`,
          padding: `${tokens.space.xl}px`,
          ...(scroll === 'body' && { display: 'flex', flexDirection: 'column', overflow: 'hidden' }),
        };
      }}
    >
      <ModalTitle id={titleId}>{title}</ModalTitle>
      {description && <Description id={descriptionId}>{description}</Description>}
      {children !== undefined && <Content>{children}</Content>}
      <Foot initialFocus={initialFocus}>{actions}</Foot>
    </Modal>
  );
}
