// @vitest-environment node
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { writeSettingsFile } from '../../../electron/settings-file';
import { withNativeBlock } from '../../../electron/native-handover';

let folder: string;
let file: string;
const onError = vi.fn();

beforeEach(() => {
  folder = fs.mkdtempSync(path.join(os.tmpdir(), 'settings-file-'));
  file = path.join(folder, 'settings.json');
  onError.mockReset();
});

afterEach(() => fs.rmSync(folder, { recursive: true, force: true }));

const read = () => fs.readFileSync(file, 'utf-8');

describe('writeSettingsFile', () => {
  it('creates and replaces the file, leaving nothing else behind', () => {
    writeSettingsFile(file, { closeToTray: true }, onError);
    const first = fs.statSync(file).ino;
    writeSettingsFile(file, { closeToTray: false }, onError);
    expect(JSON.parse(read())).toEqual({ closeToTray: false });
    // A new file renamed over the old one, not the old one rewritten.
    expect(fs.statSync(file).ino).not.toBe(first);
    expect(fs.readdirSync(folder)).toEqual(['settings.json']);
    expect(onError).not.toHaveBeenCalled();
  });

  it('does not write when nothing changed', () => {
    writeSettingsFile(file, { closeToTray: true }, onError);
    const first = fs.statSync(file).ino;
    writeSettingsFile(file, { closeToTray: true }, onError);
    expect(fs.statSync(file).ino).toBe(first);
  });

  it('keeps the old file and no temporary one when the rename fails', () => {
    // A folder where the file belongs: the temporary file is written, the rename fails.
    fs.mkdirSync(file);
    fs.writeFileSync(path.join(file, 'kept'), 'old');
    expect(() => writeSettingsFile(file, { closeToTray: false }, onError)).not.toThrow();
    expect(onError).toHaveBeenCalledOnce();
    expect(fs.readdirSync(folder)).toEqual(['settings.json']);
    expect(fs.readFileSync(path.join(file, 'kept'), 'utf-8')).toBe('old');
  });

  it('reports a file it cannot create', () => {
    const missing = path.join(folder, 'no-such-folder', 'settings.json');
    expect(() => writeSettingsFile(missing, {}, onError)).not.toThrow();
    expect(onError).toHaveBeenCalledOnce();
  });

  it('writes no lone surrogate, whatever string holds one', () => {
    const settings = withNativeBlock(
      { 'old\uDC00': ['\uD800x', { nested: 'y\uD83D' }], emoji: '\u{1F600}' },
      { server: { url: 'https://chat.example.org', name: 'Home \uD83D' } },
    );
    writeSettingsFile(file, settings, onError);
    // JSON.stringify spells a lone surrogate as an escape, and a pair as itself.
    expect(read()).not.toMatch(/\\ud[89a-f][0-9a-f]{2}/i);
    expect(JSON.parse(read())).toEqual({
      'old\uFFFD': ['\uFFFDx', { nested: 'y\uFFFD' }],
      emoji: '\u{1F600}',
      native: { version: 1, server: { url: 'https://chat.example.org', name: 'Home \uFFFD' } },
    });
  });
});
