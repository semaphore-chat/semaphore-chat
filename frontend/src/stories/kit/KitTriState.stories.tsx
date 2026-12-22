import { useEffect, useState } from 'react';
import { TriState, type TriStateProps, type TriStateValue } from '../../kit';
import type { IntensityName, ModeName } from '../../theme/derive/derivePalette';
import { KitStage, Row } from '../fixtures/kitStory';

const LACK = 'You need Send messages to change this.';
const ABOVE = "You can't deny this to a role at or above yours.";

type DemoProps = Omit<TriStateProps, 'value' | 'onChange'> & { initial: TriStateValue };

function Demo({ initial, ...props }: DemoProps) {
  const [value, setValue] = useState(initial);
  return <TriState {...props} value={value} onChange={setValue} />;
}

/** The text is narrower than the island these sit in: what a dialog gives a row. */
const box = { width: 480, maxWidth: '100%' } as const;

/** The three values, a blocked segment (deny, and both), and the whole control disabled. */
export const States = () => (
  <KitStage mode="dark">
    <div style={box}>
      <Demo label="Send messages" initial="deny" />
      <Demo label="Attach files" initial="inherit" hint="Inherit: allowed" />
      <Demo label="Add reactions" initial="allow" />
      <Demo label="Pin messages" initial="inherit" blocked={['deny']} reason={ABOVE} />
      <Demo label="Speak" initial="inherit" blocked={['deny', 'allow']} reason={LACK} />
      <Demo label="Video" initial="allow" disabled reason="Only someone above this role can change it." />
      <Demo label="Share screen" initial="inherit" disabled />
    </div>
  </KitStage>
);

/** A dense desktop list of permissions, with descriptions and what Inherit comes to. */
export const Dense = () => (
  <KitStage mode="dark">
    <div style={box}>
      {(
        [
          ['See channel', 'See the channel and everything in it', 'allow', 'Inherit: allowed'],
          ['Send messages', 'Send messages and thread replies', 'deny', 'Inherit: allowed'],
          ['Attach files', 'Attach files and share clips here', 'inherit', 'Inherit: allowed'],
          ['Delete messages', "Delete anyone's message", 'inherit', 'Inherit: not allowed'],
        ] as const
      ).map(([label, description, value, hint]) => (
        <Demo key={label} label={label} description={description} hint={hint} initial={value} />
      ))}
    </div>
  </KitStage>
);

/** Long text in a 320px column: it wraps and the segments keep their size. */
export const LongLabel = () => (
  <KitStage mode="dark">
    <div style={{ width: 320, maxWidth: '100%' }}>
      <Demo
        label="Delete anyone's message, and read the text of messages a moderator removed"
        description="Applies to messages from people ranked below you, in this channel and in its threads"
        hint="Uses each person's roles."
        initial="inherit"
      />
      <Demo label="Averyveryverylongunbrokenpermissionnamewithoutanyspaces" initial="allow" />
      <Demo label="Speak" initial="inherit" disabled reason={LACK} />
    </div>
  </KitStage>
);

/** Keyboard focus on the selected segment, and one that is blocked, its reason showing. */
export const Focused = () => {
  useEffect(() => {
    document.querySelector<HTMLButtonElement>('[role="radio"][aria-checked="true"]')?.focus();
  }, []);
  return (
    <KitStage mode="dark">
      <div style={box}>
        <Demo label="Send messages" initial="allow" />
      </div>
    </KitStage>
  );
};

/** A blocked segment that was pressed: its reason shows under the control, as after a touch. */
export const Asked = () => {
  useEffect(() => {
    document.querySelector<HTMLButtonElement>('[role="radio"][aria-disabled="true"]')?.click();
  }, []);
  return (
    <KitStage mode="dark">
      <div style={box}>
        <Demo label="Speak" initial="inherit" blocked={['allow']} reason={LACK} />
      </div>
    </KitStage>
  );
};

const Sheet = ({ mode, base, intensity }: { mode: ModeName; base?: string; intensity?: IntensityName }) => (
  <KitStage mode={mode} base={base} intensity={intensity}>
    <Row label="each value">
      <div style={box}>
        <Demo label="Send messages" initial="deny" />
        <Demo label="Attach files" initial="inherit" hint="Inherit: allowed" />
        <Demo label="Add reactions" initial="allow" />
        <Demo label="Speak" initial="inherit" blocked={['deny', 'allow']} reason={LACK} />
        <Demo label="Video" initial="allow" disabled />
      </div>
    </Row>
  </KitStage>
);

export const TriStateLight = () => <Sheet mode="light" />;

export const TriStateTinted = () => <Sheet mode="dark" base="#0d9488" intensity="vibrant" />;
