import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App } from 'vue';
import { createPinia, setActivePinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router';
import { useAuthStore } from '../stores/auth';
import { useFlash } from '../composables/useFlash';
import appRouter from '../router';
import { episodeDay } from '../episodeRow';
import ShowCreatePage from '../pages/ShowCreatePage.vue';
import ShowSeriesPage from '../pages/ShowSeriesPage.vue';
import {
  countdown,
  countdownParts,
  episodeHostsText,
  hostsLine,
  initials,
  nextStep,
  rhythmText,
  scheduleItems,
  splitEpisodes,
  timeLeft,
} from '../components/show-page/showPage';
import type { SeriesDetail, SeriesSlot, ShowOverviewItem, User } from '../api';
import { expectFlow } from '../flow/expectFlow';
import { stubImages } from './cropFakes';

// The wizard has its own tests; here it only has to be the admin page.
vi.mock('../pages/ShowWizard.vue', () => ({
  __esModule: true,
  default: { render: () => h('div', 'Show wizard') },
}));

type Episode = SeriesDetail['episodes'][number];

function episode(
  id: number,
  date: string,
  mode_label: string,
  status: Episode['status'],
  status_label: string,
  extra: Partial<Episode> = {}
): Episode {
  return {
    id,
    title: `Brunchtime #${id}`,
    date,
    start_time: '12:00',
    end_time: '14:00',
    mode: mode_label === 'Live' ? 'live' : 'prerecorded',
    mode_label,
    status,
    status_label,
    has_file: mode_label !== 'Live',
    soundcloud: null,
    ...extra,
  };
}

/** lena's Show, with the design's example dates. Newest first, as the API sends them. */
const BRUNCHTIME: SeriesDetail = {
  id: 3,
  slug: 'brunchtime',
  name: 'Brunchtime',
  cover_url: null,
  rhythm: { repeat_rule: 'weekly', weekday: 7, start_time: '12:00', end_time: '14:00' },
  rhythm_line: 'Sundays · 12:00–14:00',
  instagram_handles: ['brunchtime'],
  can_edit: true,
  hosts: [{ user_id: 1, username: 'lena', role: 'owner' }],
  episodes: [
    episode(43, '2026-11-08', 'Pre-recorded', 'upcoming', 'Upcoming'),
    episode(42, '2026-10-25', 'Live', 'upcoming', 'Upcoming'),
    episode(41, '2026-10-18', 'Live', 'finished', 'Finished'),
    episode(40, '2026-10-11', 'Pre-recorded', 'finished', 'Finished', { soundcloud: 'public' }),
  ],
};

/** jonas's Show: lena may view it, not manage it. */
const NIGHT: SeriesDetail = {
  ...BRUNCHTIME,
  id: 4,
  slug: 'night-shift',
  name: 'Night Shift',
  instagram_handles: [],
  rhythm: { repeat_rule: 'biweekly', weekday: 2, start_time: '20:00', end_time: '22:00' },
  rhythm_line: 'Every other Tuesday · 20:00–22:00',
  can_edit: false,
  hosts: [{ user_id: 7, username: 'jonas', role: 'owner' }],
  episodes: [
    episode(44, '2026-10-27', 'Live', 'upcoming', 'Upcoming', {
      title: 'Night Shift',
      start_time: '20:00',
      end_time: '22:00',
    }),
    episode(39, '2026-10-13', 'Live', 'finished', 'Finished', {
      title: 'Night Shift',
      start_time: '20:00',
      end_time: '22:00',
      soundcloud: 'private',
    }),
  ],
};

const slot = (date: string): SeriesSlot => ({ date, start_time: '12:00', end_time: '14:00' });

/** Fr 23.10., 09:00 in Berlin: So 25.10. 12:00 (CET) is 2 days 4 h away. */
const FRIDAY = '2026-10-23T07:00:00Z';
/** So 25.10., 12:30 in Berlin: episode 42 is on air. */
const ON_AIR = '2026-10-25T11:30:00Z';

let app: App | undefined;
let root: HTMLDivElement;
let posted: FormData | undefined;
let requests: string[];
let brunchtime: SeriesDetail;
let night: SeriesDetail;
let slots: SeriesSlot[];
let slotsFail: boolean;
let streamActive: boolean;
let overview: ShowOverviewItem[];
/** POST /api/series/brunchtime/hosts bodies; the request fails while hostAddFails. */
let hostPosts: unknown[];
let hostAddFails: boolean;
/** GET /api/hosts?admins=true: every host and admin account. */
let accounts: typeof ACCOUNTS;

const JONAS_PHOTO = '/api/img?k=users%2F7%2Fphoto&w=160 160w';
/** Every host account: whom Add host offers. jonas has a photo, mira none. */
const ACCOUNTS = [
  { id: 7, username: 'jonas', photo_srcset: JONAS_PHOTO },
  { id: 1, username: 'lena' },
  { id: 9, username: 'mira' },
];

function airing(id: number, title: string, host: string): ShowOverviewItem {
  return {
    id,
    title,
    date: '2026-10-25',
    start_time: '12:00',
    end_time: '14:00',
    status: 'scheduled',
    show_type: 'external',
    host_username: host,
    host_has_logged_in: true,
    artists: [],
  };
}

beforeEach(() => {
  posted = undefined;
  requests = [];
  brunchtime = JSON.parse(JSON.stringify(BRUNCHTIME));
  night = JSON.parse(JSON.stringify(NIGHT));
  slots = [slot('2026-11-01'), slot('2026-11-15')];
  slotsFail = false;
  streamActive = false;
  overview = [airing(42, 'Brunchtime #42', 'lena')];
  hostPosts = [];
  hostAddFails = false;
  accounts = [...ACCOUNTS];
  root = document.createElement('div');
  document.body.appendChild(root);
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date(FRIDAY));
  // jsdom has no object URLs and loads no images: a picked cover is square.
  URL.createObjectURL = (blob: Blob) => `blob:${(blob as File).name}`;
  URL.revokeObjectURL = () => {};
  stubImages();
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      requests.push(url);
      if (url === '/api/series' && options?.method === 'POST') {
        posted = options.body as FormData;
        return Response.json({ ...BRUNCHTIME, episodes: undefined }, { status: 201 });
      }
      if (url === '/api/series/brunchtime' && options?.method === 'PUT') {
        posted = options.body as FormData;
        brunchtime = { ...brunchtime, name: String(posted.get('name')) };
        return Response.json(brunchtime);
      }
      if (url === '/api/series/brunchtime' && options?.method === 'DELETE') {
        return new Response(null, { status: 204 });
      }
      if (url === '/api/hosts?admins=true') return Response.json(accounts);
      if (url === '/api/series/brunchtime/hosts' && options?.method === 'POST') {
        hostPosts.push(JSON.parse(String(options.body)));
        return hostAddFails
          ? Response.json({ error: 'boom' }, { status: 500 })
          : Response.json(brunchtime.hosts);
      }
      switch (url) {
        case '/api/series/brunchtime':
          return Response.json(brunchtime);
        case '/api/series/night-shift':
          return Response.json(night);
        case '/api/series/brunchtime/slots':
          return slotsFail
            ? Response.json({ error: 'boom' }, { status: 500 })
            : Response.json({ slots });
        case '/api/series/no-such-show':
          return Response.json({ error: 'Show not found' }, { status: 404 });
        case '/api/stream/status':
          return Response.json({ active: streamActive, recording: false });
        case '/api/shows-overview':
          return Response.json({ shows: overview });
        default:
          throw new Error(`Unexpected API request: ${url}`);
      }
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

async function mount(
  role: User['role'],
  path: string,
  username = role === 'host' ? 'lena' : 'operator',
  id = 1
): Promise<Router> {
  const stub = (text: string) => ({ render: () => h('div', text) });
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/dashboard', component: stub('Dashboard screen') },
      { path: '/shows', component: stub('My Shows list') },
      { path: '/shows/new', component: ShowCreatePage },
      { path: '/shows/:slug', component: ShowSeriesPage },
      { path: '/shows/:slug/book', component: stub('Book Slot screen') },
      { path: '/shows/:id(\\d+)', component: stub('Episode screen') },
      { path: '/stream/on-air', component: stub('On Air screen') },
    ],
  });
  const pinia = createPinia();
  app = createApp({ render: () => h(RouterView) });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = { id, username, role };
  await router.push(path);
  await router.isReady();
  app.mount(root);
  await vi.waitFor(() => expect(root.textContent?.trim()).not.toBe(''));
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

