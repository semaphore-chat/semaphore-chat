/**
 * The Back and Continue row shared by the wizard's form steps. Back is a plain
 * button (never a submit, so it cannot send the form); Continue is the step's
 * submit, so Enter works from any field.
 */
import type { JSX } from 'react';
import { Button, Stack } from '../../../../kit';

export interface StepActionsProps {
  onBack?: () => void;
  backDisabled?: boolean;
  submitLabel?: string;
  loading?: boolean;
  submitDisabled?: boolean;
}

export function StepActions({
  onBack,
  backDisabled = false,
  submitLabel = 'Continue',
  loading = false,
  submitDisabled = false,
}: StepActionsProps): JSX.Element {
  return (
    <Stack direction="row" gap="sm" wrap>
      {onBack && (
        <Button variant="soft" onClick={onBack} disabled={backDisabled}>
          Back
        </Button>
      )}
      <Button type="submit" variant="primary" loading={loading} disabled={submitDisabled}>
        {submitLabel}
      </Button>
    </Stack>
  );
}
