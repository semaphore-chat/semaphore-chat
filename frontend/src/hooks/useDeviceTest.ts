import { useState, useCallback, useEffect, useMemo } from 'react';
import { logger } from '../utils/logger';
import { useMicTest } from '../data/micTest';
import { useCameraPreview } from '../data/cameraPreview';
import type { MediaDeviceInfo as DeviceInfo } from './useDeviceSettings';

interface UseDeviceTestOptions {
  videoRef: React.RefObject<HTMLVideoElement | null>;
  getAudioConstraints?: () => MediaStreamConstraints['audio'];
  getVideoConstraints?: () => MediaStreamConstraints['video'];
}

interface UseDeviceTestReturn {
  testingAudio: boolean;
  testingVideo: boolean;
  audioLevel: number;
  /** Un-doubled audio level (0-100) matching the VAD threshold scale */
  rawAudioLevel: number;
  testAudioInput: () => void;
  testVideoInput: () => void;
  stopAudioTest: () => void;
  stopVideoTest: () => void;
}

/**
 * Formats a device label for display. Falls back to a truncated device ID
 * when the browser has not yet been granted permission to read labels.
 */
export function getDeviceLabel(device: DeviceInfo): string {
  if (!device.label || device.label === '') {
    return `${device.kind} (${device.deviceId.slice(0, 8)}...)`;
  }
  return device.label;
}

/**
 * useDeviceTest Hook
 *
 * The classic settings panel's two tests, on top of the capture hooks the new
 * settings page uses: each test owns its own stream, and a stream that only
 * arrives after its test was stopped (or the panel closed) is stopped at once.
 */
export function useDeviceTest({
  videoRef,
  getAudioConstraints,
  getVideoConstraints,
}: UseDeviceTestOptions): UseDeviceTestReturn {
  const [testingAudio, setTestingAudio] = useState(false);
  const [testingVideo, setTestingVideo] = useState(false);

  // Stable per chosen device: a new identity reopens the capture
  const audio = useMemo(() => getAudioConstraints?.() ?? true, [getAudioConstraints]);
  const video = useMemo(() => {
    const constraints = getVideoConstraints?.();
    return typeof constraints === 'object' ? constraints : null;
  }, [getVideoConstraints]);

  const mic = useMicTest(testingAudio, audio);
  const camera = useCameraPreview(testingVideo, video);

  useEffect(() => {
    if (!mic.failed) return;
    logger.error('Failed to test audio');
    setTestingAudio(false);
  }, [mic.failed]);

  useEffect(() => {
    if (!camera.failed) return;
    logger.error('Failed to test video');
    setTestingVideo(false);
  }, [camera.failed]);

  useEffect(() => {
    if (videoRef.current) videoRef.current.srcObject = camera.stream;
  }, [camera.stream, videoRef]);

  return {
    testingAudio,
    testingVideo,
    audioLevel: Math.min(100, mic.level * 2),
    rawAudioLevel: mic.level,
    testAudioInput: useCallback(() => setTestingAudio((on) => !on), []),
    testVideoInput: useCallback(() => setTestingVideo((on) => !on), []),
    stopAudioTest: useCallback(() => setTestingAudio(false), []),
    stopVideoTest: useCallback(() => setTestingVideo(false), []),
  };
}