/** Pick a square cover in "Show cover · drop an image". */
async function addCover() {
  const file = root.querySelector<HTMLInputElement>('input[type=file]')!;
  Object.defineProperty(file, 'files', {
    configurable: true,
    value: [new File(['image'], 'cover.png', { type: 'image/png' })],
  });
  file.dispatchEvent(new Event('change'));
  await settle();
}

function input(selector: string, value: string) {
  const el = root.querySelector(selector) as HTMLInputElement;
  el.value = value;
  el.dispatchEvent(new Event('input'));
}

/** A button by its accessible name: aria-label, else its text. */
function pick(name: string): HTMLButtonElement {
  const found = [...root.querySelectorAll('button')].find(
    (b) => (b.getAttribute('aria-label') ?? b.textContent?.trim()) === name
  );
  if (!found) throw new Error(`No button "${name}"`);
  return found;
}

/** A Start or Length spinner part ("Hour", "Minutes", "AM or PM", "Length"). */
const spin = (label: string) =>
  root.querySelector(`[role="spinbutton"][aria-label="${label}"]`) as HTMLElement;
const spinText = (label: string) => spin(label).querySelector('.value')?.textContent?.trim();
/** Click a spinner part's arrow `times` times, letting Vue re-render between clicks. */
async function arrow(label: string, dir: 'up' | 'down', times = 1) {
  for (let i = 0; i < times; i++) {
    const [up, down] = spin(label).querySelectorAll('button');
    (dir === 'up' ? up : down).click();
    await nextTick();
  }
}

const pressed = (group: string) =>
  [...root.querySelectorAll(`[aria-label="${group}"] [aria-pressed="true"]`)].map(
    (b) => b.getAttribute('aria-label') ?? b.textContent?.trim()
  );

function button(text: string): HTMLButtonElement {
  const found = [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === text);
  if (!found) throw new Error(`No button "${text}"`);
  return found;
}

const buttons = () => [...root.querySelectorAll('button')].map((b) => b.textContent?.trim());

/** Flip the episode card's Upcoming / Past switch. */
async function showList(name: 'Upcoming' | 'Past') {
  button(name).click();
  await settle();
}

/** The hosts' chips in the Hosts field. */
const hostChips = () =>
  [...root.querySelectorAll('.hosts-field .chip-name')].map((c) => c.textContent?.trim());
/** The Hosts search field (a combobox). */
const combo = () => root.querySelector('[role="combobox"]') as HTMLInputElement;
/** Focus the search: the host accounts open below it. */
async function openHosts() {
  combo().focus();
  await nextTick();
}
async function search(text: string) {
  combo().value = text;
  combo().dispatchEvent(new Event('input'));
  await nextTick();
}
async function key(name: string) {
  combo().dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true }));
  await nextTick();
}
const options = () => [...root.querySelectorAll('[role="option"]')];
const choices = () => options().map((o) => o.textContent?.trim());
function option(name: string): HTMLElement {
  const found = options().find((o) => o.textContent?.trim() === name);
  if (!found) throw new Error(`No host "${name}" in the list`);
  return found as HTMLElement;
}

/** A row's parts as the flow check reads them: "So 25.10. · 12:00–14:00 · Live · Brunchtime | Upcoming". */
const rowParts = (row: Element | null) =>
  [...(row?.children ?? [])]
    .map((c) => (c.textContent ?? '').replace(/\s+/g, ' ').trim())
    .filter(Boolean)
    .join(' | ');

/** Rows of an episodes card: text, link and the chevron (mine) or eye (read-only). */
const rows = (kind: 'upcoming' | 'past') =>
  [...root.querySelectorAll(`.${kind}-episodes > li`)].map((li) => ({
    text: rowParts(li.querySelector('.board-row')),
    href: li.querySelector('a')?.getAttribute('href') ?? null,
  }));

/** Each row's cover image, or null for the placeholder. */
const covers = (kind: 'upcoming' | 'past') =>
  [...root.querySelectorAll(`.${kind}-episodes > li`)].map(
    (li) => li.querySelector('.row-cover img')?.getAttribute('src') ?? null
  );

