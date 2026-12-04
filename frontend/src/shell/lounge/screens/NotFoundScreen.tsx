/**
 * The Lounge's not-found screen (the old router's `*`, #848 C4): a plain message and the ways back, in the kit's one
 * column. It shows only for a path neither shell serves (`chooseShell`); a known old page keeps its own shell. Signed
 * out, `AuthGate`'s screens still answer first.
 */
import type { JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Button, SingleColumn, Stack, Text } from '../../../kit';
import type { BareScreen } from '../screen';

const TITLE = 'Page not found';

export function NotFoundBody(): JSX.Element {
  const navigate = useNavigate();
  return (
    <SingleColumn
      title={TITLE}
      lead="This page doesn't exist, or you don't have access to it."
      width="wide"
      footer={
        <Text variant="small" tone="secondary">
          Check the address, or start again from your inbox.
        </Text>
      }
    >
      <Stack direction="row" gap="sm" wrap>
        <Button variant="primary" onClick={() => void navigate('/direct-messages')}>
          Go to inbox
        </Button>
        <Button variant="soft" onClick={() => void navigate('/')}>
          Go home
        </Button>
      </Stack>
    </SingleColumn>
  );
}

const notFoundScreen: BareScreen = {
  template: 'bare',
  Body: NotFoundBody,
  useTitle: () => TITLE,
};

export default notFoundScreen;
