import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { decodeQR } from 'qr/decode.js';
import { QrCode } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { rasterizeSvg } from '../test-utils/rasterizeSvg.mjs';
import { renderWithKit } from '../test-utils/renderWithKit';

const LINK = 'https://chat.example.com/#/link?v=1&s=Zk3qP9sVbN1xT7mR4cW8yH2jL6dF0aGeUiOoKtBnQwE';
const LABEL = 'Code for your phone';

/** The drawn SVG as pixels, at a device pixel ratio, read back with a QR reader. */
async function read(svg: Element, ratio: number): Promise<string> {
  const { width, height, data } = await rasterizeSvg(new XMLSerializer().serializeToString(svg), ratio);
  expect(width).toBe(Math.round(Number(svg.getAttribute('width')) * ratio));
  // A copy made here: the Buffer comes from Node, outside the test environment's own typed arrays.
  return decodeQR({ width, height, data: Uint8Array.from(data) });
}

describe('QrCode', () => {
  it.each([
    ['sm', 1],
    ['sm', 1.25],
    ['md', 1.5],
    ['md', 2],
  ] as const)('a %s code at pixel ratio %s reads back as the text', async (size, ratio) => {
    renderWithKit(<QrCode text={LINK} label={LABEL} size={size} />);
    const code = await screen.findByRole('img', { name: LABEL });
    expect(await read(code, ratio)).toBe(LINK);
  });

  it('is black on white with a margin of four modules', async () => {
    renderWithKit(<QrCode text={LINK} label={LABEL} />);
    const code = await screen.findByRole('img', { name: LABEL });
    expect(code).toHaveAttribute('width', String(tokens.layout.codeMd));
    expect(code.querySelector('rect')).toHaveAttribute('fill', '#FFFFFF');
    const path = code.querySelector('path')!;
    expect(path).toHaveAttribute('fill', '#000000');
    const side = Number(code.getAttribute('viewBox')!.split(' ')[2]);
    const runs = [...path.getAttribute('d')!.matchAll(/M(\d+) (\d+)h(\d+)/g)].map((m) => m.slice(1).map(Number));
    expect(Math.min(...runs.map(([x]) => x))).toBe(4);
    expect(Math.min(...runs.map(([, y]) => y))).toBe(4);
    expect(Math.max(...runs.map(([x, , width]) => x + width))).toBe(side - 4);
    expect(Math.max(...runs.map(([, y]) => y + 1))).toBe(side - 4);
  });

  it('keeps the text out of the markup', async () => {
    const { container } = renderWithKit(<QrCode text={LINK} label={LABEL} />);
    await screen.findByRole('img', { name: LABEL });
    expect(container.innerHTML).not.toContain('chat.example.com');
    expect(container.innerHTML).not.toContain('Zk3qP9');
  });

  it('holds the same space while the text is not known', () => {
    renderWithKit(<QrCode text={null} label={LABEL} />);
    const wait = screen.getByRole('status', { name: LABEL });
    expect(getComputedStyle(wait.closest('div')!).width).toBe(`${tokens.layout.codeMd}px`);
    expect(screen.queryByRole('img')).toBeNull();
  });

  it.each([
    ['empty', ''],
    ['too long', 'secret-'.repeat(1000)],
  ])('says it cannot show an %s text, without quoting it', async (_, text) => {
    const { container } = renderWithKit(<QrCode text={text} label={LABEL} />);
    expect(await screen.findByText('Can’t show the code.')).toBeInTheDocument();
    expect(screen.queryByRole('img')).toBeNull();
    expect(container.innerHTML).not.toContain('secret-');
  });

  it('offers another try when the drawing library does not load', async () => {
    vi.doMock('qr', () => {
      throw new Error('Failed to fetch dynamically imported module');
    });
    const { user } = renderWithKit(<QrCode text={LINK} label={LABEL} />);
    expect(await screen.findByText('Couldn’t load the code.')).toBeInTheDocument();
    vi.doUnmock('qr');
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await read(await screen.findByRole('img', { name: LABEL }), 2)).toBe(LINK);
  });

  it('never shows the earlier code for a new text', async () => {
    const { rerender } = renderWithKit(<QrCode text={LINK} label={LABEL} />);
    await screen.findByRole('img', { name: LABEL });
    rerender(<QrCode text={`${LINK}2`} label={LABEL} />);
    expect(screen.queryByRole('img')).toBeNull();
    expect(await read(await screen.findByRole('img', { name: LABEL }), 2)).toBe(`${LINK}2`);
  });
});