describe('show routes', () => {
  it('keeps /shows/new and numbers out of the slug route', () => {
    expect(appRouter.resolve('/shows/new').name).toBe('show-create');
    expect(appRouter.resolve('/shows/123').name).toBe('show-detail');
    expect(appRouter.resolve('/shows/brunchtime').name).toBe('show-series');
    expect(appRouter.resolve('/shows/show-2024').name).toBe('show-series');
  });

  it.each(['/playlists/week', '/schedule'])(
    'opens the Timetable at /timetable; the old link %s goes there too',
    async (old) => {
      setActivePinia(createPinia());
      const auth = useAuthStore();
      auth.initialized = true;
      auth.user = { id: 1, username: 'lena', role: 'host' };
      await appRouter.push(old);
      expect(appRouter.currentRoute.value.fullPath).toBe('/timetable');
      expect(appRouter.currentRoute.value.name).toBe('schedule');
    }
  );
});

describe('episode rows', () => {
  it('write the day as the flow does', () => {
    expect(episodeDay('2026-10-25')).toBe('So 25.10.');
    expect(episodeDay('2026-11-16')).toBe('Mo 16.11.');
  });
});

describe('New Show', () => {
  it('is the host screen at /shows/new for hosts and admins; guests keep the wizard', async () => {
    await mount('guest', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Show wizard'));
    app?.unmount();

    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('New Show'));
    const text = root.textContent ?? '';
    for (const part of [
      '< Shows',
      'A show is your series. You book its episodes after this.',
      'Show cover · drop an image',
      'Name',
      'Rhythm',
      'No fixed rhythm',
      'Every week',
      'Every 2 weeks',
      'Every 4 weeks',
      'You can change all of this later. Each episode can also get its own day and time when you book it.',
      'Pick first date',
    ]) {
      expect(text).toContain(part);
    }
    expect(text).not.toContain('Show wizard');
    app?.unmount();

    await mount('admin', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
  });

  it('starts on No fixed rhythm; a rhythm opens Day, Start and Length at Sunday 12:00 PM · 2 h', async () => {
    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    const tiles = [...root.querySelectorAll('[aria-label="Repeats"] button')];
    expect(tiles.map((b) => b.textContent?.trim())).toEqual([
      'No fixed rhythm',
      'Every 4 weeks',
      'Every 2 weeks',
      'Every week',
    ]);
    expect(pressed('Repeats')).toEqual(['No fixed rhythm']);
    expect(root.querySelector('[role="spinbutton"]')).toBeNull();

    pick('Every week').click();
    await nextTick();
    expect(pressed('Day')).toEqual(['Sunday']);
    // Only the picked day shows its full name.
    expect(pick('Sunday').textContent?.trim()).toBe('Sunday');
    expect(pick('Monday').textContent?.trim()).toBe('Mo');
    expect(['Hour', 'Minutes', 'AM or PM', 'Length'].map(spinText)).toEqual([
      '12',
      '00',
      'PM',
      '2 h',
    ]);
  });

  it('creates the series and opens Book Slot', async () => {
    const router = await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    expect(button('Pick first date').getAttribute('aria-disabled')).toBe('true');

    input('.form-input input', 'Brunchtime');
    await nextTick();
    // No Show without a cover.
    expect(button('Pick first date').getAttribute('aria-disabled')).toBe('true');
    await addCover();
    expect(button('Pick first date').getAttribute('aria-disabled')).toBe('false');
    // A Show has no description (flow rev 57).
    expect(root.querySelector('textarea')).toBeNull();
    pick('Every week').click();
    await nextTick();
    // A rhythm shows its parts Day and Time (flow rev 58).
    expect([...root.querySelectorAll('h2')].map((h) => h.textContent)).toEqual([
      'Rhythm',
      'Day',
      'Time',
    ]);
    button('Pick first date').click();

    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book')
    );
    const { cover, ...fields } = Object.fromEntries(posted!.entries());
    expect(fields).toEqual({
      name: 'Brunchtime',
      repeat_rule: 'weekly',
      weekday: '7',
      start_time: '12:00',
      end_time: '14:00',
    });
    expect((cover as File).name).toBe('cover.png');
  });

  it('marks the missing cover and name on a click of the grey button', async () => {
    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    const alerts = () => [...root.querySelectorAll('[role="alert"]')].map((a) => a.textContent);
    expect(alerts()).toEqual([]);

    button('Pick first date').click();
    await nextTick();
    expect(alerts()).toEqual(['Add a cover image', 'Add a name']);
    expect(root.querySelector('.cover-drop.has-error')).not.toBeNull();
    expect(root.querySelector('.form-input.has-error')).not.toBeNull();
    expect(posted).toBeUndefined();

    // Each mark goes once its field is filled in.
    input('.form-input input', 'Brunchtime');
    await nextTick();
    expect(alerts()).toEqual(['Add a cover image']);
    await addCover();
    expect(alerts()).toEqual([]);
    expect(button('Pick first date').getAttribute('aria-disabled')).toBe('false');
  });

  it('sends Every 4 weeks with the picked day, start and length', async () => {
    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    input('.form-input input', 'Night Shift');
    pick('Every 4 weeks').click();
    await nextTick();
    pick('Friday').click();
    await arrow('Hour', 'up', 8);
    await arrow('Minutes', 'up', 2);
    await arrow('Length', 'down');
    expect(['Hour', 'Minutes', 'AM or PM', 'Length'].map(spinText)).toEqual([
      '08',
      '30',
      'PM',
      '90 min',
    ]);
    // The arrow keys work on a focused part too.
    spin('Length').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp' }));
    await nextTick();
    expect(spinText('Length')).toBe('2 h');
    await addCover();
    button('Pick first date').click();

    await vi.waitFor(() => expect(posted).toBeDefined());
    expect(Object.fromEntries(posted!.entries())).toMatchObject({
      repeat_rule: 'fourweekly',
      weekday: '5',
      start_time: '20:30',
      end_time: '22:30',
    });
  });

  it('turns the minutes in quarters and AM/PM by 12 h', async () => {
    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    pick('Every week').click();
    await nextTick();
    await arrow('Minutes', 'down');
    expect(spinText('Minutes')).toBe('45');
    expect(spinText('Hour')).toBe('12');
    await arrow('AM or PM', 'up');
    expect(['Hour', 'Minutes', 'AM or PM'].map(spinText)).toEqual(['12', '45', 'AM']);
    // 12 AM down one hour is 11 PM.
    await arrow('Hour', 'down');
    expect(['Hour', 'AM or PM'].map(spinText)).toEqual(['11', 'PM']);
  });

  it('counts every arrow click, also several before Vue re-renders', async () => {
    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    pick('Every week').click();
    await nextTick();
    const up = (label: string) => spin(label).querySelector('button')!;
    for (let i = 0; i < 3; i++) up('Hour').click();
    up('Minutes').click();
    up('Length').click();
    await nextTick();
    expect(['Hour', 'Minutes', 'AM or PM', 'Length'].map(spinText)).toEqual([
      '03',
      '15',
      'PM',
      '3 h',
    ]);
  });

  it('creates a show with no fixed rhythm, without day and time', async () => {
    const router = await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    input('.form-input input', 'Most Silent Stepper');
    await nextTick();
    expect([...root.querySelectorAll('h2')].map((h) => h.textContent)).toEqual(['Rhythm']);
    await addCover();
    button('Pick first date').click();

    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book')
    );
    expect(Object.fromEntries(posted!.entries())).toMatchObject({
      name: 'Most Silent Stepper',
      repeat_rule: 'none',
    });
    expect([...posted!.keys()].sort()).toEqual(['cover', 'name', 'repeat_rule']);
  });

  it('takes a rhythm past midnight; Length goes from 30 min to 8 h', async () => {
    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    input('.form-input input', 'Brunchtime');
    pick('Every week').click();
    await nextTick();
    await arrow('Hour', 'up', 11);
    expect(['Hour', 'AM or PM'].map(spinText)).toEqual(['11', 'PM']);

    await arrow('Length', 'down', 10);
    expect(spinText('Length')).toBe('30 min');
    expect(spin('Length').querySelectorAll('button')[1].disabled).toBe(true);
    await arrow('Length', 'up', 10);
    expect(spinText('Length')).toBe('8 h');
    expect(spin('Length').querySelectorAll('button')[0].disabled).toBe(true);
    await addCover();
    button('Pick first date').click();

    await vi.waitFor(() => expect(posted).toBeDefined());
    expect(Object.fromEntries(posted!.entries())).toMatchObject({
      start_time: '23:00',
      end_time: '07:00',
    });
  });

  it('shows the hosts as chips; the search lists the others with photo and name', async () => {
    const confirm = vi.spyOn(window, 'confirm');
    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(hostChips()).toEqual(['lena']));
    // Hosts sits right below Name, as a field of its own.
    const labels = [...root.querySelectorAll('.label')].map((l) => l.textContent?.trim());
    expect(labels.slice(0, 2)).toEqual(['Name', 'Hosts']);
    expect(root.querySelector('.chip .host-avatar')?.getAttribute('data-initial')).toBe('L');
    expect(root.querySelector('[aria-label="Remove lena"]')).toBeNull();
    expect(combo().getAttribute('aria-expanded')).toBe('false');

    await openHosts();
    expect(combo().getAttribute('aria-expanded')).toBe('true');
    expect(choices()).toEqual(['jonas', 'mira']);
    const [jonas, mira] = root.querySelectorAll('[role="option"] .host-avatar');
    expect(jonas.getAttribute('srcset')).toBe(JONAS_PHOTO);
    expect(mira.getAttribute('data-initial')).toBe('M');

    option('jonas').click();
    await settle();
    expect(hostChips()).toEqual(['lena', 'jonas']);
    // The list stays open for the next host.
    expect(choices()).toEqual(['mira']);
    option('mira').click();
    await settle();
    expect(choices()).toEqual([]);
    expect(root.querySelector('.options')?.textContent?.trim()).toBe('No other hosts');
    pick('Remove mira').click();
    await settle();
    expect(hostChips()).toEqual(['lena', 'jonas']);
    // Not saved yet: nothing to confirm, nothing sent.
    expect(confirm).not.toHaveBeenCalled();
    expect(hostPosts).toEqual([]);
  });

  it('filters the hosts while typing: start, then inside, then letters in order', async () => {
    await mount('host', '/shows/new');
    await openHosts();
    await search('MI');
    expect(choices()).toEqual(['mira']);
    await search('o');
    expect(choices()).toEqual(['jonas']);
    await search('jns');
    expect(choices()).toEqual(['jonas']);
    await search('a');
    expect(choices()).toEqual(['jonas', 'mira']);
    await search('xyz');
    expect(choices()).toEqual([]);
    expect(root.querySelector('.options')?.textContent?.trim()).toBe('No matching hosts');
  });

  it('works with the keyboard: arrows, Enter adds, Escape closes', async () => {
    await mount('host', '/shows/new');
    await openHosts();
    const active = () => root.querySelector('[role="option"][aria-selected="true"]')?.textContent;
    expect(active()?.trim()).toBe('jonas');
    await key('ArrowDown');
    expect(active()?.trim()).toBe('mira');
    expect(combo().getAttribute('aria-activedescendant')).toBe(options()[1].id);
    await key('ArrowDown');
    expect(active()?.trim()).toBe('jonas');
    await key('ArrowUp');
    await key('Enter');
    await settle();
    expect(hostChips()).toEqual(['lena', 'mira']);
    expect(combo().value).toBe('');
    await key('Escape');
    expect(choices()).toEqual([]);
    expect(combo().getAttribute('aria-expanded')).toBe('false');
    await key('ArrowDown');
    expect(choices()).toEqual(['jonas']);
  });

  it('adds the picked co-hosts right after creating the show', async () => {
    const router = await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    input('.form-input input', 'Brunchtime');
    await openHosts();
    option('jonas').click();
    await settle();
    await addCover();
    button('Pick first date').click();

    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book')
    );
    expect(hostPosts).toEqual([{ user_id: 7 }]);
    expect(requests.indexOf('/api/series')).toBeLessThan(
      requests.indexOf('/api/series/brunchtime/hosts')
    );
    // Instagram is on the episode's Instagram tab; the server adds the hosts' handles.
    expect(posted!.has('instagram_handles')).toBe(false);
  });

  it('still opens Book Slot when a co-host cannot be added, and says so', async () => {
    hostAddFails = true;
    const flash = useFlash();
    const router = await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('Pick first date'));
    input('.form-input input', 'Brunchtime');
    await openHosts();
    option('jonas').click();
    await settle();
    await addCover();
    button('Pick first date').click();

    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book')
    );
    expect(flash.messages.value.map((m) => [m.type, m.message])).toContainEqual([
      'error',
      'Could not add jonas as co-host. Add them on the Show page.',
    ]);
  });
});

