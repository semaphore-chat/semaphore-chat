import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * Only a browser decodes a picture, lays out the frame and draws a canvas: the crop step's drag, wheel and keys on a
 * real picture, and the size and pixels of what it saves (kit `PictureField`).
 */
const VIEWPORT = { width: 1280, height: 900 };

/**
 * A picture of two halves, left red and right blue (`rotated`: a JPEG stored that way whose EXIF orientation 6 turns
 * it a quarter right, so it shows red on top).
 */
async function halves(page: Page, width: number, height: number, type = 'image/png', rotated = false) {
  const bytes = await page.evaluate(
    async ({ width, height, type, rotated }) => {
      const canvas = document.createElement('canvas');
      canvas.width = width;
      canvas.height = height;
      const context = canvas.getContext('2d')!;
      context.fillStyle = '#ff0000';
      context.fillRect(0, 0, width / 2, height);
      context.fillStyle = '#0000ff';
      context.fillRect(width / 2, 0, width / 2, height);
      const blob = await new Promise<Blob>((resolve) => canvas.toBlob((b) => resolve(b!), type, 1));
      const data = Array.from(new Uint8Array(await blob.arrayBuffer()));
      if (!rotated) return data;
      // An APP1 segment after the start-of-image marker: a big-endian TIFF with one tag, Orientation = 6.
      const exif = [
        0xff, 0xe1, 0x00, 0x22, 0x45, 0x78, 0x69, 0x66, 0, 0, 0x4d, 0x4d, 0, 0x2a, 0, 0, 0, 8, 0, 1,
        0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0,
      ];
      return [...data.slice(0, 2), ...exif, ...data.slice(2)];
    },
    { width, height, type, rotated },
  );
  return { name: type === 'image/png' ? 'halves.png' : 'halves.jpg', mimeType: type, buffer: Buffer.from(bytes) };
}

async function pick(page: Page, noun: string, file: Awaited<ReturnType<typeof halves>>) {
  await page.getByLabel(`Choose a new ${noun}`).setInputFiles(file);
  const sheet = page.getByRole('dialog', { name: `Edit ${noun}` });
  await expect(sheet).toBeVisible();
  // A phone's sheet slides up: its boxes are only right once it has arrived.
  await sheet.evaluate((el) => Promise.all(el.getAnimations().map((animation) => animation.finished)));
  return sheet;
}

/** Applies, and reads the saved picture off the field's preview: its size, type and the colour at a few points. */
async function apply(page: Page, noun: string) {
  const sheet = page.getByRole('dialog', { name: `Edit ${noun}` });
  await sheet.getByRole('button', { name: 'Apply' }).click();
  await expect(sheet).toBeHidden();
  const preview = page.getByRole('group', { name: noun === 'avatar' ? 'Avatar' : 'Banner' }).locator('img');
  await expect(preview).toBeVisible();
  return preview.evaluate(async (img: HTMLImageElement) => {
    await img.decode();
    const blob = await (await fetch(img.src)).blob();
    const canvas = document.createElement('canvas');
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    const context = canvas.getContext('2d')!;
    context.drawImage(img, 0, 0);
    const at = (fx: number, fy: number) => {
      const [r, , b, a] = context.getImageData(Math.floor(fx * (canvas.width - 1)), Math.floor(fy * (canvas.height - 1)), 1, 1).data;
      return a === 0 ? 'clear' : r > b ? 'red' : 'blue';
    };
    return {
      width: canvas.width,
      height: canvas.height,
      type: blob.type,
      left: at(0.02, 0.5),
      middle: at(0.45, 0.5),
      right: at(0.98, 0.5),
      top: at(0.5, 0.02),
      bottom: at(0.5, 0.98),
    };
  });
}

/** How far right of the frame's left edge the picture starts, in frame widths (0 or less). */
const offset = (page: Page) =>
  page.getByTestId('crop-frame').evaluate((frame) => {
    const box = frame.getBoundingClientRect();
    return (frame.querySelector('img')!.getBoundingClientRect().left - box.left) / box.width;
  });
const scale = (page: Page) =>
  page.getByTestId('crop-frame').evaluate((frame) => frame.querySelector('img')!.getBoundingClientRect().width / frame.getBoundingClientRect().width);

