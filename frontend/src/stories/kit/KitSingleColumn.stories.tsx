import { useState, type JSX } from 'react';
import { Button, PasswordField, SingleColumn, Text, TextField } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { KitFrameStage } from '../fixtures/kitStory';

function SignIn({ width }: { width?: 'form' | 'wide' }): JSX.Element {
  const [email, setEmail] = useState('alex@moss.social');
  const [password, setPassword] = useState('hunter22');
  return (
    <SingleColumn
      title="Sign in"
      brand="Semaphore"
      lead="Voice and text for your community."
      width={width}
      footer={<Button variant="text">Create an account</Button>}
    >
      <form
        onSubmit={(event) => event.preventDefault()}
        style={{ display: 'flex', flexDirection: 'column', gap: tokens.space.md }}
      >
        <TextField
          label="Email"
          type="email"
          autoComplete="username"
          name="email"
          value={email}
          onChange={setEmail}
          required
        />
        <PasswordField
          label="Password"
          autoComplete="current-password"
          name="password"
          value={password}
          onChange={setPassword}
          required
        />
        <Button type="submit" variant="primary" fullWidth>
          Sign in
        </Button>
      </form>
    </SingleColumn>
  );
}

const Paragraphs = ({ count }: { count: number }) => (
  <>
    {Array.from({ length: count }, (_, index) => (
      <Text as="p" key={index} tone="secondary">
        {index + 1}. A line of the task's copy, long enough to wrap in the column and take another line or two on
        a phone.
      </Text>
    ))}
  </>
);

/** The sign-in screen: brand, title, lead, the form and a footer link. */
export const SignInForm = () => (
  <KitFrameStage mode="dark">
    <SignIn />
  </KitFrameStage>
);

/** The wide column: room for the form and a short side note, or a few more fields. */
export const Wide = () => (
  <KitFrameStage mode="dark">
    <SignIn width="wide" />
  </KitFrameStage>
);

/** A long title wraps without pushing the card wider than its cap. */
export const LongTitle = () => (
  <KitFrameStage mode="dark">
    <SingleColumn
      title="Reset the password for your moss.social account and every other community on this instance"
      brand="Semaphore"
      lead="We will email you a link. It works once, for fifteen minutes."
      footer={<Button variant="text">Back to sign in</Button>}
    >
      <TextField label="Email" type="email" value="alex@moss.social" onChange={() => {}} />
      <Button variant="primary" fullWidth>
        Send the link
      </Button>
    </SingleColumn>
  </KitFrameStage>
);

/** Taller than the frame: the column scrolls from the top instead of being centred and cropped. */
export const OverflowingContent = () => (
  <KitFrameStage mode="dark">
    <SingleColumn title="Before you join" lead="A short read that ran long." width="wide">
      <Paragraphs count={24} />
      <Button variant="primary" fullWidth>
        Continue
      </Button>
    </SingleColumn>
  </KitFrameStage>
);

/** The sign-in screen in the light theme. */
export const SignInFormLight = () => (
  <KitFrameStage mode="light">
    <SignIn />
  </KitFrameStage>
);

/** A long title in the light theme. */
export const LongTitleLight = () => (
  <KitFrameStage mode="light">
    <SingleColumn
      title="Reset the password for your moss.social account and every other community on this instance"
      brand="Semaphore"
      footer={<Button variant="text">Back to sign in</Button>}
    >
      <TextField label="Email" type="email" value="alex@moss.social" onChange={() => {}} />
    </SingleColumn>
  </KitFrameStage>
);
