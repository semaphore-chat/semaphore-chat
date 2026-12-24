import { describe, it, expect, vi } from 'vitest';
import { act, render, renderHook } from '@testing-library/react';
import {
  NotificationProvider,
  useNotification,
} from '../../contexts/NotificationContext';
import { dismissNotice, readNotice, showNotice } from '../../contexts/noticeChannel';

const renderNotification = () => renderHook(() => useNotification(), { wrapper: NotificationProvider });

describe('NotificationContext', () => {
  it('showNotification publishes the notice, info by default', () => {
    const { result } = renderNotification();

    act(() => result.current.showNotification('Test message'));
    expect(readNotice()).toMatchObject({ message: 'Test message', severity: 'info' });

    act(() => result.current.showNotification('Error occurred', 'error'));
    expect(readNotice()).toMatchObject({ message: 'Error occurred', severity: 'error' });
  });

  it('publishes a notice requested from outside React', () => {
    render(
      <NotificationProvider>
        <span />
      </NotificationProvider>,
    );
    act(() => showNotice('Microphone unavailable', 'error'));

    expect(readNotice()).toMatchObject({ message: 'Microphone unavailable', severity: 'error' });
  });

  it('a dismissal puts the notice away, but not a newer one', () => {
    const { result } = renderNotification();
    act(() => result.current.showNotification('First'));
    const first = readNotice()!.key;
    act(() => result.current.showNotification('Second'));

    act(() => dismissNotice(first));
    expect(readNotice()?.message).toBe('Second');

    act(() => dismissNotice(readNotice()!.key));
    expect(readNotice()).toBeNull();
  });

  it('has no notice once the provider is gone', () => {
    const { result, unmount } = renderNotification();
    act(() => result.current.showNotification('Test message'));
    unmount();
    expect(readNotice()).toBeNull();
  });

  it('throws when useNotification is used outside provider', () => {
    const consoleSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    expect(() => renderHook(() => useNotification())).toThrow(
      'useNotification must be used within a NotificationProvider',
    );

    consoleSpy.mockRestore();
  });
});