test.describe('picture crop', () => {
  test.beforeEach(async ({ page }) => openStory(page, 'kit-picture-field--pick', VIEWPORT));

  test('saves a square of the middle, at most 1024 wide, in the picture’s own type', async ({ page }) => {
    await pick(page, 'avatar', await halves(page, 4000, 2000));
    const saved = await apply(page, 'avatar');
    expect(saved).toMatchObject({ width: 1024, height: 1024, type: 'image/png', left: 'red', right: 'blue' });
  });

  test('drag moves the picture, and what is saved is what the frame showed', async ({ page }) => {
    await pick(page, 'avatar', await halves(page, 1600, 800, 'image/jpeg'));
    expect(await offset(page)).toBeCloseTo(-0.5, 2);
    const box = (await page.getByTestId('crop-frame').boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 1.5, box.y + box.height / 2, { steps: 8 });
    await page.mouse.up();
    // Dragged right as far as it goes: the picture's left edge is the frame's.
    expect(await offset(page)).toBeCloseTo(0, 2);
    const saved = await apply(page, 'avatar');
    expect(saved).toMatchObject({ width: 800, height: 800, type: 'image/jpeg', left: 'red', middle: 'red', right: 'red' });
  });

  test('the wheel zooms about the pointer, and the keys move and zoom', async ({ page }) => {
    await pick(page, 'avatar', await halves(page, 1600, 800));
    const box = (await page.getByTestId('crop-frame').boundingBox())!;
    await page.mouse.move(box.x + 1, box.y + box.height / 2);
    await page.mouse.wheel(0, -5000);
    // As far in as it goes (4 times), about the left edge.
    await expect.poll(() => scale(page)).toBeCloseTo(8, 1);
    expect(await offset(page)).toBeCloseTo(-2, 1);
    const stage = page.getByRole('application', { name: 'Position of the avatar' });
    await stage.press('-');
    await expect.poll(() => scale(page)).toBeCloseTo(7.8, 1);
    const before = await offset(page);
    await stage.press('Shift+ArrowRight');
    await expect.poll(() => offset(page)).toBeCloseTo(before + 0.1, 2);
    const saved = await apply(page, 'avatar');
    // 800 px of crop at 3.9 times: its own pixels, not scaled up.
    expect(saved).toMatchObject({ width: 205, height: 205, left: 'red', right: 'red' });
  });

  test('a banner is saved 3:1, at most 1500 wide', async ({ page }) => {
    await pick(page, 'banner', await halves(page, 3000, 2000));
    const saved = await apply(page, 'banner');
    expect(saved).toMatchObject({ width: 1500, height: 500, left: 'red', right: 'blue' });
  });

  test('a JPEG turned by its EXIF orientation is cropped as it shows', async ({ page }) => {
    await pick(page, 'avatar', await halves(page, 800, 400, 'image/jpeg', true));
    // Stored wide, shown tall: the picture fills the frame's width and overflows it downwards.
    expect(await scale(page)).toBeCloseTo(1, 2);
    const saved = await apply(page, 'avatar');
    expect(saved).toMatchObject({ width: 400, height: 400, top: 'red', bottom: 'blue' });
  });

  test('see-through stays see-through', async ({ page }) => {
    const bytes = await page.evaluate(async () => {
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = 64;
      const blob = await new Promise<Blob>((resolve) => canvas.toBlob((b) => resolve(b!), 'image/webp'));
      return Array.from(new Uint8Array(await blob.arrayBuffer()));
    });
    await pick(page, 'avatar', { name: 'clear.webp', mimeType: 'image/webp', buffer: Buffer.from(bytes) });
    const saved = await apply(page, 'avatar');
    expect(saved).toMatchObject({ width: 64, type: 'image/webp', middle: 'clear' });
  });
});

test.describe('picture crop on a phone', () => {
  test('two fingers zoom', async ({ page }) => {
    await openStory(page, 'kit-picture-field--pick', { width: 390, height: 844 });
    await pick(page, 'avatar', await halves(page, 1600, 800));
    const box = (await page.getByTestId('crop-frame').boundingBox())!;
    const y = box.y + box.height / 2;
    const cdp = await page.context().newCDPSession(page);
    const touch = (type: string, ...xs: number[]) =>
      cdp.send('Input.dispatchTouchEvent', { type: type as 'touchStart', touchPoints: xs.map((x, id) => ({ x, y, id })) });
    const middle = box.x + box.width / 2;
    await touch('touchStart', middle - 40, middle + 40);
    for (let spread = 50; spread <= 80; spread += 10) await touch('touchMove', middle - spread, middle + spread);
    await touch('touchEnd');
    await expect.poll(() => scale(page)).toBeGreaterThan(3.5);
  });
});

test.describe('picture crop on a small or sideways phone', () => {
  for (const viewport of [
    { width: 375, height: 550 },
    { width: 844, height: 390 },
  ]) {
    for (const noun of ['avatar', 'banner']) {
      test(`${noun}: the frame, the slider and the actions show without scrolling at ${viewport.width}x${viewport.height}`, async ({ page }) => {
        await openStory(page, 'kit-picture-field--pick', viewport);
        const sheet = await pick(page, noun, await halves(page, 1600, 800));
        const scroll = await sheet.locator('[data-kit-sheet-body]').evaluate((body) => body.scrollHeight - body.clientHeight);
        expect(scroll).toBeLessThanOrEqual(0);
        const controls = [
          page.getByTestId('crop-frame'),
          sheet.getByRole('slider', { name: 'Zoom' }),
          sheet.getByRole('button', { name: 'Apply' }),
        ];
        for (const control of controls) await expect(control).toBeInViewport({ ratio: 1 });
        // Large enough to aim in.
        expect((await page.getByTestId('crop-frame').boundingBox())!.height).toBeGreaterThanOrEqual(100);
        const tops = await Promise.all(
          ['Reset', 'Cancel', 'Apply'].map(async (name) => (await sheet.getByRole('button', { name }).boundingBox())!.y),
        );
        expect(new Set(tops).size).toBe(1);
      });
    }
  }
});
