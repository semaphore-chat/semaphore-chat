import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { renderWithProviders } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

import { ChannelNotificationMenu } from '../../components/Channel/ChannelNotificationMenu';
import { notificationsControllerGetChannelOverridesQueryKey } from '../../api-client/@tanstack/react-query.gen';

const BASE = 'http://localhost:3000';

describe('ChannelNotificationMenu', () => {
  it.each([
    ['setting a level', null, /Nothing/],
    ['going back to the default', 'all', /Use Default/],
  ])('%s marks the list of all overrides stale', async (_, level, item) => {
    server.use(
      http.get(`${BASE}/api/notifications/settings`, () => HttpResponse.json({ defaultChannelLevel: 'mentions' })),
      http.get(`${BASE}/api/notifications/channels/ch-1/override`, () => HttpResponse.json(level ? { channelId: 'ch-1', level } : null)),
      http.put(`${BASE}/api/notifications/channels/ch-1/override`, () => HttpResponse.json({ channelId: 'ch-1', level: 'none' })),
      http.delete(`${BASE}/api/notifications/channels/ch-1/override`, () => new HttpResponse(null, { status: 200 })),
    );
    const { user, queryClient } = renderWithProviders(<ChannelNotificationMenu channelId="ch-1" />);
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries');
    const button = await screen.findByRole('button', { name: level ? /All messages$/ : /default/ });
    await waitFor(() => expect(button).toBeEnabled());
    await user.click(button);
    await user.click(await screen.findByRole('menuitem', { name: item }));
    await waitFor(() => expect(invalidate).toHaveBeenCalledWith({ queryKey: notificationsControllerGetChannelOverridesQueryKey() }));
  });
});
