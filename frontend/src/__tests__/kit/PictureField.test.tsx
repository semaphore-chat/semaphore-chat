import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { PictureField, type PictureFieldProps } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';
import { openPicture, type PictureSource } from '../../kit/fields/openPicture';
import { exportPicture } from '../../kit/fields/exportPicture';

vi.mock('../../kit/fields/openPicture', () => ({ openPicture: vi.fn() }));
vi.mock('../../kit/fields/exportPicture', () => ({ exportPicture: vi.fn() }));

const source = (file: File): PictureSource => ({ file, url: 'blob:source', image: new Image(), width: 1200, height: 800 });
const png = () => new File(['png'], 'a.png', { type: 'image/png' });

const onPick = vi.fn();
const onRemove = vi.fn();

const field = (props: Partial<PictureFieldProps> = {}) =>
  renderWithKit(
    <PictureField label="Avatar" noun="avatar" shape="round" picture={null} hasPicture={false} name="Mira" onPick={onPick} onRemove={onRemove} {...props} />,
  );

describe('PictureField', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(openPicture).mockReset().mockResolvedValue(null);
    vi.mocked(exportPicture).mockReset();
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

  it('hands over a moving picture as picked, with no crop step', async () => {
    const { user } = field();
    const file = png();
    await user.upload(screen.getByLabelText('Choose a new avatar'), file);
    await waitFor(() => expect(onPick).toHaveBeenCalledWith(file));
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  const openCrop = async () => {
    vi.mocked(openPicture).mockImplementation(async (file) => source(file));
    const view = field();
    await view.user.upload(screen.getByLabelText('Choose a new avatar'), png());
    await screen.findByRole('dialog', { name: 'Edit avatar' });
    return view;
  };
  const stage = () => screen.getByRole('application', { name: 'Position of the avatar' });
  /** Where the picture sits in the frame, as `left` and `width` in percent. */
  const placed = () => {
    const { left, width } = stage().querySelector('img')!.style;
    return { left: parseFloat(left), width: parseFloat(width) };
  };

  it('opens the crop step on the picture, moved and zoomed by the keys, and put back by Reset', async () => {
    const { user } = await openCrop();
    expect(stage()).toHaveFocus();
    expect(placed()).toEqual({ left: -25, width: 150 });
    await user.keyboard('{ArrowRight}');
    expect(placed().left).toBeCloseTo(-23);
    await user.keyboard('{Shift>}{ArrowLeft}{/Shift}');
    expect(placed().left).toBeCloseTo(-33);
    await user.keyboard('+');
    expect(placed().width).toBeCloseTo(165);
    expect(screen.getByRole('slider', { name: 'Zoom' })).toHaveAttribute('aria-valuetext', '110%');
    await user.keyboard('-');
    expect(placed().width).toBeCloseTo(150);
    await user.keyboard('+++');
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(placed()).toEqual({ left: -25, width: 150 });
  });

  it('Apply saves the framed part and hands it over', async () => {
    const cropped = new File(['cropped'], 'a.png', { type: 'image/png' });
    vi.mocked(exportPicture).mockResolvedValue(cropped);
    const { user } = await openCrop();
    await user.click(screen.getByRole('button', { name: 'Apply' }));
    expect(exportPicture).toHaveBeenCalledWith(expect.anything(), { x: 200, y: 0, width: 800, height: 800 }, { width: 800, height: 800 });
    expect(onPick).toHaveBeenCalledWith(cropped);
  });

  it('says so in the sheet when the picture cannot be saved', async () => {
    vi.mocked(exportPicture).mockRejectedValue(new Error('no canvas'));
    const { user } = await openCrop();
    await user.click(screen.getByRole('button', { name: 'Apply' }));
    expect(await screen.findByRole('alert')).toHaveTextContent("Couldn't prepare the picture. Try again.");
    expect(onPick).not.toHaveBeenCalled();
  });

  it('Cancel takes nothing and lets the picture go', async () => {
    const { user } = await openCrop();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:source'));
    expect(onPick).not.toHaveBeenCalled();
  });

  it('says in the field when the picture cannot be opened', async () => {
    vi.mocked(openPicture).mockRejectedValue(new Error('broken'));
    const { user } = field();
    await user.upload(screen.getByLabelText('Choose a new avatar'), png());
    expect(await screen.findByRole('alert')).toHaveTextContent("Couldn't open that picture. Try another file.");
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(onPick).not.toHaveBeenCalled();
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
