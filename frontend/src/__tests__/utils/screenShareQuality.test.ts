import { describe, it, expect, vi, afterEach } from 'vitest';
import { BackupCodecPolicy } from 'livekit-client';
import {
  BACKUP_CODEC_POLICY_SIMULCAST,
  canEncodeH264,
  computeScreenShareBitrate as bitrate,
  computeScreenSharePublishOptions,
  getScreenShareContentHint,
  SCREEN_SHARE_AUDIO_PUBLISH_OPTIONS,
} from '../../utils/screenShareQuality';

describe('computeScreenShareBitrate', () => {
  it('is monotonic in width, height and fps', () => {
    expect(bitrate(2560, 1080, 30)).toBeGreaterThan(bitrate(1280, 1080, 30));
    expect(bitrate(1920, 1440, 30)).toBeGreaterThan(bitrate(1920, 720, 30));
    expect(bitrate(1920, 1080, 60)).toBeGreaterThan(bitrate(1920, 1080, 30));
    expect(bitrate(1920, 1080, 30)).toBeGreaterThan(bitrate(1920, 1080, 15));
  });

  it('lands in the target range for common captures', () => {
    const b1080 = bitrate(1920, 1080, 60);
    expect(b1080).toBeGreaterThanOrEqual(8e6);
    expect(b1080).toBeLessThanOrEqual(10e6);
    const b1440 = bitrate(2560, 1440, 60);
    expect(b1440).toBeGreaterThanOrEqual(12e6);
    expect(b1440).toBeLessThanOrEqual(15e6);
    const b4k = bitrate(3840, 2160, 60);
    expect(b4k).toBeGreaterThanOrEqual(20e6);
    expect(b4k).toBeLessThanOrEqual(26e6);
  });

  it('1080p30 is at least double the old 2.5 Mbps default', () => {
    expect(bitrate(1920, 1080, 30)).toBeGreaterThanOrEqual(5e6);
  });

  it('has a floor and a ceiling', () => {
    expect(bitrate(2, 2, 1)).toBe(150_000);
    expect(bitrate(7680, 4320, 120)).toBe(50_000_000);
  });

  it('is a multiple of 100 kbps', () => {
    for (const [w, h, f] of [[1920, 1080, 60], [1366, 768, 30], [853, 480, 15], [2560, 1440, 60]]) {
      expect(bitrate(w, h, f) % 100_000).toBe(0);
    }
  });
});

