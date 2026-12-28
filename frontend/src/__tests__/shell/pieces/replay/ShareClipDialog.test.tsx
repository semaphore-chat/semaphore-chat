/** The library's share dialog: an encrypted conversation can't be picked, and it says why (#1576). */
import { describe, it, expect, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import { ShareClipDialog } from '../../../../shell/lounge/pieces/replay/ShareClipDialog';
import { CLIPS_NOT_ENCRYPTED } from '../../../../data/chat/dmSend';
import { API, renderInKit } from './replaySetup';

vi.mock('../../../../data/chat/useEncryptedChats', () => ({
  useEncryptedChats: () => (id: string) => id === 'dm-1',
}));
vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const members = (name: string) => [{ user: { id: name, username: name } }];

describe('ShareClipDialog', () => {
  it('disables an encrypted conversation', async () => {
    server.use(
      http.get(`${API}/community/mine`, () => HttpResponse.json([])),
      http.get(`${API}/direct-messages`, () =>
        HttpResponse.json([
          { id: 'dm-1', members: members('anna') },
          { id: 'dm-2', members: members('ben') },
        ]),
      ),
    );
    const { user } = renderInKit(<ShareClipDialog open clipId="clip-1" onClose={() => {}} />);
    await user.click(screen.getByRole('radio', { name: 'Share to DM' }));
    expect(await screen.findByText(CLIPS_NOT_ENCRYPTED)).toBeInTheDocument();
    await user.click(screen.getByRole('combobox', { name: 'Select DM' }));
    expect(await screen.findByRole('option', { name: 'anna' })).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByRole('option', { name: 'ben' })).not.toHaveAttribute('aria-disabled', 'true');
  });
});
