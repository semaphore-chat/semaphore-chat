import { describe, expect, it } from 'vitest';
import { sizeName, streamQualityLabel } from '../../utils/streamQualityLabel';
import { screenShareUploadMbps, computeScreenSharePublishOptions } from '../../utils/screenShareQuality';

describe('stream quality label', () => {
  it.each([
    [1920, 1080, '1080p'],
    [3840, 2160, '4K'],
    [7680, 4320, '8K'],
    [2560, 1440, '1440p'],
    [3440, 1440, '1440p'],
    [1080, 1920, '1080p'],
    [1918, 1078, '1080p'],
    [3840, 2080, '4K'],
    [1234, 678, '678p'],
    [3840, 600, '600p'],
  ])('names %ix%i as %s', (width, height, name) => {
    expect(sizeName(width, height)).toBe(name);
  });

  it('adds the frame rate, snapped to a common one when close', () => {
    expect(streamQualityLabel(1920, 1080, 59.6)).toBe('1080p 60');
    expect(streamQualityLabel(3840, 2160, 61)).toBe('4K 60');
    expect(streamQualityLabel(1920, 1080, 29)).toBe('1080p 30');
    expect(streamQualityLabel(1920, 1080, 7)).toBe('1080p 7');
  });

  it('is the size alone until the frame rate is known', () => {
    expect(streamQualityLabel(1920, 1080, null)).toBe('1080p');
    expect(streamQualityLabel(1920, 1080, 0)).toBe('1080p');
  });

  it('is nothing until there is a picture', () => {
    expect(streamQualityLabel(0, 0, 60)).toBeNull();
  });
});

describe('screen share upload', () => {
  it('is the sum of the layers the share publishes', () => {
    const spec = computeScreenSharePublishOptions(1920, 1080, 60);
    const layers = [spec.screenShareEncoding, ...spec.screenShareSimulcastLayers.map((l) => l.encoding)];
    expect(screenShareUploadMbps(1920, 1080, 60)).toBe(Math.round(layers.reduce((s, l) => s + l.maxBitrate, 0) / 1e6));
    expect(screenShareUploadMbps(1920, 1080, 60)).toBe(11);
  });
});
