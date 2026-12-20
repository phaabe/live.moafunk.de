import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App } from 'vue';
import { createPinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router';
import { useAuthStore } from '../stores/auth';
import BookSlotPage from '../pages/BookSlotPage.vue';
import { openReplaceFile } from '../replaceFile';
import { setLength, slotDate } from '../episodeRow';
import type { BookedTime, Series, SlotProposal } from '../api';
import { expectFlow } from '../flow/expectFlow';
import {
  addDays,
  berlinNow,
  bookedWindows,
  clash,
  hhmm,
  lengthBetween,
  lengthText,
  nextFullHour,
  parseHhmm,
  problemOf,
  windowOf,
} from '../bookSlot';
import { episodeDay } from '../episodeRow';

function series(slug: string, name: string): Series {
  return {
    id: slug.length,
    slug,
    name,
    cover_url: null,
    rhythm: { repeat_rule: 'weekly', weekday: 7, start_time: '12:00', end_time: '14:00' },
    rhythm_line: 'Sundays · 12:00–14:00',
  };
}

const BRUNCHTIME = series('brunchtime', 'Brunchtime');
/** "No fixed rhythm" and no history: no proposals. */
const STEPPER: Series = {
  ...series('stepper', 'Most Silent Stepper'),
  rhythm: null,
  rhythm_line: null,
};
const proposal = (
  date: string,
  start_time: string,
  end_time: string,
  tag: string,
  picked = false
): SlotProposal => ({ date, start_time, end_time, tag, picked });
/** The flow's example proposals, in date order. */
const PROPOSALS = [
  proposal('2026-10-28', '19:00', '21:00', 'Often on air'),
  proposal('2026-11-01', '12:00', '14:00', 'Rhythm', true),
  proposal('2026-11-08', '15:00', '17:00', '12:00 taken'),
  proposal('2026-11-15', '12:00', '14:00', 'Rhythm'),
];

let app: App | undefined;
let root: HTMLDivElement;
let booked: BookedTime[];
/** Booked-times loads per "from" date. */
let bookedLoads: Record<string, number>;
let requests: { url: string; method: string; body: unknown }[];
let bookResponse: () => Response;
let finalizeResponse: () => Response;
/** File name the upload finalize answers with. */
let setName: string;

beforeEach(() => {
  // The flow's example time: Di 27.10.2026, 22:13 in Berlin (winter time, UTC+1).
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date('2026-10-27T21:13:20Z'));
  booked = [];
  bookedLoads = {};
  requests = [];
  bookResponse = () => Response.json({ id: 77 }, { status: 201 });
  setName = 'set.mp3';
  finalizeResponse = () => Response.json({ upload_id: 's1', filename: setName, duration: 7120 });
  root = document.createElement('div');
  document.body.appendChild(root);
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      const method = options?.method ?? 'GET';
      const body = typeof options?.body === 'string' ? JSON.parse(options.body) : options?.body;
      requests.push({ url, method, body });
      if (url === '/api/series/brunchtime') return Response.json({ ...BRUNCHTIME, episodes: [] });
      if (url === '/api/series/stepper') return Response.json({ ...STEPPER, episodes: [] });
      // Another host's Show: viewable, but not bookable.
      if (url === '/api/series/other')
        return Response.json({ ...series('other', 'Other'), can_edit: false, episodes: [] });
      if (url === '/api/series/brunchtime/proposals')
        return Response.json({ proposals: PROPOSALS });
      if (url === '/api/series/stepper/proposals') return Response.json({ proposals: [] });
      const range = /^\/api\/booked-times\?from=([\d-]+)&to=([\d-]+)$/.exec(url);
      if (range) {
        const [, from, to] = range;
        bookedLoads[from] = (bookedLoads[from] ?? 0) + 1;
        // As the server: from the day before `from` (an overnight show reaches into it).
        const times = booked.filter((b) => b.date >= addDays(from, -1) && b.date <= to);
        return Response.json({ times });
      }
      if (url.endsWith('/episodes')) return bookResponse();
      if (url === '/api/series/brunchtime/upload/init') return Response.json({ session_id: 's1' });
      if (url.startsWith('/api/series/brunchtime/upload/chunk/s1'))
        return Response.json({ index: 0 });
      if (url === '/api/series/brunchtime/upload/finalize/s1') return finalizeResponse();
      if (url === '/api/shows/43/prerecorded') return Response.json({ id: 43 });
      throw new Error(`Unexpected API request: ${method} ${url}`);
    })
  );
});

afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

async function mount(path: string): Promise<Router> {
  const stub = (text: string) => ({ render: () => h('div', text) });
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/shows', component: stub('My Shows list') },
      { path: '/shows/:slug/book', component: BookSlotPage },
      { path: '/shows/:id(\\d+)', component: stub('Episode screen') },
      { path: '/shows/:slug', component: stub('Show page') },
    ],
  });
  const pinia = createPinia();
  app = createApp({ render: () => h(RouterView) });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = { id: 1, username: 'host', role: 'host' };
  await router.push(path);
  await router.isReady();
  app.mount(root);
  await settle();
  return router;
}

/** Let fetch promises and renders run. */
async function settle() {
  for (let i = 0; i < 5; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
}

function button(name: string): HTMLButtonElement {
  const found = [...root.querySelectorAll('button')].find(
    (b) => (b.getAttribute('aria-label') ?? b.textContent?.trim()) === name
  );
  if (!found) throw new Error(`No button "${name}"`);
  return found;
}

async function click(name: string) {
  button(name).click();
  await settle();
}

const pressed = (name: string) => button(name).getAttribute('aria-pressed') === 'true';
/** The Book button: "Book So 01.11. · 12:00" or "Start show now". */
const bookButton = () => root.querySelector('.book-button') as HTMLButtonElement;
const status = () => root.querySelector('.status')?.textContent?.trim();
const bookBody = () => requests.find((r) => r.url.endsWith('/episodes'))?.body;

function modeInput(value: 'live' | 'prerecorded'): HTMLInputElement {
  return root.querySelector(`input[name="book-mode"][value="${value}"]`) as HTMLInputElement;
}
async function chooseMode(value: 'live' | 'prerecorded') {
  modeInput(value).click();
  await settle();
}

const day = (date: string) => root.querySelector(`[data-date="${date}"]`) as HTMLElement;
async function pickDay(date: string) {
  day(date).click();
  await settle();
}
/** The Calendar's list of the picked day: "12:00–14:00 | Brunchtime · your pick". */
const dayRows = () =>
  [...root.querySelectorAll('.day-rows li')].map((r) =>
    [...r.children].map((c) => c.textContent?.trim()).join(' | ')
  );

async function spin(part: string, key: 'ArrowUp' | 'ArrowDown', times = 1) {
  const el = root.querySelector(`[role="spinbutton"][aria-label="${part}"]`) as HTMLElement;
  for (let i = 0; i < times; i++) {
    el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
    await nextTick();
  }
  await settle();
}

/** The bottom bar's Length, empty at first: + from empty is 30 min, 4× is 2 h. */
const lengthValue = () => root.querySelector('.length-box output')?.textContent?.trim();
async function pickLength(clicks = 4) {
  for (let i = 0; i < clicks; i++) button('Longer').click();
  await settle();
}

function pick(name: string) {
  const input = root.querySelector('input[type="file"]') as HTMLInputElement;
  Object.defineProperty(input, 'files', { value: [new File(['abc'], name)], configurable: true });
  input.dispatchEvent(new Event('change'));
}

async function uploadSet() {
  pick(setName);
  await vi.waitFor(() => expect(root.textContent).toContain('uploaded'));
  await nextTick();
}

async function openUpload(): Promise<Router> {
  const router = await mount('/shows');
  await openReplaceFile(router, 'brunchtime', {
    id: 43,
    date: '2026-11-08',
    start_time: '12:00',
    end_time: '14:00',
  });
  await settle();
  return router;
}

describe('Book Slot · Proposals', () => {
  it('opens on the proposals with the rhythm date picked, no length and no mode', async () => {
    await mount('/shows/brunchtime/book');
    const text = root.textContent ?? '';
    for (const part of ['Book an episode', 'Brunchtime', 'Every week · Sundays · 12:00–14:00']) {
      expect(text).toContain(part);
    }
    // No Show picker: Book Slot belongs to one Show.
    expect(root.querySelector('select')).toBeNull();
    expect(pressed('Proposals')).toBe(true);
    // Now first, then the proposals in date order, then More days.
    expect(
      [...root.querySelectorAll('.slot')].map(
        (c) => c.getAttribute('aria-label') ?? c.textContent?.trim()
      )
    ).toEqual([
      'Now · 22:13',
      'Mi 28.10. · 19:00 · Often on air',
      'So 01.11. · 12:00 · Rhythm',
      'So 08.11. · 15:00 · 12:00 taken',
      'So 15.11. · 12:00 · Rhythm',
      'More days',
    ]);
    expect(pressed('So 01.11. · 12:00 · Rhythm')).toBe(true);
    // No default length, also not the rhythm's 2 h: the host picks one.
    expect(lengthValue()).toBe('Pick');
    expect(button('Shorter').disabled).toBe(true);
    expect(button('Now · 22:13').textContent).not.toContain('until');
    // No default mode: Book waits for Live or Pre-recorded.
    expect(modeInput('live').checked).toBe(false);
    expect(modeInput('prerecorded').checked).toBe(false);
    expect(status()).toBe('Pick a length and Live or Pre-recorded.');
    expect(bookButton().textContent?.trim()).toBe('Book So 01.11. · 12:00');
    expect(bookButton().getAttribute('aria-disabled')).toBe('true');

    await pickLength(1);
    expect(lengthValue()).toBe('30 min');
    await pickLength(3);
    expect(lengthValue()).toBe('2 h');
    expect(button('Now · 22:13').textContent).toContain('until 00:13');
    expect(status()).toBe('Pick Live or Pre-recorded.');
    // A proposal sets only the start: the picked length stays.
    await click('So 08.11. · 15:00 · 12:00 taken');
    expect(lengthValue()).toBe('2 h');
  });

  it('marks the length and Live / Pre-recorded on a click of the grey Book', async () => {
    await mount('/shows/brunchtime/book');
    const alert = () => root.querySelector('.status.bad[role="alert"]')?.textContent?.trim();
    expect(root.querySelector('.has-error')).toBeNull();

    bookButton().click();
    await settle();
    expect(root.querySelector('.modes.has-error')).not.toBeNull();
    expect(root.querySelector('.length-box.has-error')).not.toBeNull();
    expect(alert()).toBe('Pick a length and Live or Pre-recorded.');
    expect(bookBody()).toBeUndefined();

    await chooseMode('live');
    expect(root.querySelector('.modes.has-error')).toBeNull();
    expect(alert()).toBe('Pick a length.');

    await pickLength();
    expect(root.querySelector('.has-error')).toBeNull();
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });

  it('books the picked proposal Live and opens the episode', async () => {
    const router = await mount('/shows/brunchtime/book');
    await click('Mi 28.10. · 19:00 · Often on air');
    expect(bookButton().textContent?.trim()).toBe('Book Mi 28.10. · 19:00');
    await chooseMode('live');
    expect(status()).toBe('Pick a length.');
    expect(bookButton().getAttribute('aria-disabled')).toBe('true');
    await pickLength();
    expect(status()).toBe('');
    expect(bookButton().getAttribute('aria-disabled')).toBe('false');

    bookButton().click();
    await settle();
    expect(router.currentRoute.value.fullPath).toBe('/shows/77');
    // The episode page asks to save it to the calendar (flow rev 113).
    expect(router.options.history.state).toMatchObject({ episodeBooked: 77 });
    expect(bookBody()).toEqual({
      date: '2026-10-28',
      start_time: '19:00',
      end_time: '21:00',
      mode: 'live',
    });
  });

  it('books Pre-recorded without the set', async () => {
    const router = await mount('/shows/brunchtime/book');
    await chooseMode('prerecorded');
    await pickLength();
    expect(root.textContent).not.toContain('Drop your set here');
    bookButton().click();
    await settle();
    expect(router.currentRoute.value.fullPath).toBe('/shows/77');
    expect(bookBody()).toEqual({
      date: '2026-11-01',
      start_time: '12:00',
      end_time: '14:00',
      mode: 'prerecorded',
    });
  });

  it('Now picks Live; Start show now books the current minute and opens the Soundcheck tab', async () => {
    const router = await mount('/shows/brunchtime/book');
    await click('Now · 22:13');
    expect(pressed('Now · 22:13')).toBe(true);
    expect(pressed('So 01.11. · 12:00 · Rhythm')).toBe(false);
    expect(modeInput('live').checked).toBe(true);
    expect(bookButton().textContent?.trim()).toBe('Start show now');
    expect(status()).toBe('Pick a length.');
    await pickLength();
    // Picking the length keeps Now.
    expect(pressed('Now · 22:13')).toBe(true);

    bookButton().click();
    await settle();
    expect(router.currentRoute.value.fullPath).toBe('/shows/77');
    expect(router.options.history.state).toMatchObject({ episodeSoundcheck: 77 });
    // Start show now goes on air: no calendar question.
    expect(router.options.history.state.episodeBooked).toBeUndefined();
    expect(bookBody()).toEqual({
      date: '2026-10-27',
      start_time: '22:13',
      end_time: '00:13',
      mode: 'live',
    });
  });

  it('Pre-recorded drops a picked Now; Now stays open and picks Live again', async () => {
    await mount('/shows/brunchtime/book');
    await click('Now · 22:13');
    await chooseMode('prerecorded');
    expect(button('Now · 22:13').disabled).toBe(false);
    expect(pressed('Now · 22:13')).toBe(false);
    // Back to the last picked time.
    expect(bookButton().textContent?.trim()).toBe('Book So 01.11. · 12:00');

    await click('Now · 22:13');
    expect(pressed('Now · 22:13')).toBe(true);
    expect(modeInput('live').checked).toBe(true);
  });

  it('without proposals shows only Now and More days, and books past midnight', async () => {
    await mount('/shows/stepper/book');
    expect(root.textContent).toContain('No fixed rhythm · pick any free time');
    expect(
      [...root.querySelectorAll('.slot')].map(
        (c) => c.getAttribute('aria-label') ?? c.textContent?.trim()
      )
    ).toEqual(['Now · 22:13', 'More days']);
    // No rhythm: today at the next full hour.
    expect(bookButton().textContent?.trim()).toBe('Book Di 27.10. · 23:00');
    await chooseMode('live');
    await pickLength();
    bookButton().click();
    await settle();
    expect(bookBody()).toEqual({
      date: '2026-10-27',
      start_time: '23:00',
      end_time: '01:00',
      mode: 'live',
    });
  });

  it('books over an idle show only after Book over it', async () => {
    booked = [{ date: '2026-10-27', start_time: '21:30', end_time: '23:30', take_over: true }];
    await mount('/shows/stepper/book');
    await click('Now · 22:13');
    await pickLength();
    expect(root.querySelector('[role="alert"]')).toBeNull();

    await click('Start show now');
    expect(bookBody()).toBeUndefined();
    expect(root.textContent).toContain(
      'The show booked 21:30–23:30 has not been on air for 10 min. Book over it? It will end at 22:13.'
    );
    await click('Cancel');
    expect(root.textContent).not.toContain('Book over it?');
    expect(bookBody()).toBeUndefined();

    await click('Start show now');
    await click('Book over it');
    expect(bookBody()).toEqual({
      date: '2026-10-27',
      start_time: '22:13',
      end_time: '00:13',
      mode: 'live',
      take_over: true,
    });
  });

  it('shows the server error and loads the taken times again', async () => {
    const router = await mount('/shows/brunchtime/book');
    expect(bookedLoads).toEqual({ '2026-10-01': 1, '2026-11-01': 1 });
    bookResponse = () =>
      Response.json(
        { error: 'This time overlaps an existing show "Other" on 2026-11-01' },
        { status: 409 }
      );
    await chooseMode('live');
    await pickLength();
    bookButton().click();
    await settle();
    expect(root.querySelector('[role="alert"]')?.textContent).toContain(
      'This time overlaps an existing show'
    );
    expect(bookedLoads['2026-11-01']).toBe(2);
    expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book');
  });

  it("sends another host back to the Show's read-only page", async () => {
    const router = await mount('/shows/other/book');
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/other'));
    expect(requests.some((r) => r.url === '/api/series/other/proposals')).toBe(false);
  });
});

describe('Book Slot · Calendar', () => {
  it('More days opens the month of the pick; past days cannot be picked', async () => {
    await mount('/shows/brunchtime/book');
    await click('More days');
    expect(pressed('Calendar')).toBe(true);
    expect(root.querySelector('.month-title')?.textContent).toBe('November 2026');
    expect(day('2026-11-01').getAttribute('aria-selected')).toBe('true');
    expect(day('2026-11-08').classList.contains('sug')).toBe(true);
    // Only a day with another show has a dot: a proposed day is not booked.
    expect(day('2026-11-08').querySelector('.bdot, .pdot')).toBeNull();
    expect(button('Next month').disabled).toBe(false);

    await click('Previous month');
    expect(root.querySelector('.month-title')?.textContent).toBe('October 2026');
    // Previous month stops at this month.
    expect(button('Previous month').disabled).toBe(true);
    expect(day('2026-10-27').getAttribute('aria-current')).toBe('date');
    expect(day('2026-10-26').getAttribute('aria-disabled')).toBe('true');
    await pickDay('2026-10-26');
    expect(bookButton().textContent?.trim()).toBe('Book So 01.11. · 12:00');
  });

  it('a proposed day takes its time; another day keeps the time', async () => {
    await mount('/shows/brunchtime/book');
    await click('Calendar');
    await pickDay('2026-11-08');
    expect(bookButton().textContent?.trim()).toBe('Book So 08.11. · 15:00');
    await pickDay('2026-11-04');
    expect(bookButton().textContent?.trim()).toBe('Book Mi 04.11. · 15:00');
    expect(root.querySelector('h2#day-title')?.textContent).toBe('Shows on Mi 04.11.');
  });

  it('moves with the arrow keys and picks with Enter', async () => {
    await mount('/shows/brunchtime/book');
    await click('Calendar');
    day('2026-11-01').focus();
    day('2026-11-01').dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true })
    );
    await settle();
    expect(document.activeElement).toBe(day('2026-11-02'));
    expect(day('2026-11-02').tabIndex).toBe(0);
    day('2026-11-02').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await settle();
    expect(bookButton().textContent?.trim()).toBe('Book Mo 02.11. · 12:00');
  });

  it('lists the shows of the picked day and marks a clash', async () => {
    booked = [
      { date: '2026-11-03', start_time: '23:00', end_time: '01:00', name: 'Night Shift' },
      { date: '2026-11-04', start_time: '11:00', end_time: '13:00', name: 'Morning Show' },
    ];
    await mount('/shows/brunchtime/book');
    // Proposals and Calendar share the length.
    await pickLength();
    await click('Calendar');
    expect(lengthValue()).toBe('2 h');
    expect(day('2026-11-04').querySelector('.bdot')).not.toBeNull();
    await pickDay('2026-11-04');
    await chooseMode('live');
    expect(dayRows()).toEqual([
      '23:00–01:00 | Night Shift · Started the day before',
      '11:00–13:00 | Morning Show',
      '12:00–14:00 | Brunchtime · Overlaps another show',
    ]);
    expect(root.querySelector('.day-rows li.bad')).not.toBeNull();
    expect(status()).toBe(
      'Another show has Mi 04.11. 11:00–13:00. Pick another time or make it shorter.'
    );
    expect(bookButton().getAttribute('aria-disabled')).toBe('true');

    await spin('Hour', 'ArrowUp');
    expect(dayRows().at(-1)).toBe('13:00–15:00 | Brunchtime · your pick');
    expect(root.querySelector('[role="alert"]')).toBeNull();
    expect(bookButton().getAttribute('aria-disabled')).toBe('false');
    expect(root.textContent).not.toContain('No other shows on this day.');
  });

  it('opens on Calendar with the free date from the Show page (?date=)', async () => {
    await mount('/shows/brunchtime/book?date=2026-11-04');
    expect(pressed('Calendar')).toBe(true);
    expect(day('2026-11-04').getAttribute('aria-selected')).toBe('true');
    // Not a proposed day: the rhythm time. No length yet: only the start.
    expect(bookButton().textContent?.trim()).toBe('Book Mi 04.11. · 12:00');
    expect(dayRows()).toEqual(['12:00 | Brunchtime · your pick']);
    expect(root.textContent).toContain('No other shows on this day.');
    await pickLength();
    expect(dayRows()).toEqual(['12:00–14:00 | Brunchtime · your pick']);
  });

  it('loads the booked times of a month it shows', async () => {
    await mount('/shows/brunchtime/book');
    await click('Calendar');
    await click('Next month');
    expect(bookedLoads['2026-12-01']).toBe(1);
    expect(requests.some((r) => r.url === '/api/booked-times?from=2026-12-01&to=2026-12-31')).toBe(
      true
    );
  });
});

