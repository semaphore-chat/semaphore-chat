import type { ReactElement } from 'react';
import { fireEvent } from '@testing-library/react';
import { KitProvider } from '../../../../kit';
import { SocketHubContext } from '../../../../socket-hub/SocketHubContext';
import { createEventBus } from '../../../../socket-hub/emitter';
import { renderWithProviders } from '../../../test-utils';
import { NoticeProbe } from '../../../test-utils/NoticeProbe';
import { FileCacheProvider } from '../../../../contexts/AvatarCacheContext';

export const API = 'http://localhost:3000/api';

export function renderInKit(ui: ReactElement) {
  const bus = createEventBus();
  const view = renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <SocketHubContext.Provider value={bus}>
        <FileCacheProvider>{ui}</FileCacheProvider>
      </SocketHubContext.Provider>
      <NoticeProbe />
    </KitProvider>,
  );
  return { ...view, bus };
}

/** Takes a trim handle to `seconds` with the arrow keys (Shift for the big step), as far as it may go. */
export function setHandle(handle: HTMLElement, seconds: number): void {
  for (;;) {
    const at = Number(handle.getAttribute('aria-valuenow'));
    const diff = seconds - at;
    if (diff === 0) return;
    fireEvent.keyDown(handle, { key: diff > 0 ? 'ArrowRight' : 'ArrowLeft', shiftKey: Math.abs(diff) >= 10 });
    if (Number(handle.getAttribute('aria-valuenow')) === at) return;
  }
}