describe('Show page helpers', () => {
  it('split upcoming (soonest first) from past (newest first) episodes', () => {
    const { upcoming, past } = splitEpisodes(BRUNCHTIME.episodes);
    expect(upcoming.map((e) => e.id)).toEqual([42, 43]);
    expect(past.map((e) => e.id)).toEqual([41, 40]);
  });

  it('count down as the design writes it', () => {
    const min = 60_000;
    expect(timeLeft((2 * 24 * 60 + 4 * 60) * min)).toBe('2 days 4 h');
    expect(timeLeft(24 * 60 * min)).toBe('1 day');
    expect(timeLeft((5 * 60 + 20) * min)).toBe('5 h 20 min');
    expect(timeLeft(3 * 60 * min)).toBe('3 h');
    expect(timeLeft(12 * min - 5000)).toBe('12 min');
    expect(timeLeft(10_000)).toBe('1 min');

    const next = BRUNCHTIME.episodes[1];
    expect(countdown(next, Date.parse(FRIDAY))).toBe('Starts in 2 days 4 h');
    expect(countdown(next, Date.parse(ON_AIR))).toBe('On air now · until 14:00');
    expect(countdown({ ...next, start_time: null }, Date.parse(FRIDAY))).toBe('');
  });

  it("give the flow's next step for live and pre-recorded episodes", () => {
    const [prerecorded, live] = BRUNCHTIME.episodes;
    const friday = Date.parse(FRIDAY);
    expect(nextStep(live, friday)).toBe('Test your audio in the Studio before air time.');
    expect(nextStep(prerecorded, friday)).toBe('Nothing to do. The set plays at air time.');
    expect(nextStep({ ...prerecorded, has_file: false }, friday)).toBe(
      'Upload your set before air time. Without a file nothing plays.'
    );
    expect(nextStep(live, Date.parse(ON_AIR))).toBe('The Studio is open.');
  });

  it('put episodes and free slots in one schedule, soonest first', () => {
    const { upcoming } = splitEpisodes(BRUNCHTIME.episodes);
    const items = scheduleItems(upcoming, [slot('2026-11-15'), slot('2026-11-01')]);
    expect(items.map((i) => `${i.kind} ${i.date}`)).toEqual([
      'episode 2026-10-25',
      'free 2026-11-01',
      'episode 2026-11-08',
      'free 2026-11-15',
    ]);
    expect(scheduleItems([], [])).toEqual([]);
  });

  it('split the countdown for the Schedule card', () => {
    const next = BRUNCHTIME.episodes[1];
    expect(countdownParts(next, Date.parse(FRIDAY))).toEqual({
      label: 'Starts in',
      value: '2 days 4 h',
    });
    expect(countdownParts(next, Date.parse(ON_AIR))).toEqual({
      label: 'On air now',
      value: 'until 14:00',
    });
    expect(countdownParts({ ...next, start_time: null }, Date.parse(FRIDAY))).toBeNull();
  });

  it('take the initials of a Show without a cover', () => {
    expect(initials('Antons Test Show')).toBe('AT');
    expect(initials('brunchtime')).toBe('B');
    expect(initials('  ')).toBe('');
  });

  it('write the rhythm and the hosts', () => {
    expect(rhythmText(BRUNCHTIME)).toBe('Every week · Sundays · 12:00–14:00');
    expect(rhythmText(NIGHT)).toBe('Every other Tuesday · 20:00–22:00');
    expect(rhythmText({ rhythm: null, rhythm_line: null })).toBe('No fixed rhythm');
    const lena = { user_id: 1, username: 'lena', role: 'owner' } as const;
    const jonas = { user_id: 7, username: 'jonas', role: 'cohost' } as const;
    const mira = { user_id: 9, username: 'mira', role: 'episode' } as const;
    expect(hostsLine([lena])).toBe('Host: lena');
    expect(hostsLine([lena, jonas])).toBe('Hosts: lena, jonas');
    expect(hostsLine(undefined)).toBe('');
    expect(episodeHostsText([lena, jonas, mira])).toBe('lena, jonas · mira');
    expect(episodeHostsText([lena, mira])).toBe('lena · mira');
  });
});

