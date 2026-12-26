import { useEffect, useState } from 'react';
import { Button, Card, Dialog, Island, SelectField, Text, TextField } from '../../kit';
import type { IntensityName, ModeName } from '../../theme/derive/derivePalette';
import { tokens } from '../../theme/generated/tokens';
import { KitStage } from '../fixtures/kitStory';
import { PageBehind } from './kitOverlayAnchor';

function ConfirmDialog({ size, withField = false }: { size?: 'sm' | 'md' | 'lg'; withField?: boolean }) {
  const [open, setOpen] = useState(true);
  const [name, setName] = useState('');
  const close = () => setOpen(false);
  return (
    <>
      <Button onClick={() => setOpen(true)}>Delete channel</Button>
      <Dialog
        open={open}
        onClose={close}
        title="Delete #memes?"
        description="This removes the channel and its 1,204 messages for everyone in Couch Co-op. This can't be undone."
        size={size}
        actions={
          <>
            <Button variant="ghost" onClick={close}>
              Cancel
            </Button>
            <Button variant="danger" onClick={close}>
              Delete channel
            </Button>
          </>
        }
      >
        {withField && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: tokens.space.sm }}>
            <Text tone="secondary">Type the channel name to confirm.</Text>
            <TextField label="Channel name" labelHidden placeholder="memes" value={name} onChange={setName} />
          </div>
        )}
      </Dialog>
    </>
  );
}

const Page = ({
  mode,
  base,
  intensity,
  size,
  withField,
}: {
  mode: ModeName;
  base?: string;
  intensity?: IntensityName;
  size?: 'sm' | 'md' | 'lg';
  withField?: boolean;
}) => (
  <KitStage mode={mode} base={base} intensity={intensity}>
    <PageBehind />
    <ConfirmDialog size={size} withField={withField} />
  </KitStage>
);

/** Title, description, Cancel first and a danger action. Focus starts on Cancel. */
export const Confirm = () => <Page mode="dark" />;

/** The medium width, with a field inside. */
export const WithContent = () => <Page mode="dark" size="md" withField />;

/** The large width, for a dialog built around a video or a timeline. */
export const Large = () => <Page mode="dark" size="lg" withField />;

export const ConfirmLight = () => <Page mode="light" />;

export const ConfirmTinted = () => <Page mode="dark" base="#0d9488" intensity="vibrant" />;

/** Judge at 390 px: the buttons stack full width, the safe action on top. */
export const Phone = () => <Page mode="dark" size="md" withField />;

const AUDIENCE = [
  { value: 'everyone', label: 'Everyone in Couch Co-op' },
  { value: 'friends', label: 'Friends only' },
  { value: 'mods', label: 'Moderators' },
];

function SelectDialog() {
  const [value, setValue] = useState('friends');
  // MUI opens its select on a primary mouse press; a story has no user, so press it once on mount.
  useEffect(() => {
    const press = setTimeout(() => {
      document
        .getElementById('story-audience')
        ?.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
    }, 50);
    return () => clearTimeout(press);
  }, []);
  return (
    <Dialog
      open
      onClose={() => undefined}
      title="Who can see #memes?"
      description="Pick who may read and post in this channel."
      actions={
        <>
          <Button variant="ghost">Cancel</Button>
          <Button variant="primary">Save</Button>
        </>
      }
    >
      <SelectField id="story-audience" label="Audience" value={value} onChange={setValue} options={AUDIENCE} />
    </Dialog>
  );
}

/** A SelectField inside a Dialog, shown with its list open: the list renders inside the Dialog. */
export const WithSelect = () => (
  <KitStage mode="dark">
    <PageBehind />
    <SelectDialog />
  </KitStage>
);

function FromCardBody() {
  const [open, setOpen] = useState(true);
  const [name, setName] = useState('');
  const close = () => setOpen(false);
  return (
    <div style={{ width: 320, maxWidth: '100%' }}>
      <Island padding="md">
        <Card>
          <Text variant="bodyStrong">Squad Up</Text>
          <div><Button variant="soft" onClick={() => setOpen(true)}>Leave room</Button></div>
          <Dialog
            open={open}
            onClose={close}
            title="Leave Squad Up?"
            description="You can rejoin any time while it is open."
            actions={
              <>
                <Button variant="soft" onClick={close}>Stay</Button>
                <Button variant="danger" onClick={close}>Leave</Button>
              </>
            }
          >
            <TextField label="Tell them why" placeholder="Optional" value={name} onChange={setName} />
          </Dialog>
        </Card>
      </Island>
    </div>
  );
}

/**
 * A Dialog opened from a button on a Card. The panel is its own surface: its soft Button and field
 * are fill again, not drawn for the Card they were opened from.
 */
export const FromCard = () => (
  <KitStage mode="dark">
    <FromCardBody />
  </KitStage>
);

function LongDialog() {
  return (
    <Dialog
      open
      onClose={() => undefined}
      title="Who can see #memes?"
      size="md"
      scroll="body"
      actions={
        <>
          <Button variant="ghost">Cancel</Button>
          <Button variant="primary">Save changes</Button>
        </>
      }
    >
      <div style={{ display: 'flex', flexDirection: 'column', gap: tokens.space.md }}>
        {Array.from({ length: 40 }, (_, i) => (
          <Text key={i} as="p">{`Role ${i + 1}`}</Text>
        ))}
      </div>
    </Dialog>
  );
}

/** Content taller than the screen with `scroll="body"`: the title and the actions stay in view. */
export const LongContent = () => (
  <KitStage mode="dark">
    <PageBehind />
    <LongDialog />
  </KitStage>
);
