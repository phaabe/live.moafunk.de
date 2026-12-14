// An uploaded short set, booked a minute ahead, starts by itself and is
// published.
import { test, expect, type Page } from '@playwright/test';
import { MIN_LENGTH } from '../../frontend/src/admin/bookSlot.ts';
import {
  RUN,
  SET_MP3,
  login,
  createShow,
  bookSlot,
  deleteShow,
  deleteLeftovers,
  nextMinute,
  toneBack,
} from '../lib/staging';

/** The scheduler starts a set up to 30 s late; the harbor buffers a few more. */
const SET_STARTS_S = 75;

let page: Page;
let show: { id: number; slug: string } | null = null;
let episode: number | null = null;

test.beforeAll(async ({ browser }) => {
  page = await browser.newPage();
  await login(page);
  await deleteLeftovers(page);
});

test.afterAll(async () => {
  if (show) await deleteShow(page, episode ? [episode] : []);
  await page.close();
});

test('an uploaded set starts by itself and is published', async () => {
  test.setTimeout((MIN_LENGTH + 8) * 60_000);
  const start = nextMinute(90);
  // The shortest slot Book Slot takes. The 70 s set ends long before it, but
  // the wrap-up opens only at the slot end.
  const end = new Date(start.getTime() + MIN_LENGTH * 60_000);

  await test.step('create a Show, book it a minute ahead, upload the set', async () => {
    show = await createShow(page, `e2e-${RUN}-set`);
    // Pre-recorded books without the set; the episode page's Upload your set adds it.
    episode = await bookSlot(page, show.slug, start, end, 'prerecorded');
    await page.getByRole('tab', { name: /Soundcheck/ }).click();
    await page.getByRole('button', { name: 'Upload your set' }).click();
    await page.waitForURL(/mode=prerecorded/);
    await page.locator('input[type=file]').setInputFiles(SET_MP3);
    await expect(page.getByText(/· uploaded/)).toBeVisible({ timeout: 60_000 });
    await page.getByRole('button', { name: 'Save file' }).click();
    await page.waitForURL(new RegExp(`#/shows/${episode}$`));
  });

  await test.step('the set goes on air by itself', async () => {
    await page.waitForTimeout(Math.max(0, start.getTime() - Date.now()));
    await toneBack(SET_STARTS_S);
  });

  await test.step('after its end: Publish episode, Finished', async () => {
    await page.waitForTimeout(Math.max(0, end.getTime() - Date.now()) + 5_000);
    // After its end the episode is "wrapup_open": the page opens on its Recording card.
    await page.reload();
    const publish = page.getByRole('button', { name: 'Publish episode' });
    await expect(publish).toBeEnabled({ timeout: 60_000 });
    await publish.click();
    await expect(publish).toHaveCount(0);
    await page.goto(`/#/shows/${show!.slug}`);
    await expect(page.getByText('Finished', { exact: true })).toBeVisible();
  });
});