/** The Schedule card's tiles as the flow check reads them: "So 25.10. · Next". */
const tiles = () =>
  [...root.querySelectorAll('.schedule .tile')].map((t) =>
    (t.textContent ?? '').replace(/\s+/g, ' ').trim()
  );

/** A part of the selected date in the Schedule card. */
const shown = (selector: string) =>
  root.querySelector(`.schedule .detail ${selector}`)?.textContent?.trim() ?? null;

/** The Instagram icons of a card part: label and badge. */
const posts = (scope: Element | null) =>
  [...(scope?.querySelectorAll('.post-icons .post') ?? [])].map(
    (p) => `${p.getAttribute('aria-label')} [${p.querySelector('.bdg')?.classList[1]}]`
  );

function tile(text: string): HTMLButtonElement {
  const found = [...root.querySelectorAll('.schedule .tile')].find(
    (t) => (t.textContent ?? '').replace(/\s+/g, ' ').trim() === text
  );
  if (!found) throw new Error(`No tile "${text}"`);
  return found as HTMLButtonElement;
}

describe('Show page (owner)', () => {
  it('shows the Show card read-only, with Edit turning it into the form in place', async () => {
    const router = await mount('host', '/shows/brunchtime');
    const card = root.querySelector('.show-card');
    expect(card?.querySelector('h1')?.textContent).toBe('Brunchtime');
    const text = (card?.textContent ?? '').replace(/\s+/g, ' ');
    for (const part of [
      'Rhythm: Every week · Sundays · 12:00–14:00',
      'Host: lena',
      'Instagram: @brunchtime',
    ]) {
      expect(text).toContain(part);
    }
    // No cover yet: its initials stand in.
    expect(card?.querySelector('.cover-initials')?.textContent).toBe('B');
    // Read-only: no form fields on this page.
    expect(root.querySelectorAll('input, textarea, select')).toHaveLength(0);
    expect(root.querySelector('.back-link')?.textContent).toBe('< Shows');

    button('Edit').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Editing show details'));
    expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime');
    expect(root.querySelector('.show-card')).toBeNull();
    // The rest of the page stays: the Schedule card with its switch.
    expect(root.querySelector('.schedule')).not.toBeNull();
    expect(pressed('Episodes')).toEqual(['Upcoming']);
  });

  it('saves the form on the Show page and shows the card again', async () => {
    const router = await mount('host', '/shows/brunchtime');
    button('Edit').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Editing show details'));
    input('.form-input input', 'Brunch Club');
    await nextTick();
    button('Save').click();

    await vi.waitFor(() =>
      expect(root.querySelector('.show-card h1')?.textContent).toBe('Brunch Club')
    );
    expect(posted?.get('name')).toBe('Brunch Club');
    expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime');
  });

  it('asks before Cancel drops unsaved changes', async () => {
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false);
    await mount('host', '/shows/brunchtime');
    button('Edit').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Editing show details'));
    input('.form-input input', 'Brunch Club');
    await nextTick();
    button('Cancel').click();
    await nextTick();
    expect(confirm).toHaveBeenCalledWith('Discard changes?');
    expect(root.textContent).toContain('Editing show details');

    confirm.mockReturnValue(true);
    button('Cancel').click();
    await vi.waitFor(() => expect(root.querySelector('.show-card')).not.toBeNull());
    confirm.mockRestore();
  });

  it('deletes the Show from its page and opens Shows', async () => {
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true);
    const router = await mount('host', '/shows/brunchtime');
    button('Edit').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Delete show'));
    button('Delete show').click();

    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows'));
    expect(confirm).toHaveBeenCalledWith(
      'Delete Brunchtime and all its episodes? This cannot be undone.'
    );
    confirm.mockRestore();
  });

  it('puts episodes and free slots in one strip and selects the next episode', async () => {
    const router = await mount('host', '/shows/brunchtime');
    expect(tiles()).toEqual([
      'So 25.10. · Next',
      'So 01.11. · Free',
      'So 08.11. · Pre-rec',
      'So 15.11. · Free',
    ]);
    expect(root.querySelector('.schedule .tile.sel')?.textContent).toContain('25.10.');
    expect(shown('.eyebrow')).toBe('Next episode');
    expect(shown('.day')).toBe('So 25.10.');
    expect(shown('.meta')).toBe('12:00–14:00 · Live');
    expect(shown('.hint')).toBe('Test your audio in the Studio before air time.');
    expect(shown('.count-label')).toBe('Starts in');
    expect(shown('.count-value')).toBe('2 days 4 h');
    // The page's one yellow button.
    expect(root.querySelectorAll('button.variant-primary')).toHaveLength(1);
    button('Open episode').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
  });

  it('shows another episode of the strip without countdown or next step', async () => {
    const router = await mount('host', '/shows/brunchtime');
    tile('So 08.11. · Pre-rec').click();
    await nextTick();
    expect(shown('.eyebrow')).toBe('Upcoming episode');
    expect(shown('.meta')).toBe('12:00–14:00 · Pre-recorded');
    expect(shown('.count-value')).toBeNull();
    expect(shown('.hint')).toBeNull();
    button('Open episode').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/43'));
  });

  it('books a free slot from the strip, or any date', async () => {
    const router = await mount('host', '/shows/brunchtime');
    tile('So 01.11. · Free').click();
    await nextTick();
    expect(shown('.eyebrow')).toBe('Free slot');
    expect(shown('.meta')).toBe('12:00–14:00 · not booked yet');
    button('Book this date').click();
    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book?date=2026-11-01')
    );
    await router.push('/shows/brunchtime');
    await settle();
    button('Book another date').click();
    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book')
    );
  });

  it("shows the selected episode's Instagram posts as on the episode page", async () => {
    brunchtime.episodes[1].instagram = [
      { slot: 'pre', state: 'scheduled', scheduled_at: '2026-10-23T16:00:00Z', sent_at: null },
    ];
    await mount('host', '/shows/brunchtime');
    expect(posts(root.querySelector('.schedule .detail'))).toEqual([
      'Pre-announcement: Scheduled · Fr 23.10. · 18:00 [sched]',
      'On-air story: Not set up [todo]',
      'Post-announcement: Not set up [todo]',
    ]);
  });

  it('lists past episodes with their recording state and Instagram posts', async () => {
    brunchtime.episodes[3].instagram = [
      { slot: 'pre', state: 'sent', scheduled_at: null, sent_at: '2026-10-09T16:00:00Z' },
      { slot: 'onair', state: 'failed', scheduled_at: null, sent_at: null },
    ];
    brunchtime.cover_url = '/covers/brunchtime.jpg';
    brunchtime.episodes[3].cover_url = '/covers/40.png';
    await mount('host', '/shows/brunchtime');
    await showList('Past');
    expect(rows('past')).toEqual([
      {
        text: '18.10. · 12:00–14:00 · Live · Brunchtime #41 | Not uploaded to SoundCloud',
        href: '/shows/41',
      },
      {
        text: '11.10. · 12:00–14:00 · Pre-recorded · Brunchtime #40 | Public on SoundCloud',
        href: '/shows/40',
      },
    ]);
    // As on the Dashboard: the episode's own cover, else the Show's, the
    // SoundCloud state, the chevron of a manager.
    expect(covers('past')).toEqual(['/covers/brunchtime.jpg', '/covers/40.png']);
    expect(
      [...root.querySelectorAll('.past-episodes .sc-state')].map((el) => el.className)
    ).toEqual(['sc-state sc-none', 'sc-state sc-public']);
    expect(root.querySelectorAll('.past-episodes .row-icon.read-only')).toHaveLength(0);
    const rowsEl = root.querySelectorAll('.past-episodes > li');
    expect(posts(rowsEl[1])).toEqual([
      'Pre-announcement: Sent · Fr 09.10. · 18:00 [ok]',
      'On-air story: Failed · Instagram did not take the post. [fail]',
      'Post-announcement: Not set up [todo]',
    ]);
  });

  it('switches the episode card between Upcoming and Past at its top right', async () => {
    await mount('host', '/shows/brunchtime');
    const card = () => root.querySelector('.list-switch')?.closest('.board-card');
    // Upcoming first: the Schedule card, the switch last in its head.
    expect(pressed('Episodes')).toEqual(['Upcoming']);
    expect(card()?.classList.contains('schedule')).toBe(true);
    expect(card()?.querySelector('.board-card-head')?.lastElementChild?.className).toContain(
      'list-switch'
    );
    expect(root.querySelector('.past-episodes')).toBeNull();

    await showList('Past');
    expect(pressed('Episodes')).toEqual(['Past']);
    expect(card()?.querySelector('h2')?.textContent?.trim()).toBe('Past episodes');
    expect(root.querySelector('.schedule')).toBeNull();
    expect(buttons()).not.toContain('Book another date');
    expect(rows('past')).toHaveLength(2);
    // The card is swapped; the keyboard stays on the switch.
    expect(document.activeElement?.textContent?.trim()).toBe('Past');

    await showList('Upcoming');
    expect(root.querySelector('.schedule')).not.toBeNull();
    expect(root.querySelector('.past-episodes')).toBeNull();
    expect(document.activeElement?.textContent?.trim()).toBe('Upcoming');
  });

  it('shows at most three free slots', async () => {
    slots = ['2026-11-01', '2026-11-15', '2026-11-22', '2026-11-29'].map(slot);
    await mount('host', '/shows/brunchtime');
    expect(tiles().filter((t) => t.endsWith('Free'))).toHaveLength(3);
  });

  it('says so when the free slots cannot load', async () => {
    slotsFail = true;
    await mount('host', '/shows/brunchtime');
    expect(root.querySelector('.schedule [role="alert"]')?.textContent).toBe(
      'Could not load the free slots.'
    );
    // The episodes still show.
    expect(tiles()).toEqual(['So 25.10. · Next', 'So 08.11. · Pre-rec']);
  });

  it('selects the first free slot when nothing is booked', async () => {
    brunchtime.episodes = brunchtime.episodes.filter((e) => e.status !== 'upcoming');
    await mount('host', '/shows/brunchtime');
    expect(tiles()).toEqual(['So 01.11. · Free', 'So 15.11. · Free']);
    expect(shown('.eyebrow')).toBe('Free slot');
    expect(shown('.day')).toBe('So 01.11.');
    await showList('Past');
    expect(rows('past')).toHaveLength(2);
  });

  it('shows one date without a strip', async () => {
    brunchtime.rhythm = null;
    brunchtime.rhythm_line = null;
    brunchtime.episodes = brunchtime.episodes.filter((e) => e.id !== 43);
    await mount('host', '/shows/brunchtime');
    expect(tiles()).toEqual([]);
    expect(shown('.day')).toBe('So 25.10.');
    expect(root.querySelector('.show-card')?.textContent).toContain('No fixed rhythm');
  });

  it('offers any date for a Show with no fixed rhythm and nothing booked', async () => {
    brunchtime.rhythm = null;
    brunchtime.rhythm_line = null;
    brunchtime.episodes = brunchtime.episodes.filter((e) => e.status !== 'upcoming');
    await mount('host', '/shows/brunchtime');
    expect(root.querySelector('.schedule')?.textContent).toContain(
      'No fixed rhythm. Book another date picks any free date.'
    );
    expect(buttons()).toContain('Book another date');
    expect(requests).not.toContain('/api/series/brunchtime/slots');
  });

  it('shows the next episode on air', async () => {
    vi.setSystemTime(new Date(ON_AIR));
    await mount('host', '/shows/brunchtime');
    expect(tiles()[0]).toBe('So 25.10. · On air');
    expect(shown('.eyebrow')).toBe('On air now');
    expect(shown('.hint')).toBe('The Studio is open.');
    expect(shown('.count-label')).toBe('On air now');
    expect(shown('.count-value')).toBe('until 14:00');
  });

  it('sends a host away from a Show that does not exist', async () => {
    const router = await mount('host', '/shows/no-such-show');
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows'));
  });
});

