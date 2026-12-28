import '@testing-library/jest-dom/vitest';
import { cleanup, configure } from '@testing-library/react';
import { beforeAll, afterEach, afterAll } from 'vitest';
import { setE2eeNeedDefault } from '../e2ee/device/need';
import { server } from './msw/server';
import { expectNoUnplannedRequests, onUnplanned, watchRequests } from './msw/unplannedRequests';

// Note: axe-core a11y assertions use `expectNoAxeViolations()` from
// `../test-utils/a11y`, not a `toHaveNoViolations` custom matcher.
// vitest-axe@0.1.0's `toHaveNoViolations` is broken for this project's
// vitest/TS versions two different ways (its `extend-expect` entrypoint
// ships an empty dist file, and its `matchers` entrypoint re-exports the
// function `export type`-only, so it can't be used as a value) — see
// test-utils/a11y.ts for the full explanation.

// RTL's default findBy*/waitFor timeout (1000ms) assumes a lightly-loaded
// machine. Under v8 coverage instrumentation + constrained CI parallelism,
// real timers (debounce, MSW round-trips) can occasionally take longer to
// fire even though nothing is actually stuck — bumping this gives assertions
// realistic headroom instead of trading it for a global vitest testTimeout
// bump alone.
configure({ asyncUtilTimeout: 5000 });

// No `useE2eeEngine` is mounted in most tests: as a browser that keeps nothing, with encrypted chats off.
beforeAll(() => setE2eeNeedDefault('none'));

// A request with no matching handler fails the test (msw/unplannedRequests.ts).
beforeAll(() => {
  watchRequests(server);
  server.listen({ onUnhandledFrame: onUnplanned });
});
afterEach(async () => {
  // Unmount first: what a component sends while unmounting belongs to this test.
  cleanup();
  try {
    await expectNoUnplannedRequests();
  } finally {
    await resetAfterTest();
  }
});

async function resetAfterTest() {
  server.resetHandlers();
  setE2eeNeedDefault('none');
  // Composer drafts (useComposerDraft) live in sessionStorage; don't let one
  // test's unsent text show up in the next test's composer.
  try {
    sessionStorage.clear();
  } catch {
    // ignore: storage may be stubbed by a test
  }
}

afterAll(async () => {
  try {
    // Anything sent after the last test's check.
    await expectNoUnplannedRequests();
  } finally {
    server.close();
  }
});
