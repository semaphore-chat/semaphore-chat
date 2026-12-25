/** The button that signs in through the instance's provider, with why it could not start. */
import type { JSX } from 'react';
import { Alert, Button, Stack } from '../../../kit';
import type { PublicOidcDto } from '../../../api-client/types.gen';
import { useStartSignIn } from '../../../data/oidc';

export interface ProviderButtonProps {
  provider: PublicOidcDto;
  returnTo?: string;
  /** The only way in on this card. */
  primary?: boolean;
}

export function ProviderButton({ provider, returnTo, primary = false }: ProviderButtonProps): JSX.Element {
  const { start, leaving, error } = useStartSignIn(provider.startUrl);
  return (
    <Stack gap="xs">
      {error && <Alert severity="danger">{error}</Alert>}
      <Button
        variant={primary ? 'primary' : 'soft'}
        fullWidth
        loading={leaving}
        onClick={() => void start(returnTo)}
      >
        {provider.buttonText}
      </Button>
    </Stack>
  );
}