describe('Show page (own)', () => {
  it('the own name opens the own profile', async () => {
    await mount('host', '/shows/brunchtime');
    const hostLinks = [...root.querySelectorAll('.show-card a.host')];
    expect(hostLinks.map((a) => a.getAttribute('href'))).toEqual(['/profile']);
  });
});

describe('Show page (another host)', () => {
  it('is read-only: no Edit, no free slots, episodes open read-only', async () => {
    const router = await mount('host', '/shows/night-shift');
    expect(root.querySelector('h1')?.textContent).toBe('Night Shift');
    const card = (root.querySelector('.show-card')?.textContent ?? '').replace(/\s+/g, ' ');
    expect(card).toContain('Host: jonas');
    // The host's name opens their profile, read-only (#1117).
    const hostLinks = [...root.querySelectorAll('.show-card a.host')];
    expect(hostLinks.map((a) => a.getAttribute('href'))).toEqual(['/profile/jonas']);
    expect(card).toContain('Instagram: Not linked');
    expect(root.querySelector('.cover-initials')?.textContent).toBe('NS');
    expect(root.querySelector('.back-link')?.textContent).toBe('< Dashboard');
    const offered = buttons();
    for (const absent of ['Edit', 'Book another date', 'Book this date', 'Open episode']) {
      expect(offered).not.toContain(absent);
    }
    expect(requests).not.toContain('/api/series/night-shift/slots');

    // One date: no strip. Date and countdown, no next step.
    expect(tiles()).toEqual([]);
    expect(shown('.day')).toBe('Di 27.10.');
    expect(shown('.count-value')).toBe('4 days 12 h');
    expect(shown('.hint')).toBeNull();
    expect(root.querySelectorAll('button.variant-primary')).toHaveLength(0);

    await showList('Past');
    expect(rows('past')).toEqual([
      {
        text: '13.10. · 20:00–22:00 · Live · Night Shift | Private on SoundCloud',
        href: '/shows/39',
      },
    ]);
    expect(root.querySelectorAll('.past-episodes .row-icon.read-only')).toHaveLength(1);

    await showList('Upcoming');
    button('View episode').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/44'));
  });

  it('opens on Past when nothing is upcoming; hosts and admins keep Upcoming', async () => {
    const pastOnly = (show: SeriesDetail) =>
      (show.episodes = show.episodes.filter((e) => e.status !== 'upcoming'));
    pastOnly(night);
    pastOnly(brunchtime);
    const pressed = () =>
      [...root.querySelectorAll('.list-switch [aria-pressed="true"]')].map((b) =>
        b.textContent?.trim()
      );
    const remount = async (...args: Parameters<typeof mount>) => {
      app?.unmount();
      await mount(...args);
    };

    await mount('host', '/shows/night-shift');
    expect(pressed()).toEqual(['Past']);
    expect(rows('past')).toHaveLength(1);

    // jonas hosts it (co-hosts have no can_edit either).
    await remount('host', '/shows/night-shift', 'jonas', 7);
    expect(pressed()).toEqual(['Upcoming']);

    // An admin who is no host may not book, but may edit: Upcoming too.
    brunchtime.can_edit = false;
    await remount('admin', '/shows/brunchtime', 'operator', 2);
    expect(pressed()).toEqual(['Upcoming']);
  });

  it('lets an admin who is no host edit the Show, and book once they add themselves', async () => {
    brunchtime.can_edit = false;
    accounts.push({ id: 2, username: 'operator' });
    await mount('admin', '/shows/brunchtime', 'operator', 2);
    expect(buttons()).not.toContain('Book another date');
    expect(buttons()).toContain('Edit');
    expect(requests).not.toContain('/api/series/brunchtime/slots');
    expect(root.querySelector('.back-link')?.textContent).toBe('< Dashboard');

    button('Edit').click();
    await settle();
    brunchtime.hosts = [
      ...(brunchtime.hosts ?? []),
      { user_id: 2, username: 'operator', role: 'cohost' },
    ];
    await openHosts();
    option('operator').click();
    await settle();
    expect(hostPosts).toEqual([{ user_id: 2 }]);
    expect(requests).toContain('/api/series/brunchtime/slots');
    expect(buttons()).toContain('Book another date');
  });

  it('lets an admin who hosts the Show edit it, as a host does', async () => {
    await mount('admin', '/shows/brunchtime', 'lena', 1);
    expect(buttons()).toContain('Edit');
    expect(root.querySelector('.back-link')?.textContent).toBe('< Shows');
  });
});

