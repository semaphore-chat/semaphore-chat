import { useEffect, useRef, useState, type JSX, type ReactNode } from 'react';
import { PasswordField, type PasswordFieldProps } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { KitStage, Row } from '../fixtures/kitStory';

type DemoProps = { initial?: string } & Partial<Omit<PasswordFieldProps, 'value' | 'onChange'>>;

function Demo({ initial = '', ...rest }: DemoProps) {
  const [value, setValue] = useState(initial);
  return (
    <PasswordField
      label="Password"
      value={value}
      onChange={setValue}
      autoComplete="current-password"
      name="password"
      {...rest}
    />
  );
}

/**
 * PasswordField holds its own visibility, so a story can only show the revealed state by pressing its
 * toggle. The story does that once on mount, after the field is in the page.
 */
function ShownDemo({ initial = 'hunter22' }: DemoProps): JSX.Element {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.querySelector('button')?.click();
  }, []);
  return (
    <div ref={box} style={{ width: tokens.layout.dialogSm, maxWidth: '100%' }}>
      <Demo initial={initial} />
    </div>
  );
}

const Column = ({ children }: { children: ReactNode }) => (
  <div style={{ width: tokens.layout.dialogSm, maxWidth: '100%' }}>{children}</div>
);

/** Empty, with the browser free to offer a saved password. */
export const Empty = () => (
  <KitStage mode="dark">
    <Column>
      <Demo />
    </Column>
  </KitStage>
);

/** Filled and hidden: the field is a password input. */
export const FilledHidden = () => (
  <KitStage mode="dark">
    <Column>
      <Demo initial="hunter22" />
    </Column>
  </KitStage>
);

/** Revealed: the toggle reads "Hide password" and the input is text. */
export const Shown = () => (
  <KitStage mode="dark">
    <ShownDemo />
  </KitStage>
);

/** An error in place of the helper. */
export const Error = () => (
  <KitStage mode="dark">
    <Column>
      <Demo helper="At least 12 characters" error="That password is not right" initial="hunter22" />
    </Column>
  </KitStage>
);

export const Disabled = () => (
  <KitStage mode="dark">
    <Row label="Disabled">
      <Column>
        <Demo initial="hunter22" disabled />
      </Column>
    </Row>
  </KitStage>
);

/** Light theme, hidden. */
export const FilledHiddenLight = () => (
  <KitStage mode="light">
    <Column>
      <Demo initial="hunter22" />
    </Column>
  </KitStage>
);

/** Light theme, revealed. */
export const ShownLight = () => (
  <KitStage mode="light">
    <ShownDemo />
  </KitStage>
);
