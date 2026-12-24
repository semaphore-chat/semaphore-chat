/**
 * Shown in the frame when a screen of the new design cannot be shown (its module did not load, or it
 * crashed). Try again loads and renders it again; Reload loads the page afresh, for what the browser will not load
 * twice (it ends a call, and says so); Back to the app leaves for the home, and a call carries on.
 */
import type { JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Button, Island, Stack, Text } from '../../../kit';
import { useCallUnderway } from '../../../hooks/useCallUnderway';
import { CALL_RELOAD_WARNING } from '../../../utils/callReloadWarning';

function Body({ onRetry }: { onRetry: () => void }): JSX.Element {
  const navigate = useNavigate();
  const inCall = useCallUnderway();
  return (
    <>
      <Text variant="title" as="h1">
        Couldn&apos;t show this screen
      </Text>
      <p>
        <Text tone="secondary">{inCall ? CALL_RELOAD_WARNING : 'Try again, or reload the page.'}</Text>
      </p>
      <Stack direction="row" gap="sm" wrap>
        <Button variant="primary" onClick={onRetry}>
          Try again
        </Button>
        <Button onClick={() => window.location.reload()}>Reload</Button>
        <Button
          onClick={() => {
            // Forget the failed load first: the home may be the screen that failed (the inbox).
            onRetry();
            void navigate('/');
          }}
        >
          Back to the app
        </Button>
      </Stack>
    </>
  );
}

/** `inIsland`: inside a template's centre island (which is the `main` already); otherwise its own island. */
export function ScreenError({ inIsland = false, onRetry }: { inIsland?: boolean; onRetry: () => void }): JSX.Element {
  if (inIsland) return <Body onRetry={onRetry} />;
  return (
    <Island as="main" label="Couldn't show this screen" scroll>
      <Body onRetry={onRetry} />
    </Island>
  );
}
