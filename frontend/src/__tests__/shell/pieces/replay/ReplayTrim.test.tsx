/** The new design's trim: its states, and that the range keeps a second between its ends. */
import { describe, it, expect, vi } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import { ReplayTrim } from '../../../../shell/lounge/pieces/replay/ReplayTrim';
import { API, renderInKit } from './replaySetup';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

function serve(active: boolean, durationSeconds = 120) {
  server.use(
    http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: active })),
    http.post(`${API}/livekit/replay/preview/snapshot`, () =>
      HttpResponse.json({ snapshotId: 'snap-1', durationSeconds, bufferStartTime: new Date(0).toISOString() }),
    ),
  );
}

describe('ReplayTrim', () => {
  it('says there is no replay without a session', async () => {
    serve(false);
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    expect(await screen.findByText(/No replay yet/)).toBeInTheDocument();
  });

  it('says it is warming up while the buffer has no time in it', async () => {
    serve(true, 0);
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    expect(await screen.findByText(/Getting your replay ready/)).toBeInTheDocument();
  });

  it('starts on the last minute and keeps the ends a second apart', async () => {
    serve(true);
    const onRangeChange = vi.fn();
    const onSnapshotChange = vi.fn();
    renderInKit(<ReplayTrim onRangeChange={onRangeChange} onSnapshotChange={onSnapshotChange} />);
    const start = await screen.findByRole('slider', { name: 'Start' });
    const end = screen.getByRole('slider', { name: 'End' });
    expect(onSnapshotChange).toHaveBeenCalledWith('snap-1');
    expect(onRangeChange).toHaveBeenLastCalledWith(60, 120);

    fireEvent.change(start, { target: { value: '120' } });
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(119, 120));
    fireEvent.change(end, { target: { value: '0' } });
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(119, 120));
    fireEvent.change(start, { target: { value: '0' } });
    fireEvent.change(end, { target: { value: '0' } });
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(0, 1));
  });
});
