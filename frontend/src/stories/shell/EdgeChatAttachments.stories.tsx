/**
 * Chat content edge cases — extreme attachment shapes and file names.
 */
import React from 'react';
import { defineScreen, type LadleStoryComponent } from '../fixtures/screenStory';
import {
  edgeChatScenario,
  chatHandlers,
  channelPath,
  mediaChannel,
  filesChannel,
  thumbsChannel,
  useDriver,
  useInjectOptimisticMessages,
  mediaSettled,
  scrollListToBottom,
  INJECTED_ROW,
  type OptimisticSpec,
} from '../fixtures/edge/chat';
import type { Channel } from '../../types/channel.type';

function channelStory(channel: Channel, overlay?: React.ReactNode): LadleStoryComponent {
  return defineScreen(edgeChatScenario, channelPath(channel), { extraHandlers: chatHandlers(), overlay });
}

/** A 400×2400 image, a 3200×300 panorama, and a 16×16 image with no caption. */
export const TallWideTiny = channelStory(mediaChannel);

/** Pictures with and without thumbnails; one too large to load without one is a file tile. */
export const Thumbnails = channelStory(thumbsChannel);

const Inject: React.FC<{ channel: Channel; specs: OptimisticSpec[] }> = ({ channel, specs }) => {
  useInjectOptimisticMessages({ channelId: channel.id }, specs);
  // The rows go in after the list positioned itself: once they're there and
  // the media has sized, show the newest messages.
  useDriver([() => !!document.querySelector(INJECTED_ROW), mediaSettled(), scrollListToBottom()]);
  return null;
};

function uploadStory(specs: OptimisticSpec[]): LadleStoryComponent {
  return channelStory(filesChannel, <Inject channel={filesChannel} specs={specs} />);
}

/** Long, unbroken file names truncate on the tile (full name in its title); the error wraps. */
export const UploadLongNames = uploadStory([
  {
    text: '',
    status: 'sent',
    uploads: [
      { name: 'delivery-queue-consumer-heap-dump-production-eu-west-1-2026-09-22T23-41-07Z.hprof.zip', type: 'application/zip', status: 'uploading', progress: 0.12, bytes: 1_900_000_000 },
      { name: 'Q3 Delivery Reliability Review — FINAL (v7, really final) — with appendix and all the charts.pdf', type: 'application/pdf', status: 'failed', error: 'File type not allowed: application/x-msdownload renamed to .pdf', bytes: 12_000_000 },
      { name: 'screenshot-2026-09-22-at-23.41.07-from-the-staging-cluster-dashboard.png', type: 'image/png', size: [1200, 800], color: '#5865F2', status: 'uploading', progress: 0.99, bytes: 640_000 },
    ],
  },
]);
