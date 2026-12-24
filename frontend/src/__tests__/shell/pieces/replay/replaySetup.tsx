import type { ReactElement } from 'react';
import { KitProvider } from '../../../../kit';
import { SocketHubContext } from '../../../../socket-hub/SocketHubContext';
import { createEventBus } from '../../../../socket-hub/emitter';
import { renderWithProviders } from '../../../test-utils';
import { NoticeProbe } from '../../../test-utils/NoticeProbe';

export const API = 'http://localhost:3000/api';

export function renderInKit(ui: ReactElement) {
  const bus = createEventBus();
  const view = renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <SocketHubContext.Provider value={bus}>{ui}</SocketHubContext.Provider>
      <NoticeProbe />
    </KitProvider>,
  );
  return { ...view, bus };
}
