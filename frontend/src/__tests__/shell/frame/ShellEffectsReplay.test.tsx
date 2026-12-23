/** The new shell says when a clip asked for here is saved, or could not be (`useReplayClipJobs`). */
import { beforeEach, describe, expect, it } from 'vitest';
import { act, screen } from '@testing-library/react';
import { ServerEvents } from '@semaphore-chat/shared';
import { ShellEffects } from '../../../shell/lounge/frame/ShellEffects';
import { addClipJob, resetClipJobs } from '../../../data/replayClipJobs';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { renderInKit } from '../pieces/replay/replaySetup';

beforeEach(() => resetClipJobs());

const show = () =>
  renderInKit(
    <>
      <ShellEffects />
      <ToastRegion />
    </>,
  );

describe('ShellEffects and a clip being made', () => {
  it('says it was saved', async () => {
    const { bus } = show();
    addClipJob('job-1');
    act(() => bus.emit(ServerEvents.REPLAY_CLIP_READY, { jobId: 'job-1' } as never));
    expect(await screen.findByText('Recording saved')).toBeInTheDocument();
  });

  it('says why it failed', async () => {
    const { bus } = show();
    addClipJob('job-2');
    act(() => bus.emit(ServerEvents.REPLAY_CLIP_FAILED, { jobId: 'job-2', error: 'The recorder stopped' } as never));
    expect(await screen.findByText('The recorder stopped')).toBeInTheDocument();
  });
});
