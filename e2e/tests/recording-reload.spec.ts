// One page reload while on air: the full recording has the audio from before
// and after it, whole and in order. In show 86 (2026-12-27) only the audio
// before the first reload was saved.
import { test, expect, type Page } from '@playwright/test';
import { tone } from '../global-setup';
import {
  RUN,
  TONE_WAV,
  login,
  createShow,
  bookSlot,
  deleteShow,
  deleteLeftovers,
  nextMinute,
} from '../lib/staging';
import { endEpisode, reloadAndGoBackOnAir, soundcheckAndGoLive } from '../lib/studio';
import { hearFile } from '../lib/tones';

/** Another tone after the reload, so the file shows what is from when. */
const BEFORE_HZ = 440;
const AFTER_HZ = 660;
/** Per tone. Together over 60 s: a shorter show counts as not recorded. */
const ON_AIR_S = 35;
/** What a tone may miss in the file: the start, the end and the 2 s crossfade. */
const TOLERANCE_S = 5;

interface Parts {
  parts: { id: string }[];
  join: { status: string; error: string | null } | null;
}
interface Episode {
  latest_recording: { status: string; download_url: string } | null;
}

let page: Page;
let show: { id: number; slug: string } | null = null;
let episode: number | null = null;

async function get<T>(path: string): Promise<T> {
  const res = await page.request.get(path);
  if (!res.ok()) throw new Error(`GET ${path}: ${res.status()} ${await res.text()}`);
  return (await res.json()) as T;
}

/** The fake mic plays `hz` from the next page load on: Chromium reads the file for each new stream. */
const micPlays = (hz: number) => tone(hz, 10, TONE_WAV, []);

test.beforeAll(async ({ browser }) => {
  page = await browser.newPage();
  await login(page);
  await deleteLeftovers(page);
});

test.afterAll(async () => {
  if (show) await deleteShow(page, episode ? [episode] : []);
  await page.close();
});

test('the recording has the audio from before and after a page reload', async () => {
  test.setTimeout(10 * 60_000);

  await test.step('on air, with one page reload', async () => {
    show = await createShow(page, `e2e-${RUN}-reload`);
    const start = nextMinute(60);
    episode = await bookSlot(page, show.slug, start, new Date(start.getTime() + 60 * 60_000));
    micPlays(BEFORE_HZ);
    await page.goto(`/#/stream/live?show=${episode}`);
    await soundcheckAndGoLive(page);
    await page.waitForTimeout(ON_AIR_S * 1000);
    micPlays(AFTER_HZ);
    await reloadAndGoBackOnAir(page);
    await page.waitForTimeout(ON_AIR_S * 1000);
    await endEpisode(page);
  });

  const url = await test.step('join both recordings', async () => {
    const wait = { timeout: 3 * 60_000, intervals: [3_000] };
    const recording = async () => (await get<Episode>(`/api/shows/${episode}`)).latest_recording;
    await expect.poll(async () => (await recording())?.status, wait).toBe('raw');
    const path = `/api/shows/${episode}/recording/parts`;
    const { parts } = await get<Parts>(path);
    expect(parts).toHaveLength(2);
    const used = await page.request.post(`${path}/use`, {
      data: { parts: parts.map((p) => p.id) },
    });
    expect(used.status(), await used.text()).toBe(202);
    const join = async () => (await get<Parts>(path)).join;
    await expect.poll(async () => (await join())?.status, wait).not.toBe('joining');
    expect(await join()).toEqual({ status: 'ready', error: null });
    return (await recording())!.download_url;
  });

  await test.step('the file has both tones, whole and in order', async () => {
    const heard = await hearFile(url, [BEFORE_HZ, AFTER_HZ]);
    console.log(`the recording: ${JSON.stringify(heard)}`);
    const tones = heard.filter((run) => run.hz !== 0);
    expect(tones.map((run) => run.hz)).toEqual([BEFORE_HZ, AFTER_HZ]);
    for (const run of tones) expect(run.seconds).toBeGreaterThan(ON_AIR_S - TOLERANCE_S);
  });
});
