import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { PictureField, type PictureFieldProps } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';
import { openPicture, type PictureSource } from '../../kit/fields/openPicture';
import { exportPicture } from '../../kit/fields/exportPicture';

vi.mock('../../kit/fields/openPicture', () => ({ openPicture: vi.fn() }));
vi.mock('../../kit/fields/exportPicture', () => ({ exportPicture: vi.fn() }));

const source = (file: File): PictureSource => ({ file, url: 'blob:source', image: new Image(), width: 1200, height: 800 });
const png = () => new File(['png'], 'a.png', { type: 'image/png' });

const MB = 1024 * 1024;
/** A file that says it is this large. */
const sized = (bytes: number) => Object.defineProperty(png(), 'size', { value: bytes });
const onPick = vi.fn();
const onRemove = vi.fn();

const field = (props: Partial<PictureFieldProps> = {}) =>
  renderWithKit(
    <PictureField label="Avatar" noun="avatar" shape="round" picture={null} hasPicture={false} name="Mira" maxBytes={10 * MB} onPick={onPick} onRemove={onRemove} {...props} />,
  );

describe('PictureField', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // By default a moving picture: handed back as picked.
    vi.mocked(openPicture).mockReset().mockImplementation(async (file) => file);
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

  it('drops a finger whose capture is lost, so it no longer drags', async () => {
    await openCrop();
    const frame = screen.getByTestId('crop-frame');
    frame.getBoundingClientRect = () => ({ left: 0, top: 0, width: 200, height: 200 }) as DOMRect;
    stage().setPointerCapture = vi.fn();
    const at = (clientX: number) => ({ pointerId: 1, button: 0, clientX, clientY: 100 });
    fireEvent.pointerDown(stage(), at(100));
    fireEvent.lostPointerCapture(stage(), at(100));
    fireEvent.pointerMove(stage(), at(140));
    expect(placed()).toEqual({ left: -25, width: 150 });
  });

  it('announces where the picture is after an arrow, and at an edge', async () => {
    const { user } = await openCrop();
    const heard = () => [...document.querySelectorAll('[aria-live="polite"]')].map((node) => node.textContent).join('|');
    await user.keyboard('{ArrowRight}');
    await waitFor(() => expect(heard()).toContain('46% from the left'));
    await user.keyboard('{Shift>}{ArrowRight}{ArrowRight}{ArrowRight}{/Shift}');
    await waitFor(() => expect(heard()).toContain('Left edge of the picture'));
    await user.keyboard('{ArrowDown}');
    await waitFor(() => expect(heard()).toContain("The picture can't move up or down"));
  });

  it('tells a mouse user the keys, and a touch user how to touch', async () => {
    const { unmount } = await openCrop();
    expect(screen.getByText(/drag or arrow keys/)).toBeInTheDocument();
    unmount();
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query === '(pointer: coarse)',
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }));
    await openCrop();
    expect(screen.getByText('Drag to move, pinch or use the slider to zoom.')).toBeInTheDocument();
    expect(screen.queryByText(/arrow keys/)).toBeNull();
  });

  it('can leave its own preview out', () => {
    field({ picture: 'blob:saved', hasPicture: true, preview: false });
    expect(document.querySelector('img')).toBeNull();
    expect(screen.getByRole('button', { name: 'Change avatar' })).toBeInTheDocument();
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

  it('refuses a wrong type and a file over 25 MB, and says why', async () => {
    const user = userEvent.setup({ applyAccept: false });
    field();
    const input = screen.getByLabelText('Choose a new avatar');
    await user.upload(input, new File(['x'], 'a.svg', { type: 'image/svg+xml' }));
    expect(screen.getByRole('alert')).toHaveTextContent('Pick a JPEG, PNG, GIF or WebP image.');
    await user.upload(input, sized(25 * MB + 1));
    expect(screen.getByRole('alert')).toHaveTextContent('Pick an image of 25 MB or less.');
    expect(openPicture).not.toHaveBeenCalled();
    expect(onPick).not.toHaveBeenCalled();
  });

  it('crops a still picture larger than the upload limit', async () => {
    vi.mocked(exportPicture).mockResolvedValue(png());
    vi.mocked(openPicture).mockImplementation(async (file) => source(file));
    const { user } = field();
    await user.upload(screen.getByLabelText('Choose a new avatar'), sized(20 * MB));
    await user.click(await screen.findByRole('button', { name: 'Apply' }));
    await waitFor(() => expect(onPick).toHaveBeenCalledOnce());
  });

  it('refuses a moving picture over the upload limit, and names it', async () => {
    const { user } = field();
    await user.upload(screen.getByLabelText('Choose a new avatar'), sized(10 * MB + 1));
    expect(await screen.findByRole('alert')).toHaveTextContent('A moving picture can be 10 MB at most.');
    expect(onPick).not.toHaveBeenCalled();
  });

  it('takes a moving picture up to a larger limit', async () => {
    const { user } = field({ maxBytes: 25 * MB });
    await user.upload(screen.getByLabelText('Choose a new avatar'), sized(20 * MB));
    await waitFor(() => expect(onPick).toHaveBeenCalledOnce());
  });

  it('checks the cropped picture against the upload limit', async () => {
    vi.mocked(exportPicture).mockResolvedValue(sized(10 * MB + 1));
    const { user } = await openCrop();
    await user.click(screen.getByRole('button', { name: 'Apply' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('The cropped picture is over 10 MB.');
    expect(onPick).not.toHaveBeenCalled();
  });

  it('shows a picked file through its own address, and lets it go', () => {
    const file = new File(['png'], 'a.png', { type: 'image/png' });
    const { unmount } = field({ picture: file, hasPicture: true, shape: 'banner', noun: 'banner' });
    expect(document.querySelector('img')).toHaveAttribute('src', 'blob:picked');
    unmount();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:picked');
  });

  it('is locked while busy, and shows it on Change, also while the whole field is disabled', () => {
    field({ picture: 'blob:saved', hasPicture: true, busy: true, disabled: true });
    const change = screen.getByRole('button', { name: /Change avatar/ });
    expect(change).toHaveAttribute('aria-busy', 'true');
    expect(change).toBeEnabled();
    expect(screen.getByRole('button', { name: /Remove avatar/ })).toBeDisabled();
    expect(screen.getByLabelText('Choose a new avatar')).toBeDisabled();
  });
});
