import { defineConfig } from '@playwright/test';
import { STAGING_URL, TONE_WAV } from './lib/staging';

/** Pages the tests open. Their help tour opens on a first visit and would cover the page. */
const TOURS_SEEN = [
  'dashboard',
  'shows',
  'show-create',
  'show-book',
  'show-series',
  'show-detail',
  'show-announce',
  'stream-live',
  'stream-on-air',
  'admin-track-library',
];

/** A browser where every help tour was seen: keys without a user id move to the signed-in user's seen list. */
export const toursSeen = (url: string) => ({
  cookies: [],
  origins: [
    {
      origin: new URL(url).origin,
      localStorage: [{ name: 'tour_seen', value: JSON.stringify(TOURS_SEEN) }],
    },
  ],
});

// One show at a time: both tests book slots on the shared staging server.
export default defineConfig({
  testDir: './tests',
  workers: 1,
  // A committed test.only would make CI run one test and pass.
  forbidOnly: !!process.env.CI,
  retries: 0,
  globalSetup: './global-setup.ts',
  globalTeardown: './global-teardown.ts',
  reporter: [['list'], ['html', { open: 'never' }]],
  // Own CI jobs, own checks on the test dashboard: `--project chaos` / `--project instagram` /
  // `--project soundcloud`.
  projects: [
    // A click on a missing or disabled button fails after a minute, not at the test timeout.
    { name: 'chaos', testIgnore: /(instagram|soundcloud)\.spec\.ts$/, use: { actionTimeout: 60_000 } },
    { name: 'instagram', testMatch: /instagram\.spec\.ts$/, use: { actionTimeout: 60_000 } },
    { name: 'soundcloud', testMatch: /soundcloud\.spec\.ts$/, use: { actionTimeout: 60_000 } },
  ],
  use: {
    baseURL: STAGING_URL,
    storageState: toursSeen(STAGING_URL),
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    permissions: ['microphone'],
    launchOptions: {
      args: [
        '--use-fake-device-for-media-stream',
        '--use-fake-ui-for-media-stream',
        `--use-file-for-fake-audio-capture=${TONE_WAV}`,
        '--autoplay-policy=no-user-gesture-required',
      ],
    },
  },
});