describe('Book Slot · Upload your set', () => {
  it('replaces the file of a booked episode without booking again', async () => {
    const router = await openUpload();
    expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book?mode=prerecorded');
    expect(root.querySelector('.eyebrow')?.textContent).toBe('Upload your set');
    expect(root.textContent).toContain('So 08.11. · 12:00–14:00 · Pre-recorded');
    expect(button('Save file').disabled).toBe(true);
    // The day and time stay: no pickers.
    expect(root.querySelector('.cards')).toBeNull();

    await uploadSet();
    expect(root.textContent).toContain('set.mp3 · 1:58:40 · uploaded');
    await click('Save file');
    expect(router.currentRoute.value.fullPath).toBe('/shows/43');
    expect(requests.find((r) => r.url === '/api/shows/43/prerecorded')?.body).toEqual({
      upload_id: 's1',
    });
    expect(requests.some((r) => r.url.endsWith('/episodes'))).toBe(false);
    expect(requests.some((r) => r.url.endsWith('/proposals'))).toBe(false);
  });

  it('shows an upload error and keeps Save file off', async () => {
    finalizeResponse = () =>
      Response.json({ error: 'This file is not a readable MP3 or WAV' }, { status: 400 });
    await openUpload();

    pick('set.flac');
    await settle();
    expect(root.textContent).toContain('Upload an MP3 or WAV file');
    expect(requests.some((r) => r.url.includes('/upload/'))).toBe(false);

    pick('set.mp3');
    await vi.waitFor(() =>
      expect(root.textContent).toContain('This file is not a readable MP3 or WAV')
    );
    expect(root.textContent).not.toContain('uploaded');
    expect(button('Save file').disabled).toBe(true);
  });

  it('?mode=prerecorded without an episode is Book Slot with Pre-recorded picked', async () => {
    await mount('/shows/brunchtime/book?mode=prerecorded');
    expect(root.querySelector('.eyebrow')?.textContent).toBe('Book an episode');
    expect(modeInput('prerecorded').checked).toBe(true);
    // Live is always possible: Now stays open.
    expect(button('Now · 22:13').disabled).toBe(false);
  });
});

