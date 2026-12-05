/**
 * End-to-end check of a running replay worker through Redis: queues one clip
 * encode of the bench sample on the worker's queue and waits for a worker to
 * finish it. Bundled into the replay worker image, for the image check and to
 * check a deployment:
 *
 *   docker run --rm -e REDIS_HOST=… <replay-worker image> node dist/src/queue-check.js
 *
 * Options: --sample <webm> (default the bundled sample; the path must be the
 * same in the worker), --seconds <n> (clip length, default 10), --timeout <s>
 * (default 120). REDIS_HOST/PORT/PASSWORD/DB as for the worker. The clip is
 * written to the worker's /tmp and left there. Prints the job's result; exits
 * 1 if the encode fails or no worker finishes it in time.
 */
import { Queue, QueueEvents } from 'bullmq';
import {
  JOBS_QUEUE_PREFIX,
  REPLAY_CLIP_ENCODE_QUEUE,
} from '../jobs/jobs.constants';
import type {
  ReplayClipEncodeJobData,
  ReplayClipEncodeResult,
} from '../jobs/jobs.types';
import { DEFAULT_SAMPLE, streams } from './bench-sample';

export interface QueueCheckOptions {
  sample: string;
  seconds: number;
  timeoutSeconds: number;
}

export function parseQueueCheckArgs(argv: string[]): QueueCheckOptions {
  const options: QueueCheckOptions = {
    sample: DEFAULT_SAMPLE,
    seconds: 10,
    timeoutSeconds: 120,
  };
  for (let i = 0; i < argv.length; i++) {
    const value = argv[i + 1];
    switch (argv[i]) {
      case '--sample':
        options.sample = value;
        i++;
        break;
      case '--seconds':
      case '--timeout': {
        const n = Number(value);
        if (!(n > 0)) throw new Error(`${argv[i]} needs a positive number`);
        if (argv[i] === '--seconds') options.seconds = n;
        else options.timeoutSeconds = n;
        i++;
        break;
      }
      default:
        throw new Error(`unknown option ${argv[i]}`);
    }
  }
  return options;
}

/** The encode job for the first `seconds` of the sample. */
export function sampleJob(
  sample: string,
  probe: Awaited<ReturnType<typeof streams>>,
  seconds: number,
  outputPath: string,
): ReplayClipEncodeJobData {
  const video = probe.streams.find((s) => s.codec_type === 'video');
  if (!video?.width || !video.height) {
    throw new Error(`${sample} has no video stream`);
  }
  return {
    source: {
      concat: `ffconcat version 1.0\nfile '${sample.replace(/'/g, "'\\''")}'\nduration ${probe.duration.toFixed(3)}\n`,
      durationSeconds: probe.duration,
      hasAudio: probe.streams.some((s) => s.codec_type === 'audio'),
      width: video.width,
      height: video.height,
    },
    startSeconds: 0,
    endSeconds: Math.min(seconds, probe.duration),
    outputPath,
  };
}

async function main(): Promise<void> {
  const options = parseQueueCheckArgs(process.argv.slice(2));
  const data = sampleJob(
    options.sample,
    await streams(options.sample),
    options.seconds,
    `/tmp/queue-check-${Date.now()}.mp4`,
  );
  const connection = {
    host: process.env.REDIS_HOST || 'localhost',
    port: parseInt(process.env.REDIS_PORT || '6379', 10),
    password: process.env.REDIS_PASSWORD || undefined,
    db: parseInt(process.env.REDIS_DB || '0', 10),
    maxRetriesPerRequest: null,
  };
  const queue = new Queue(REPLAY_CLIP_ENCODE_QUEUE, {
    connection,
    prefix: JOBS_QUEUE_PREFIX,
  });
  const events = new QueueEvents(REPLAY_CLIP_ENCODE_QUEUE, {
    connection,
    prefix: JOBS_QUEUE_PREFIX,
  });
  try {
    await events.waitUntilReady();
    const job = await queue.add('encode', data, {
      attempts: 1,
      removeOnComplete: { age: 3600 },
      removeOnFail: { age: 86400 },
    });
    const started = Date.now();
    const result = (await job.waitUntilFinished(
      events,
      options.timeoutSeconds * 1000,
    )) as ReplayClipEncodeResult;
    console.log(
      JSON.stringify({
        ...result,
        seconds: data.endSeconds,
        tookSeconds: (Date.now() - started) / 1000,
      }),
    );
  } finally {
    await events.close();
    await queue.close();
  }
}

if (require.main === module) {
  main().catch((error: unknown) => {
    console.error(
      `queue-check: ${error instanceof Error ? error.message : String(error)}`,
    );
    process.exit(1);
  });
}
