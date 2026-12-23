/**
 * useShellChoice and a DM call (C4 V3d): the conversation stays the Lounge's while its call is joined and
 * connected, since the call shows inline there. Before V3d it switched to the old shell.
 */
import { describe, it, expect, beforeEach } from 'vitest';
import type { Dispatch } from 'react';
import { act, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { ThemeProvider } from '../../contexts/ThemeContext';
import { STORAGE_KEY } from '../../theme/constants';
import { useVoiceDispatch, VoiceActionType, type VoiceAction } from '../../contexts/VoiceContext';
import { VoiceProvider } from '../../contexts/VoiceProvider';
import { useShellChoice } from '../../shell/useShellChoice';

let dispatch: Dispatch<VoiceAction>;

function ChoiceReadout() {
  const choice = useShellChoice();
  dispatch = useVoiceDispatch().dispatch;
  return <span data-testid="shell">{choice?.kind}</span>;
}

function renderAt(pathname: string) {
  return render(
    <ThemeProvider>
      <VoiceProvider>
        <MemoryRouter initialEntries={[pathname]}>
          <ChoiceReadout />
        </MemoryRouter>
      </VoiceProvider>
    </ThemeProvider>,
  );
}

beforeEach(() => {
  localStorage.clear();
  localStorage.setItem(STORAGE_KEY, JSON.stringify({ newDesign: true, newDesignVersion: 2, newDesignKnown: true }));
});

describe('useShellChoice with a DM call', () => {
  it('a join in flight for this conversation, and its connected call, keep the Lounge', async () => {
    renderAt('/direct-messages/dm-1');
    await waitFor(() => expect(screen.getByTestId('shell')).toHaveTextContent('lounge'));

    act(() => dispatch({ type: VoiceActionType.SetConnecting, payload: true, dmGroupId: 'dm-2' }));
    await waitFor(() => expect(screen.getByTestId('shell')).toHaveTextContent('lounge'));

    act(() => dispatch({ type: VoiceActionType.SetConnecting, payload: true, dmGroupId: 'dm-1' }));
    await waitFor(() => expect(screen.getByTestId('shell')).toHaveTextContent('lounge'));

    act(() => dispatch({ type: VoiceActionType.SetDmConnected, payload: { dmGroupId: 'dm-1', dmGroupName: 'Aiko' } }));
    await waitFor(() => expect(screen.getByTestId('shell')).toHaveTextContent('lounge'));
  });

  it('a connected DM call keeps its conversation and another conversation the Lounge', async () => {
    renderAt('/direct-messages/dm-2');
    await waitFor(() => expect(screen.getByTestId('shell')).toHaveTextContent('lounge'));

    act(() => dispatch({ type: VoiceActionType.SetDmConnected, payload: { dmGroupId: 'dm-1', dmGroupName: 'Aiko' } }));
    await waitFor(() => expect(screen.getByTestId('shell')).toHaveTextContent('lounge'));

    act(() => dispatch({ type: VoiceActionType.SetDisconnected }));
    act(() => dispatch({ type: VoiceActionType.SetDmConnected, payload: { dmGroupId: 'dm-2', dmGroupName: 'Bo' } }));
    await waitFor(() => expect(screen.getByTestId('shell')).toHaveTextContent('lounge'));
  });
});
