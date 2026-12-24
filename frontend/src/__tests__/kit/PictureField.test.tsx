import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { PictureField, type PictureFieldProps } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';

const onPick = vi.fn();
const onRemove = vi.fn();

const field = (props: Partial<PictureFieldProps> = {}) =>
  renderWithKit(
    <PictureField label="Avatar" noun="avatar" shape="round" picture={null} hasPicture={false} name="Mira" onPick={onPick} onRemove={onRemove} {...props} />,
  );

describe('PictureField', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: vi.fn(() => 'blob:picked'), revokeObjectURL: vi.fn() }));
  });
  afterEach(() => vi.unstubAllGlobals());

  it('offers Upload with no picture, and Change and Remove with one', async () => {
    const user = userEvent.setup();
    const { unmount } = field();
    expect(screen.getByRole('button', { name: 'Upload avatar' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remove avatar' })).toBeNull();
    unmount();
    field({ picture: 'blob:saved', hasPicture: true });
    expect(screen.getByRole('button', { name: 'Change avatar' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Remove avatar' }));
    expect(onRemove).toHaveBeenCalledOnce();
  });

  it('hands over a good file', async () => {
    const user = userEvent.setup();
    field();
    const file = new File(['png'], 'a.png', { type: 'image/png' });
    await user.upload(screen.getByLabelText('Choose a new avatar'), file);
    expect(onPick).toHaveBeenCalledWith(file);
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('refuses a wrong type and a file over 10 MB, and says why', async () => {
    const user = userEvent.setup({ applyAccept: false });
    field();
    const input = screen.getByLabelText('Choose a new avatar');
    await user.upload(input, new File(['x'], 'a.svg', { type: 'image/svg+xml' }));
    expect(screen.getByRole('alert')).toHaveTextContent('Pick a JPEG, PNG, GIF or WebP image.');
    const big = new File(['x'], 'a.png', { type: 'image/png' });
    Object.defineProperty(big, 'size', { value: 10 * 1024 * 1024 + 1 });
    await user.upload(input, big);
    expect(screen.getByRole('alert')).toHaveTextContent('Pick an image of 10 MB or less.');
    expect(onPick).not.toHaveBeenCalled();
  });

  it('shows a picked file through its own address, and lets it go', () => {
    const file = new File(['png'], 'a.png', { type: 'image/png' });
    const { unmount } = field({ picture: file, hasPicture: true, shape: 'banner', noun: 'banner' });
    expect(document.querySelector('img')).toHaveAttribute('src', 'blob:picked');
    unmount();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:picked');
  });

  it('is locked while busy', () => {
    field({ picture: 'blob:saved', hasPicture: true, busy: true });
    expect(screen.getByRole('button', { name: /Remove avatar/ })).toBeDisabled();
    expect(screen.getByLabelText('Choose a new avatar')).toBeDisabled();
  });
});