describe('computeScreenSharePublishOptions', () => {
  it('builds 1080p60 options', () => {
    const o = computeScreenSharePublishOptions(1920, 1080, 60);
    expect(o.screenShareEncoding.maxFramerate).toBe(60);
    expect(o.screenShareEncoding.maxBitrate).toBe(bitrate(1920, 1080, 60));
    expect(o.simulcast).toBe(true);
    expect(o.videoCodec).toBe('h264');
    expect(o.backupCodec).toEqual({ codec: 'vp8' });
    expect(o.backupCodecPolicy).toBe(BackupCodecPolicy.SIMULCAST);
    expect(o.screenShareSimulcastLayers).toHaveLength(2);
    const [low, mid] = o.screenShareSimulcastLayers;
    expect(mid).toMatchObject({ width: 960, height: 540, encoding: { maxFramerate: 30 } });
    expect(low).toMatchObject({ width: 480, height: 270, encoding: { maxFramerate: 15 } });
    expect(mid.encoding.maxBitrate).toBe(bitrate(960, 540, 30));
    expect(low.encoding.maxBitrate).toBe(bitrate(480, 270, 15));
    expect(mid.encoding.maxBitrate).toBeLessThan(o.screenShareEncoding.maxBitrate);
    expect(low.encoding.maxBitrate).toBeLessThan(mid.encoding.maxBitrate);
  });

  it('builds 4K60 layers', () => {
    const [low, mid] = computeScreenSharePublishOptions(3840, 2160, 60).screenShareSimulcastLayers;
    expect(low).toMatchObject({ width: 960, height: 540, encoding: { maxFramerate: 15 } });
    expect(mid).toMatchObject({ width: 1920, height: 1080, encoding: { maxFramerate: 30 } });
  });

  it('caps layer fps at the top fps', () => {
    const o = computeScreenSharePublishOptions(1280, 720, 15);
    expect(o.screenShareEncoding.maxFramerate).toBe(15);
    for (const l of o.screenShareSimulcastLayers) expect(l.encoding.maxFramerate).toBe(15);
  });

  it.each([
    ['959 px wide', 959, 540, false],
    ['960 px wide', 960, 540, true],
    ['portrait, 959 px tall', 540, 959, false],
    ['portrait, 960 px tall', 540, 960, true],
    ['under 480 px', 400, 300, false],
  ])('%s: simulcast only from 960 px on the long side', (_name, w, h, simulcast) => {
    const o = computeScreenSharePublishOptions(w, h, 30);
    expect(o.simulcast).toBe(simulcast);
    expect(o.screenShareSimulcastLayers).toHaveLength(simulcast ? 2 : 0);
    // The rest does not depend on the threshold.
    expect(o.backupCodec).toEqual({ codec: 'vp8' });
    expect(o.screenShareEncoding.maxBitrate).toBe(bitrate(w, h, 30));
  });

  it('keeps layer dimensions even', () => {
    const o = computeScreenSharePublishOptions(1366, 769, 60);
    for (const l of o.screenShareSimulcastLayers) {
      expect(l.width % 2).toBe(0);
      expect(l.height % 2).toBe(0);
    }
  });

  it('keeps resolution at every frame rate', () => {
    for (const fps of [15, 30, 60]) {
      expect(computeScreenSharePublishOptions(1920, 1080, fps).degradationPreference).toBe('maintain-resolution');
    }
  });

  it('publishes plain VP8, with the same layers and no backup, when asked for', () => {
    const vp8 = computeScreenSharePublishOptions(1920, 1080, 60, 'vp8');
    const h264 = computeScreenSharePublishOptions(1920, 1080, 60);
    expect(vp8.videoCodec).toBe('vp8');
    expect(vp8.backupCodec).toBeUndefined();
    expect(vp8.backupCodecPolicy).toBeUndefined();
    expect(vp8.screenShareSimulcastLayers).toEqual(h264.screenShareSimulcastLayers);
    expect(vp8.screenShareEncoding).toEqual(h264.screenShareEncoding);
  });

  it('normalizes invalid fps to 30', () => {
    for (const bad of [0, NaN, undefined as unknown as number]) {
      expect(computeScreenSharePublishOptions(1920, 1080, bad).screenShareEncoding.maxFramerate).toBe(30);
    }
  });
});

describe('getScreenShareContentHint', () => {
  it('maps fps to a hint', () => {
    expect(getScreenShareContentHint(60)).toBe('motion');
    expect(getScreenShareContentHint(30)).toBe('motion');
    expect(getScreenShareContentHint(15)).toBe('detail');
  });
});

describe('SCREEN_SHARE_AUDIO_PUBLISH_OPTIONS', () => {
  it('is high-bitrate stereo without DTX', () => {
    expect(SCREEN_SHARE_AUDIO_PUBLISH_OPTIONS.dtx).toBe(false);
    expect(SCREEN_SHARE_AUDIO_PUBLISH_OPTIONS.audioPreset.maxBitrate).toBe(128000);
    expect(SCREEN_SHARE_AUDIO_PUBLISH_OPTIONS.forceStereo).toBe(true);
  });
});

describe('canEncodeH264', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  const stubSender = (mimeTypes: string[] | null) => {
    vi.stubGlobal('RTCRtpSender', {
      getCapabilities: () => (mimeTypes ? { codecs: mimeTypes.map((mimeType) => ({ mimeType })) } : null),
    });
  };

  it('is true when the sender capabilities list H.264', () => {
    stubSender(['video/VP8', 'video/H264', 'video/rtx']);
    expect(canEncodeH264()).toBe(true);
  });

  it('is false without H.264 (Firefox before its OpenH264 plugin is in)', () => {
    stubSender(['video/VP8', 'video/VP9']);
    expect(canEncodeH264()).toBe(false);
  });

  it('is false without WebRTC capabilities', () => {
    stubSender(null);
    expect(canEncodeH264()).toBe(false);
    vi.stubGlobal('RTCRtpSender', undefined);
    expect(canEncodeH264()).toBe(false);
  });

  it('matches livekit-client BackupCodecPolicy.SIMULCAST', () => {
    expect(BACKUP_CODEC_POLICY_SIMULCAST).toBe(BackupCodecPolicy.SIMULCAST);
  });
});
