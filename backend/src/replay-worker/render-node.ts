import { readdirSync, readFileSync } from 'fs';
import type { ReplayEncoder } from '../livekit/replay-recording.config';

/** PCI vendor IDs a VAAPI/QSV encoder can run on. */
const INTEL = '0x8086';
const AMD = '0x1002';

export interface RenderNodeFs {
  /** Entries of /dev/dri (the nodes this container was given) */
  devices(): string[];
  /** The PCI vendor of a render node (from sysfs), '' if unknown */
  vendor(node: string): string;
}

const realFs: RenderNodeFs = {
  devices: () => {
    try {
      return readdirSync('/dev/dri');
    } catch {
      return [];
    }
  },
  vendor: (node) => {
    try {
      return readFileSync(`/sys/class/drm/${node}/device/vendor`, 'utf8')
        .trim()
        .toLowerCase();
    } catch {
      return '';
    }
  },
};

/**
 * The render node a VAAPI/QSV encode runs on when REPLAY_ENCODER_DEVICE is
 * empty: the first one in this container's /dev/dri from a vendor the
 * encoder supports (QSV: Intel; VAAPI: Intel, then AMD). A device plugin may
 * hand the pod any renderD number, so it isn't assumed to be renderD128.
 * Null when there is none.
 */
export function findRenderNode(
  encoder: ReplayEncoder,
  fs: RenderNodeFs = realFs,
): string | null {
  const vendors =
    encoder === 'h264_qsv'
      ? [INTEL]
      : encoder === 'h264_vaapi'
        ? [INTEL, AMD]
        : [];
  const nodes = fs
    .devices()
    .filter((name) => /^renderD\d+$/.test(name))
    .sort((a, b) => Number(a.slice(7)) - Number(b.slice(7)));
  for (const vendor of vendors) {
    const node = nodes.find((name) => fs.vendor(name) === vendor);
    if (node) return `/dev/dri/${node}`;
  }
  return null;
}