describe('Book Slot time math', () => {
  it('reads the Berlin clock in summer and winter time', () => {
    expect(berlinNow(new Date('2026-10-27T21:13:00Z'))).toEqual({
      date: '2026-10-27',
      minute: 1333,
    });
    expect(berlinNow(new Date('2026-07-01T22:30:00Z'))).toEqual({ date: '2026-07-02', minute: 30 });
  });

  it('puts an end at or before the start on the next day', () => {
    expect(lengthBetween(23 * 60, 60)).toBe(120);
    expect(lengthBetween(20 * 60, 22 * 60)).toBe(120);
    expect(lengthBetween(20 * 60, 20 * 60)).toBe(1440);
    expect(hhmm(22 * 60 + 13 + 120)).toBe('00:13');
    expect(parseHhmm('8:00')).toBeNull();
    expect(parseHhmm('24:00')).toBeNull();
    expect(addDays('2026-12-31', 1)).toBe('2027-01-01');
  });

  it('starts at the next full hour, after 23:00 on the next day', () => {
    expect(nextFullHour({ date: '2026-10-27', minute: 1333 })).toEqual({
      date: '2026-10-27',
      minute: 1380,
    });
    expect(nextFullHour({ date: '2026-10-27', minute: 1390 })).toEqual({
      date: '2026-10-28',
      minute: 0,
    });
  });

  it('finds clashes across midnight, like the backend', () => {
    const taken = bookedWindows([
      { date: '2026-10-31', start_time: '23:00', end_time: '01:00' },
      { date: '2026-11-02', start_time: '20:00', end_time: null },
    ]);
    expect(clash(taken, windowOf('2026-11-01', 30, 60))).toBeDefined();
    expect(clash(taken, windowOf('2026-11-01', 60, 60))).toBeUndefined();
    // A show without an end clashes at its start only.
    expect(clash(taken, windowOf('2026-11-02', 19 * 60, 60))).toBeUndefined();
    expect(clash(taken, windowOf('2026-11-02', 19 * 60, 61))).toBeDefined();
  });

  it('names the problem as the overview does', () => {
    const now = windowOf('2026-10-27', 1333, 0)[0];
    const at = (start: number, length: number, startsNow = false) =>
      problemOf(windowOf('2026-10-27', start, length), now, startsNow, [], episodeDay);
    expect(at(1380, 120)).toBeNull();
    expect(at(1333, 120, true)).toBeNull();
    expect(at(1320, 120)).toBe('This time is over. Pick a later one.');
    expect(at(1380, 10)).toBe('The end must be at least 15 minutes after the start.');
    expect(at(1380, 721)).toBe('A show can be 12 h at most.');
    expect(lengthText(90)).toBe('1½ h');
    expect(lengthText(135)).toBe('2 h 15 min');
  });

  it('writes dates and set lengths as the flow does', () => {
    expect(slotDate('2026-10-25')).toBe('So 25.10.2026');
    expect(setLength(7120)).toBe('1:58:40');
    expect(setLength(3520)).toBe('58:40');
  });
});

describe('flow', () => {
  it('Book Slot matches the flow', async () => {
    await mount('/shows/brunchtime/book');
    await expectFlow('book-slot', root);
  });

  it('Book Slot · Calendar matches the flow', async () => {
    await mount('/shows/brunchtime/book');
    await click('Calendar');
    await chooseMode('prerecorded');
    // The flow's example has 2 h picked.
    await pickLength();
    await expectFlow('book-calendar', root);
  });

  it('Book Slot · Now matches the flow', async () => {
    await mount('/shows/brunchtime/book');
    await click('Now · 22:13');
    await expectFlow('book-now', root);
  });

  it('Upload your set matches the flow', async () => {
    setName = 'brunchtime-0111.mp3';
    await openUpload();
    await uploadSet();
    await expectFlow('upload', root);
  });
});