describe('On air now', () => {
  it('is hidden while nothing is on air', async () => {
    await mount('host', '/shows/brunchtime');
    expect(requests).toContain('/api/stream/status');
    expect(root.querySelector('.on-air-strip')).toBeNull();
  });

  it("opens On Air when the episode on air is the viewer's own", async () => {
    vi.setSystemTime(new Date(ON_AIR));
    streamActive = true;
    const router = await mount('host', '/shows/brunchtime');
    const strip = root.querySelector('a.on-air-strip');
    expect(rowParts(strip)).toBe('On air now | Brunchtime | lena | until 14:00');
    (strip as HTMLAnchorElement).click();
    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/stream/on-air?show=42')
    );
  });

  it("shows another host's episode on air without a link", async () => {
    vi.setSystemTime(new Date(ON_AIR));
    streamActive = true;
    overview = [airing(45, 'Dub Kitchen', 'mira')];
    await mount('host', '/shows/brunchtime');
    const strip = root.querySelector('.on-air-strip');
    expect(strip?.tagName).toBe('SECTION');
    expect(rowParts(strip)).toBe('On air now | Dub Kitchen | mira | until 14:00');
  });

  it("does not link the owner's episode for another host viewing the Show", async () => {
    vi.setSystemTime(new Date(ON_AIR));
    streamActive = true;
    brunchtime.can_edit = false;
    await mount('host', '/shows/brunchtime', 'jonas');
    expect(root.querySelector('.on-air-strip')?.tagName).toBe('SECTION');
  });

  it("links the viewer's own episode on air from another host's Show", async () => {
    vi.setSystemTime(new Date(ON_AIR));
    streamActive = true;
    brunchtime.can_edit = false;
    overview = [airing(44, 'Night Shift', 'jonas')];
    const router = await mount('host', '/shows/brunchtime', 'jonas');
    (root.querySelector('a.on-air-strip') as HTMLAnchorElement).click();
    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/stream/on-air?show=44')
    );
  });
});

