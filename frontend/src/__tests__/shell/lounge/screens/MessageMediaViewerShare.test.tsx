/** The picture viewer's Download in an app on an iPhone's Home Screen: the share sheet, not a link. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithKit } from '../../../test-utils/renderWithKit';
import { MessageMediaViewer, type ViewerRequest } from '../../../../shell/lounge/screens/chat/MessageMediaViewer';

vi.mock('../../../../hooks/useAuthenticatedFile', () => ({
  useAuthenticatedFile: () => ({ blobUrl: 'blob:picture', error: null }),
}));
vi.mock('../../../../utils/authenticatedFetch', () => ({
  fetchWithSession: async () => new Response('picture', { headers: { 'Content-Type': 'image/png' } }),
}));

afterEach(() => {
  for (const name of ['standalone', 'canShare', 'share']) Reflect.deleteProperty(navigator, name);
});

describe('MessageMediaViewer download', () => {
  it('opens the share sheet', async () => {
    const share = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'standalone', { configurable: true, value: true });
    Object.defineProperty(navigator, 'canShare', { configurable: true, value: () => true });
    Object.defineProperty(navigator, 'share', { configurable: true, value: share });
    const file = { id: 'f1', filename: 'cat.png', mimeType: 'image/png', fileType: 'IMAGE', size: 1 };
    const request = { message: { id: 'm1', attachments: [file] }, fileId: 'f1' } as unknown as ViewerRequest;
    const opener = { open: vi.fn(), download: vi.fn(), isBusy: () => false, subscribe: () => () => {} };
    renderWithKit(<MessageMediaViewer request={request} opener={opener} onDone={() => {}} />);
    await userEvent.click(await screen.findByRole('button', { name: /Download/ }));
    await waitFor(() => expect(share).toHaveBeenCalledTimes(1));
    expect(share.mock.calls[0][0].files[0].name).toBe('cat.png');
  });
});