describe('flow', () => {
  it('New Show matches the flow', async () => {
    await mount('host', '/shows/new');
    await vi.waitFor(() => expect(root.textContent).toContain('New Show'));
    // The flow draws the form with a rhythm picked and one co-host.
    pick('Every week').click();
    await openHosts();
    option('jonas').click();
    await settle();
    await key('Escape');
    await expectFlow('new-show', root);
  });

  it('Show · editing matches the flow (owner, one co-host)', async () => {
    brunchtime.hosts = [...BRUNCHTIME.hosts!, { user_id: 7, username: 'jonas', role: 'cohost' }];
    brunchtime.instagram_handles = ['brunchtime', 'lena.brunch'];
    // No episodes: the Schedule card shows only its heading, the switch and Book another date.
    brunchtime.episodes = [];
    slots = [];
    await mount('host', '/shows/brunchtime');
    button('Edit').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Editing show details'));
    await settle();
    await expectFlow('show-edit', root);
  });

  it('Show matches the flow (owner, nothing on air)', async () => {
    await mount('host', '/shows/brunchtime');
    await vi.waitFor(() => expect(tiles()).toHaveLength(4));
    await expectFlow('show', root);
  });

  // Schedule merged into the Show page (issue 1051): its check runs here.
  it('Schedule matches the flow on the Show page (owner, own episode on air)', async () => {
    vi.setSystemTime(new Date(ON_AIR));
    streamActive = true;
    await mount('host', '/shows/brunchtime');
    await vi.waitFor(() => expect(root.querySelector('a.on-air-strip')).not.toBeNull());
    await vi.waitFor(() => expect(tiles()).toHaveLength(4));
    await expectFlow('show-onair', root);
  });
});
