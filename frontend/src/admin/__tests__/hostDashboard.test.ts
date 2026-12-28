import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App, type Component } from 'vue';
import { createPinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router';
import { useAuthStore } from '../stores/auth';
import NavBar from '@shared/components/NavBar.vue';
import HostDashboardPage from '../pages/HostDashboardPage.vue';
import type {
  HostAccount,
  PastEpisode,
  PlaylistStatus,
  SeriesOverviewItem,
  UpcomingEpisode,
} from '../api';
import {
  byEpisodes,
  clockParts,
  dayLabel,
  progressOf,
  startsIn,
} from '../components/dashboard/dashboard';
import { expectFlow } from '../flow/expectFlow';

// Host Dashboard, redesign #1049. The scene is the design's: Fr 23.10.2026,
// 18:42:10 in Berlin, Dub Kitchen (mira) is on air. Rows use the flow's
// example data (Brunchtime, lena, So 25.10.).
const NOW = new Date('2026-10-23T16:42:10Z');

type Row = [string, string, string, string, string, string, string, number];

function episode([date, start, end, show, host, mode, title, id]: Row): UpcomingEpisode {
  return {
    id,
    title,
    date,
    start_time: start,
    end_time: end,
    show_name: show,
    series_slug: show.toLowerCase().replace(/\s+/g, '-'),
    host_username: host,
    mode: mode === 'Live' ? 'live' : 'prerecorded',
    mode_label: mode,
  };
}

/** The flow's Dashboard rows: lena's own episodes and two of other hosts. */
const UPCOMING: UpcomingEpisode[] = (
  [
    ['2026-10-25', '12:00', '14:00', 'Brunchtime', 'lena', 'Live', 'Brunchtime #31', 42],
    ['2026-10-27', '20:00', '22:00', 'Night Shift', 'jonas', 'Live', 'Night Shift #12', 44],
    ['2026-10-30', '18:00', '20:00', 'Dub Kitchen', 'mira', 'Pre-recorded', 'Dub Kitchen #6', 45],
    ['2026-11-08', '12:00', '14:00', 'Brunchtime', 'lena', 'Pre-recorded', 'Brunchtime #32', 43],
  ] as Row[]
).map(episode);

/** On air in the scene: Fr 23.10. 18:00–20:00. */
const DUB_ON_AIR = episode([
  '2026-10-23',
  '18:00',
  '20:00',
  'Dub Kitchen',
  'mira',
  'Pre-recorded',
  'Dub Kitchen #5',
  41,
]);

const finished = (row: Row, soundcloud: PastEpisode['soundcloud']): PastEpisode => ({
  ...episode(row),
  status: 'finished',
  status_label: 'Finished',
  soundcloud,
});

const PAST: PastEpisode[] = [
  finished(
    ['2026-10-20', '20:00', '22:00', 'Night Shift', 'jonas', 'Live', 'Night #11', 39],
    'public'
  ),
  finished(['2026-10-18', '12:00', '14:00', 'Brunchtime', 'lena', 'Live', 'Brunch #30', 38], null),
  finished(
    ['2026-10-16', '18:00', '20:00', 'Dub Kitchen', 'mira', 'Pre-recorded', 'Dub #4', 37],
    'private'
  ),
  finished(
    ['2026-10-11', '12:00', '14:00', 'Brunchtime', 'lena', 'Pre-recorded', 'Brunch #29', 36],
    null
  ),
];

/** Not in episode order, so the grid has to sort. */
const SHOWS: SeriesOverviewItem[] = [
  ['dub-kitchen', 'Dub Kitchen', 'mira', 5, null],
  ['brunchtime', 'Brunchtime', 'lena', 31, '/covers/brunchtime.jpg'],
  ['unheard', 'UNHEARD', 'moafunk', 8, null],
  ['night-shift', 'Night Shift', 'jonas', 12, '/covers/night.jpg'],
].map(([slug, name, host, n, cover], i) => ({
  id: i + 1,
  slug: slug as string,
  name: name as string,
  host_username: host as string,
  finished_episodes: n as number,
  cover_url: cover as string | null,
  cover_srcset: cover ? `${cover}?w=320 320w, ${cover}?w=640 640w` : null,
}));

let app: App | undefined;
let root: HTMLDivElement;
let streamActive: boolean;
/** Who sends the stream; unset: the server does not say. */
let streamUser: string | undefined;
/** The playlists in the stream status; unset: the server has none. */
let playlist: PlaylistStatus | undefined;
let upcoming: UpcomingEpisode[];
let past: PastEpisode[];
/** What /api/series-overview answers. */
let shows: SeriesOverviewItem[];
/** What /api/hosts?admins=true answers. */
let people: HostAccount[];
/** API paths that answer 500 in this test. */
let failing: string[];

beforeEach(() => {
  streamActive = false;
  streamUser = undefined;
  playlist = undefined;
  upcoming = [...UPCOMING];
  past = [...PAST];
  shows = [...SHOWS];
  failing = [];
  people = [];
  root = document.createElement('div');
  document.body.appendChild(root);
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(NOW);
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string) => {
      if (failing.includes(url)) return Response.json({ error: 'boom' }, { status: 500 });
      switch (url) {
        case '/api/hosts?admins=true':
          return Response.json(people);
        case '/api/stream/status':
          return Response.json({
            active: streamActive,
            user: streamUser,
            recording: false,
            playlist,
          });
        case '/api/upcoming-episodes':
          return Response.json({ episodes: upcoming });
        case '/api/past-episodes':
          return Response.json({ episodes: past });
        case '/api/series-overview':
          return Response.json({ series: shows });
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

async function mount(component: Component = HostDashboardPage): Promise<Router> {
  const stub = (text: string) => ({ render: () => h('div', text) });
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      // Named like the app route, so the nav shows its help button (?).
      { path: '/', name: 'dashboard', component },
      { path: '/dashboard', component: stub('Dashboard screen') },
      { path: '/timetable', name: 'schedule', component: stub('Timetable screen') },
      { path: '/shows', component: stub('Shows') },
      { path: '/shows/:slug', component: stub('Show page') },
      { path: '/shows/:slug/book', component: stub('Book Slot') },
      { path: '/shows/:id(\\d+)', component: stub('Episode screen') },
      { path: '/stream/on-air', component: stub('On Air screen') },
      { path: '/profile', component: stub('Own profile') },
      { path: '/profile/:username', component: stub('Profile') },
    ],
  });
  const pinia = createPinia();
  app = createApp({ render: () => h(RouterView) });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = { id: 1, username: 'lena', role: 'host' };
  await router.push('/');
  await router.isReady();
  app.mount(root);
  for (let i = 0; i < 5; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
  return router;
}

const text = (el: Element | null) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

/** A row's parts as the flow check reads them: "So 25.10. · Brunchtime | Upcoming · Live". */
const rowParts = (row: Element | null) =>
  [...(row?.children ?? [])]
    .map((c) => text(c))
    .filter(Boolean)
    .join(' | ');

const rows = () =>
  [...root.querySelectorAll('.episodes li a')].map((a) => ({
    text: rowParts(a),
    href: a.getAttribute('href'),
  }));

const card = (selector: string) => root.querySelector(selector) as HTMLElement;

function pager(label: string): HTMLButtonElement {
  return root.querySelector(`.pager-button[aria-label="${label}"]`) as HTMLButtonElement;
}

function tab(label: string): HTMLButtonElement {
  return [...root.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(
    (b) => text(b) === label
  )!;
}

describe('Dashboard', () => {
  it('shows the cards of the design', async () => {
    await mount();
    expect(text(root.querySelector('h1'))).toBe('Dashboard');
    expect([...root.querySelectorAll('h2')].map(text)).toEqual([
      'On air',
      'My next show',
      'Episodes',
      'Hosts',
    ]);
    expect(root.textContent).not.toContain('Last show');
    expect(root.textContent).not.toContain('Telegram');
  });

  it('keeps yellow for the host’s next step only', async () => {
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    // Own rows carry a Yours tag: a yellow outline, not a filled `primary` yellow.
    expect(root.querySelectorAll('.episodes .yours')).toHaveLength(1);
    expect(root.querySelectorAll('.card-action.primary')).toHaveLength(1);
    expect(text(root.querySelector('.card-action.primary'))).toBe('Open episode');
  });
});

describe('Dashboard episodes', () => {
  it("opens on Past, with all hosts' past episodes, three at a time", async () => {
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    expect(tab('Past').getAttribute('aria-selected')).toBe('true');
    expect(tab('Upcoming').getAttribute('aria-selected')).toBe('false');
    expect(rows()).toEqual([
      {
        text: '20.10. · 20:00–22:00 · Live · Night Shift · jonas | Public on SoundCloud',
        href: '/shows/39',
      },
      {
        text: '18.10. · 12:00–14:00 · Live · Brunchtime · Yours · lena | Not uploaded to SoundCloud',
        href: '/shows/38',
      },
      {
        text: '16.10. · 18:00–20:00 · Pre-recorded · Dub Kitchen · mira | Private on SoundCloud',
        href: '/shows/37',
      },
    ]);
    expect(text(card('.pager-range'))).toBe('1–3 of 4');
    pager('Next episodes').click();
    await nextTick();
    expect(rows()).toEqual([
      {
        text: '11.10. · 12:00–14:00 · Pre-recorded · Brunchtime · Yours · lena | Not uploaded to SoundCloud',
        href: '/shows/36',
      },
    ]);
    expect(text(card('.pager-range'))).toBe('4–4 of 4');
  });

  it("switches to Upcoming: all hosts' upcoming episodes, as in the flow", async () => {
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    tab('Upcoming').click();
    await nextTick();
    expect(tab('Upcoming').getAttribute('aria-selected')).toBe('true');
    const all = [...rows()];
    pager('Next episodes').click();
    await nextTick();
    all.push(...rows());
    // Before the broadcast the SoundCloud state reads Upcoming.
    expect(all).toEqual([
      {
        text: '25.10. · 12:00–14:00 · Live · Brunchtime · Yours · lena | Upcoming',
        href: '/shows/42',
      },
      {
        text: '27.10. · 20:00–22:00 · Live · Night Shift · jonas | Upcoming',
        href: '/shows/44',
      },
      {
        text: '30.10. · 18:00–20:00 · Pre-recorded · Dub Kitchen · mira | Upcoming',
        href: '/shows/45',
      },
      {
        text: '08.11. · 12:00–14:00 · Pre-recorded · Brunchtime · Yours · lena | Upcoming',
        href: '/shows/43',
      },
    ]);
    tab('Past').click();
    await nextTick();
    expect(rows()[0].href).toBe('/shows/39');
  });

  it('moves between the tabs with the arrow keys', async () => {
    await mount();
    tab('Past').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await nextTick();
    expect(tab('Upcoming').getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(tab('Upcoming'));
  });

  it('marks the host’s own episodes and shows other hosts’ ones as read-only', async () => {
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    const marks = () =>
      [...root.querySelectorAll('.episodes li')].map((li) => ({
        mine: !!li.querySelector('.yours'),
        readOnly: li.querySelector('.row-icon')!.classList.contains('read-only'),
      }));
    const own = { mine: true, readOnly: false };
    const other = { mine: false, readOnly: true };
    expect(marks()).toEqual([other, own, other]);
    tab('Upcoming').click();
    await nextTick();
    expect(marks()).toEqual([own, other, other]);
  });

  it('shows each row with a date block, its Show cover, a mode icon and the SoundCloud state', async () => {
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    const look = () =>
      [...root.querySelectorAll('.episodes li')].map((li) => ({
        date: text(li.querySelector('.row-date')),
        cover: li.querySelector('.row-cover img')?.getAttribute('src') ?? null,
        // Book Slot's icons: Live starts with the center dot, Pre-recorded is a cassette.
        mode: li.querySelector('.row-line svg path')!.getAttribute('d')!.startsWith('M4 6h16')
          ? 'cassette'
          : 'live',
        tag: !!li.querySelector('.tag'),
        soundcloud: li.querySelector('.sc-state')?.className ?? null,
      }));
    // Dub Kitchen has no cover: the placeholder icon stands in. No status tag: the tab says it.
    expect(look()).toEqual([
      {
        date: '20.10. · 20:00–22:00',
        cover: '/covers/night.jpg',
        mode: 'live',
        tag: false,
        soundcloud: 'sc-state sc-public',
      },
      {
        date: '18.10. · 12:00–14:00',
        cover: '/covers/brunchtime.jpg',
        mode: 'live',
        tag: false,
        soundcloud: 'sc-state sc-none',
      },
      {
        date: '16.10. · 18:00–20:00',
        cover: null,
        mode: 'cassette',
        tag: false,
        soundcloud: 'sc-state sc-private',
      },
    ]);
    expect(root.querySelector('.episodes li:nth-child(3) .row-cover svg')).not.toBeNull();
    tab('Upcoming').click();
    await nextTick();
    expect(look().map((r) => r.soundcloud)).toEqual([
      'sc-state sc-upcoming',
      'sc-state sc-upcoming',
      'sc-state sc-upcoming',
    ]);
  });

  it('names the first three hosts and counts the rest', async () => {
    past = [{ ...PAST[0], hosts: ['phil', 'robi', 'richard', 'anton', 'cara'] }];
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(1));
    const host = card('.episodes .row-host');
    expect(text(host)).toBe('· phil, robi, richard +2');
    expect(host.getAttribute('title')).toBe('phil, robi, richard, anton, cara');
  });

  it('puts the rerun line under the hosts, a missed rerun in orange (flow rev 124)', async () => {
    past = [
      {
        ...PAST[0],
        reruns: [
          { date: '2026-10-21', start_time: '13:00', state: 'aired', reason: null },
          { date: '2026-10-23', start_time: '00:00', state: 'missed', reason: 'late' },
        ],
      },
      PAST[1] ?? PAST[0],
    ];
    await mount();
    await vi.waitFor(() => expect(rows().length).toBeGreaterThan(0));
    const line = card('.episodes .row-reruns');
    expect(text(line)).toBe('· Aired again Mi 21.10. 13:00 · Fr 23.10. 00:00 missed');
    expect(text(line.querySelector('.missed'))).toBe('Fr 23.10. 00:00 missed');
    // No line for an episode without reruns.
    expect(root.querySelectorAll('.episodes .row-reruns')).toHaveLength(1);
  });

  it('pages through the episodes with the arrows; a tab starts on its first page', async () => {
    past = Array.from({ length: 7 }, (_, i) => ({ ...PAST[0], id: 100 + i }));
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    const ids = () => rows().map((r) => r.href);
    expect(pager('Previous episodes').disabled).toBe(true);
    pager('Next episodes').click();
    await nextTick();
    expect(ids()).toEqual(['/shows/103', '/shows/104', '/shows/105']);
    pager('Next episodes').click();
    await nextTick();
    expect(ids()).toEqual(['/shows/106']);
    expect(text(card('.pager-range'))).toBe('7–7 of 7');
    expect(pager('Next episodes').disabled).toBe(true);
    pager('Previous episodes').click();
    await nextTick();
    expect(ids()).toEqual(['/shows/103', '/shows/104', '/shows/105']);
    tab('Upcoming').click();
    await nextTick();
    tab('Past').click();
    await nextTick();
    expect(ids()).toEqual(['/shows/100', '/shows/101', '/shows/102']);
  });

  it('says so when a tab has no episodes', async () => {
    past = [];
    upcoming = [];
    await mount();
    await vi.waitFor(() => expect(root.textContent).toContain('No past episodes.'));
    tab('Upcoming').click();
    await nextTick();
    expect(root.textContent).toContain('No upcoming episodes.');
    expect(rows()).toHaveLength(0);
  });

  it('says so when a list cannot load', async () => {
    failing = ['/api/past-episodes'];
    await mount();
    await vi.waitFor(() =>
      expect(text(card('.episodes-card [role="alert"]'))).toBe('Could not load the past episodes.')
    );
    expect(root.textContent).not.toContain('No past episodes.');
    tab('Upcoming').click();
    await nextTick();
    expect(card('.episodes-card [role="alert"]')).toBeNull();
    expect(rows()).toHaveLength(3);
  });
});

describe('Dashboard on air', () => {
  const air = () => card('.on-air-card');
  /** The count tiles as "42 Min". */
  const tiles = () => [...air().querySelectorAll('.air-tile')].map(text);
  const dimTiles = () => [...air().querySelectorAll('.air-tile.dim')].map(text);
  const tags = () => [...air().querySelectorAll('.air-tag')].map(text);

  it('shows the show on air with its clock, progress and Listen live', async () => {
    streamActive = true;
    upcoming = [DUB_ON_AIR, ...UPCOMING];
    await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('Dub Kitchen'));
    expect(air().classList.contains('live')).toBe(true);
    expect(text(air().querySelector('.air-state'))).toBe('Live now');
    expect(tags()).toEqual(['On air now']);
    // The mode is an icon; its word is for screen readers.
    expect(text(air().querySelector('.air-name'))).toBe('Dub Kitchen · Pre-recorded');
    expect(air().querySelector('.air-name svg')).not.toBeNull();
    expect(text(air().querySelector('.air-hosts'))).toBe('mira');
    await vi.waitFor(() => expect(tiles()).toEqual(['00Hours', '42Min', '10Sec']));
    expect([...air().querySelectorAll('.air-progress-row > span')].map(text)).toEqual([
      '18:00',
      '20:00',
    ]);
    expect(air().querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow')).toBe('35');
    expect(air().querySelector('.air-when')).toBeNull();
    const listen = air().querySelector('a');
    expect(text(listen)).toBe('Listen live');
    expect(listen?.getAttribute('href')).toBe('https://live.moafunk.de');
    expect(air().textContent).not.toContain('Back to On Air');
  });

  it('neither reads nor shows a listener count while on air', async () => {
    streamActive = true;
    upcoming = [DUB_ON_AIR, ...UPCOMING];
    await mount();
    await vi.waitFor(() => expect(tiles()).toEqual(['00Hours', '42Min', '10Sec']));
    expect(air().textContent).not.toContain('Listening');
    expect(vi.mocked(fetch).mock.calls.some(([url]) => url === '/api/stream/metrics')).toBe(false);
  });

  it('offers Back to On Air and Yours when the show on air is the host’s own', async () => {
    streamActive = true;
    const own = { ...DUB_ON_AIR, show_name: 'Brunchtime', host_username: 'lena', id: 40 };
    upcoming = [own, ...UPCOMING];
    const router = await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('Back to On Air'));
    expect(tags()).toEqual(['On air now', 'Yours']);
    expect(air().textContent).not.toContain('Listen live');
    (air().querySelector('a') as HTMLAnchorElement).click();
    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/stream/on-air?show=40')
    );
  });

  it('names every host and gives a co-host who did not go live Listen live (#1047)', async () => {
    streamActive = true;
    streamUser = 'mira';
    // lena co-hosts mira's Dub Kitchen; mira went live with it.
    upcoming = [{ ...DUB_ON_AIR, hosts: ['mira', 'lena'] }, ...UPCOMING];
    await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('Dub Kitchen'));
    expect(text(air().querySelector('.air-hosts'))).toBe('mira · lena');
    expect(tags()).toEqual(['On air now', 'Yours']);
    expect(text(air().querySelector('a'))).toBe('Listen live');
    expect(air().textContent).not.toContain('Back to On Air');

    // The host who went live gets Back to On Air.
    streamUser = 'lena';
    app?.unmount();
    root.innerHTML = '';
    await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('Back to On Air'));
  });

  it('counts down to the next show of any host, with its cover', async () => {
    await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('Brunchtime'));
    expect(tags()).toEqual(['Up next', 'Yours']);
    expect(text(air().querySelector('.air-name'))).toBe('Brunchtime · Live');
    expect(text(air().querySelector('.air-hosts'))).toBe('lena');
    expect(text(air().querySelector('.air-when'))).toBe('So 25.10. · 12:00–14:00');
    // Fr 23.10. 18:42:10 to So 25.10. 12:00; the clocks go back an hour that night.
    expect(tiles()).toEqual(['01Days', '18Hours', '17Min', '50Sec']);
    expect(dimTiles()).toEqual([]);
    await vi.waitFor(() =>
      expect(air().querySelector('.air-cover img')?.getAttribute('src')).toBe(
        '/covers/brunchtime.jpg'
      )
    );
    expect(air().querySelector('a')).toBeNull();
    expect(air().querySelector('[role="progressbar"]')).toBeNull();
  });

  it('grays the leading zero tiles and says Today on the show’s own day', async () => {
    const soon = { ...UPCOMING[1], date: '2026-10-23', start_time: '19:00', end_time: '21:00' };
    upcoming = [soon, ...UPCOMING];
    await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('Night Shift'));
    expect(tags()).toEqual(['Up next']);
    expect(text(air().querySelector('.air-when'))).toBe('Today · 19:00–21:00');
    expect(tiles()).toEqual(['00Days', '00Hours', '17Min', '50Sec']);
    expect(dimTiles()).toEqual(['00Days', '00Hours']);
  });

  it('says Late when the next show should have started and nobody is live', async () => {
    upcoming = [DUB_ON_AIR, ...UPCOMING];
    await mount();
    // The stream is off, so the episode at this time is not on air: it is late.
    await vi.waitFor(() => expect(tags()).toEqual(['Late']));
    expect(air().classList.contains('live')).toBe(false);
    expect(text(air().querySelector('.air-name'))).toBe('Dub Kitchen · Pre-recorded');
    expect(text(air().querySelector('.air-when'))).toBe('Today · 18:00–20:00');
    expect(text(air().querySelector('.air-late'))).toBe('Should be on air. Late by');
    expect(tiles()).toEqual(['00Days', '00Hours', '42Min', '10Sec']);
    expect(air().querySelector('[role="timer"]')?.getAttribute('aria-label')).toBe(
      'Time since the show should have started'
    );
    expect(air().querySelector('a')).toBeNull();
  });

  it('skips an episode whose time is over', async () => {
    const over = { ...DUB_ON_AIR, id: 30, start_time: '14:00', end_time: '16:00' };
    upcoming = [over, ...UPCOMING];
    await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('Brunchtime'));
    expect(tags()).toEqual(['Up next', 'Yours']);
  });

  it('shows the last show when nothing is booked', async () => {
    upcoming = [];
    await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('No show booked yet'));
    expect(tags()).toEqual(['Nothing booked']);
    expect(air().textContent).toContain('The next booked show appears here with a countdown.');
    expect(text(air().querySelector('.air-last-label'))).toBe('Last on air');
    expect(text(air().querySelector('.air-last-name'))).toBe('Night Shift');
    expect(text(air().querySelector('.air-last-line'))).toBe('Di 20.10. · 20:00–22:00 · jonas');
    await vi.waitFor(() =>
      expect(air().querySelector('.air-last img')?.getAttribute('src')).toBe('/covers/night.jpg')
    );
    expect(tiles()).toEqual([]);
    expect(air().querySelector('a')).toBeNull();
  });

  const NIGHT_BUS: PlaylistStatus = {
    state: 'ok',
    title: 'Night Bus',
    artist: 'Artist A',
    song_id: 'a',
    playlist: 'Dub',
    elapsed: 134,
    duration: 336,
    jingle: null,
    next: { title: 'Slow Tide', artist: 'Artist B' },
  };

  it('names the playlist track in the header until the next show', async () => {
    playlist = NIGHT_BUS;
    await mount();
    await vi.waitFor(() => expect(air().querySelector('.air-track')).not.toBeNull());
    await vi.waitFor(() => expect(tags()).toContain('Up next'));
    const link = air().querySelector('.board-card-head a')!;
    expect(text(link)).toBe('PlaylistNight Bus');
    expect(link.getAttribute('aria-label')).toBe('Listen to the playlist: Night Bus');
    expect(tiles()).toHaveLength(4);
    expect(air().querySelector('[role="progressbar"]')).toBeNull();
  });

  it('fills the card with the playlist when nothing is booked', async () => {
    playlist = NIGHT_BUS;
    upcoming = [];
    await mount();
    await vi.waitFor(() => expect(text(air().querySelector('.air-name'))).toBe('Night Bus'));
    expect(text(air().querySelector('.air-state'))).toBe('No live show');
    expect(text(air().querySelector('.air-hosts'))).toBe('Artist A · from Dub');
    expect(text(air().querySelector('.air-text a'))).toBe('Listen live');
    const bar = air().querySelector('[role="progressbar"]')!;
    expect(bar.getAttribute('aria-valuenow')).toBe('40');
    expect(text(bar.parentElement)).toBe('2:145:36');
    expect(text(air().querySelector('.air-note'))).toBe(
      'No show booked yet. Next track: Slow Tide – Artist B'
    );
    expect(air().querySelector('.air-last')).toBeNull();
  });

  it('says in the header that the playlists are down', async () => {
    playlist = { state: 'down' };
    await mount();
    await vi.waitFor(() =>
      expect(text(air().querySelector('.air-state'))).toBe('Playlists downBackup track plays')
    );
    await vi.waitFor(() => expect(tags()).toContain('Up next'));
  });

  it('shows the card as without playlists while they start', async () => {
    playlist = { state: 'starting' };
    await mount();
    await vi.waitFor(() => expect(tags()).toContain('Up next'));
    expect(text(air().querySelector('.air-state'))).toBe('Nothing live right now');
  });

  it('offers Listen live while the stream is live outside any episode', async () => {
    streamActive = true;
    await mount();
    await vi.waitFor(() => expect(air().textContent).toContain('Live on moafunk'));
    expect(text(air().querySelector('.air-state'))).toBe('Live now');
    expect(tags()).toEqual(['On air now']);
    expect(text(air().querySelector('.air-hosts'))).toBe('Not in the schedule');
    expect(air().querySelector('.air-tiles')).toBeNull();
    expect(text(air().querySelector('a'))).toBe('Listen live');
  });
});

describe('Dashboard my next show', () => {
  it('shows the host’s next episode with a countdown and Open episode', async () => {
    const router = await mount();
    const next = () => card('.next-show-card');
    await vi.waitFor(() => expect(next().textContent).toContain('Brunchtime #31'));
    expect(text(next().querySelector('.head-line'))).toBe('Live · Host: lena');
    expect(text(next().querySelector('.head-time'))).toBe('So 25.10. · 12:00–14:00');
    // Fr 23.10. 18:42 to So 25.10. 12:00 (the clocks go back on the 25th).
    expect(text(next().querySelector('.countdown'))).toBe('Starts in 1 day 18 h');
    expect(next().querySelector('.show-cover img')?.getAttribute('src')).toBe(
      '/covers/brunchtime.jpg'
    );
    const open = next().querySelector('a.card-action.primary') as HTMLAnchorElement;
    expect(text(open)).toBe('Open episode');
    open.click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
  });

  it('skips the host’s own episode while it is on air', async () => {
    streamActive = true;
    const own = { ...DUB_ON_AIR, show_name: 'Brunchtime', host_username: 'lena', id: 40 };
    upcoming = [own, ...UPCOMING];
    await mount();
    await vi.waitFor(() => expect(card('.next-show-card').textContent).toContain('Brunchtime #31'));
  });

  /** The link cards: "label | name | line", target, yellow (the next step) and cover. */
  const actions = () =>
    [...card('.next-show-card').querySelectorAll('a.book-card')].map((a) => ({
      text: [...a.querySelectorAll('.book-text > span')].map(text).join(' | '),
      href: a.getAttribute('href'),
      next: a.classList.contains('next'),
      cover: a.querySelector('img')?.getAttribute('src') ?? null,
    }));

  it('proposes booking the host’s one Show when there is no upcoming episode', async () => {
    upcoming = UPCOMING.filter((e) => e.host_username !== 'lena');
    await mount();
    await vi.waitFor(() =>
      expect(card('.next-show-card').textContent).toContain('You have no upcoming episode.')
    );
    expect(actions()).toEqual([
      {
        text: 'Book next episode | Brunchtime | 31 episodes',
        href: '/shows/brunchtime/book',
        next: true,
        cover: '/covers/brunchtime.jpg',
      },
    ]);
  });

  it('proposes the host’s Show with the most episodes and links to Shows', async () => {
    upcoming = UPCOMING.filter((e) => e.host_username !== 'lena');
    // lena co-hosts Night Shift, which has more episodes than her Brunchtime.
    shows = SHOWS.map((s) =>
      s.slug === 'night-shift' ? { ...s, hosts: ['jonas', 'lena'], finished_episodes: 40 } : s
    );
    const router = await mount();
    await vi.waitFor(() => expect(actions()).toHaveLength(2));
    expect(actions()).toEqual([
      {
        text: 'Book next episode | Night Shift | 40 episodes',
        href: '/shows/night-shift/book',
        next: true,
        cover: '/covers/night.jpg',
      },
      {
        text: 'Shows | Book another show | Pick one of your 2 Shows',
        href: '/shows',
        next: false,
        cover: null,
      },
    ]);
    (card('.next-show-card').querySelector('a[href="/shows"]') as HTMLAnchorElement).click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows'));
  });

  it('offers New show to a host without a Show', async () => {
    upcoming = UPCOMING.filter((e) => e.host_username !== 'lena');
    shows = SHOWS.filter((s) => s.host_username !== 'lena');
    await mount();
    await vi.waitFor(() => expect(actions()).toHaveLength(1));
    expect(actions()).toEqual([
      {
        text: 'Start here | New show | Create your first Show',
        href: '/shows/new',
        next: true,
        cover: null,
      },
    ]);
  });

  it('offers no card when the Shows cannot load', async () => {
    upcoming = UPCOMING.filter((e) => e.host_username !== 'lena');
    failing = ['/api/series-overview'];
    const logged = vi.spyOn(console, 'error').mockImplementation(() => {});
    await mount();
    await vi.waitFor(() =>
      expect(logged).toHaveBeenCalledWith('Failed to load shows:', expect.anything())
    );
    expect(card('.next-show-card').textContent).toContain('You have no upcoming episode.');
    expect(actions()).toEqual([]);
    logged.mockRestore();
  });
});

describe('Dashboard covers', () => {
  it('has no Shows card: every Show is on Shows', async () => {
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    expect(root.querySelector('.show-tiles')).toBeNull();
    expect(root.querySelector('[data-tour="shows"]')).toBeNull();
  });

  it('loads small copies of the Show covers for the episode cards', async () => {
    await mount();
    await vi.waitFor(() =>
      expect(card('.next-show-card').querySelector('.show-cover img')).not.toBeNull()
    );
    const head = card('.next-show-card').querySelector('.show-cover img')!;
    expect(head.getAttribute('srcset')).toBe(
      '/covers/brunchtime.jpg?w=320 320w, /covers/brunchtime.jpg?w=640 640w'
    );
    expect(head.getAttribute('sizes')).toBe('84px');
  });

  it("shows an episode's own cover in its row, else the Show's", async () => {
    past[0] = { ...past[0], cover_url: '/covers/own.png', cover_srcset: '/own-160 160w' };
    await mount();
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    const covers = [...root.querySelectorAll('.episodes .row-cover')].map((el) => {
      const img = el.querySelector('img');
      return [img?.getAttribute('src'), img?.getAttribute('srcset')];
    });
    expect(covers).toEqual([
      ['/covers/own.png', '/own-160 160w'],
      [
        '/covers/brunchtime.jpg',
        '/covers/brunchtime.jpg?w=320 320w, /covers/brunchtime.jpg?w=640 640w',
      ],
      [undefined, undefined],
    ]);
  });

  it('shows the episodes without covers when the Shows cannot load', async () => {
    failing = ['/api/series-overview'];
    await mount();
    await vi.waitFor(() => expect(card('.next-show-card').textContent).toContain('Brunchtime #31'));
    expect(card('.next-show-card').querySelector('.show-cover img')).toBeNull();
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });
});

describe('Dashboard hosts', () => {
  const PEOPLE: HostAccount[] = [
    { id: 3, username: 'anna' },
    { id: 2, username: 'jonas', photo_srcset: '/api/img?k=users%2F2%2Fphoto 64w', online: true },
    { id: 1, username: 'lena' },
  ];
  const list = () =>
    [...root.querySelectorAll<HTMLAnchorElement>('.hosts-row')].map((a) => ({
      name: text(a.querySelector('.hosts-name')),
      photo: !!a.querySelector('img.host-avatar'),
      mine: a.classList.contains('mine'),
      online: !!a.querySelector('.hosts-online'),
      href: a.getAttribute('href'),
    }));

  it('lists every host and admin with a photo, each linking to the profile', async () => {
    people = [...PEOPLE];
    const router = await mount();
    await vi.waitFor(() => expect(list()).toHaveLength(3));
    expect(list()).toEqual([
      { name: 'anna', photo: false, mine: false, online: false, href: '/profile/anna' },
      { name: 'jonas', photo: true, mine: false, online: true, href: '/profile/jonas' },
      { name: 'lena', photo: false, mine: true, online: false, href: '/profile' },
    ]);
    expect(text(card('.hosts-card .hosts-count'))).toBe('3');
    root.querySelectorAll<HTMLAnchorElement>('.hosts-row')[1].click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/profile/jonas'));
  });

  it('refreshes the online dots when the window gets focus again', async () => {
    people = PEOPLE.map((p) => ({ ...p, online: false }));
    await mount();
    await vi.waitFor(() => expect(list()).toHaveLength(3));
    expect(list().filter((p) => p.online)).toEqual([]);
    people = PEOPLE.map((p) => ({ ...p, online: p.username !== 'jonas' }));
    window.dispatchEvent(new Event('focus'));
    await vi.waitFor(() =>
      expect(
        list()
          .filter((p) => p.online)
          .map((p) => p.name)
      ).toEqual(['anna', 'lena'])
    );
  });

  it('says so when the hosts cannot be loaded', async () => {
    failing = ['/api/hosts?admins=true'];
    await mount();
    await vi.waitFor(() =>
      expect(text(card('.hosts-card [role="alert"]'))).toBe('Could not load the hosts.')
    );
  });
});

describe('Dashboard helpers', () => {
  it('counts down to the start', () => {
    const min = 60_000;
    expect(startsIn((24 * 60 + 17 * 60 + 5) * min)).toBe('Starts in 1 day 17 h');
    expect(startsIn(3 * 24 * 60 * min)).toBe('Starts in 3 days 0 h');
    expect(startsIn((3 * 60 + 5) * min)).toBe('Starts in 3 h 5 min');
    expect(startsIn(12 * min + 30_000)).toBe('Starts in 12 min');
    expect(startsIn(30_000)).toBe('Starts now');
  });

  it('tells how far a show on air is, also over midnight', () => {
    const late = { date: '2026-10-23', start_time: '23:00', end_time: '01:00' };
    const at = new Date('2026-10-23T22:30:00Z').getTime(); // 00:30 in Berlin
    expect(progressOf(late, at)).toEqual({ elapsed: '01:30:00', percent: 75 });
    expect(progressOf({ ...late, end_time: null }, at)).toEqual({
      elapsed: '01:30:00',
      percent: null,
    });
  });

  it('splits a span into the count tiles', () => {
    const s = 1000;
    expect(clockParts(((24 + 17) * 3600 + 17 * 60 + 50) * s)).toEqual({
      days: 1,
      hours: 17,
      minutes: 17,
      seconds: 50,
    });
    expect(clockParts(-5 * s)).toEqual({ days: 0, hours: 0, minutes: 0, seconds: 0 });
  });

  it('says Today on the episode’s day in Berlin', () => {
    // 23:30 on Fr 23.10. in UTC is already Sa 24.10. in Berlin.
    const at = new Date('2026-10-23T22:30:00Z').getTime();
    expect(dayLabel('2026-10-24', at)).toBe('Today');
    expect(dayLabel('2026-10-23', at)).toBe('Fr 23.10.');
  });

  it('orders Shows by finished episodes, then by name', () => {
    const show = (name: string, n: number, id = 1) => ({
      ...SHOWS[0],
      id,
      name,
      finished_episodes: n,
    });
    expect(
      byEpisodes([show('b', 1), show('A', 1), show('c', 3), show('d', 0)]).map((s) => s.name)
    ).toEqual(['c', 'A', 'b', 'd']);
  });
});

describe('flow', () => {
  it('Dashboard matches the flow', async () => {
    // The design's scene: another host's show is on air.
    streamActive = true;
    upcoming = [DUB_ON_AIR, ...UPCOMING];
    await mount({ render: () => [h(NavBar), h(HostDashboardPage)] });
    useAuthStore().user!.playlists = true;
    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    await vi.waitFor(() => expect(root.textContent).toContain('Listen live'));
    await expectFlow('dashboard', root);
  });
});

describe('Now playing bar at the bottom (flow screen now-playing)', () => {
  const bar = () => root.querySelector('.np-bar');
  const barText = () => text(root.querySelector('.np-text'));
  const barH = () => document.documentElement.style.getPropertyValue('--now-bar-h');
  const BRUNCH_ON_AIR = episode([
    '2026-10-23',
    '18:00',
    '20:00',
    'Brunchtime',
    'lena',
    'Live',
    'Brunchtime #31',
    50,
  ]);

  it('names the live show in the bar', async () => {
    streamActive = true;
    upcoming = [DUB_ON_AIR, ...UPCOMING];
    await mount({ render: () => h(NavBar) });
    await vi.waitFor(() => expect(barText()).toBe('On air Dub Kitchen mira 0:42 on air'));
    expect(bar()!.tagName).toBe('FOOTER');
    expect(root.querySelector('nav .np-bar')).toBeNull();
    expect(bar()!.classList.contains('live')).toBe(true);
    expect(text(bar()!.querySelector('.sr-only'))).toBe('Now playing');
    expect(barH()).toBe('52px');
    // Not clickable: the Listen live icon is its only link, and a show has no next item.
    expect(bar()!.querySelectorAll('a, button, [role="button"]')).toHaveLength(1);
    const listen = bar()!.querySelector('a.np-listen');
    expect(text(listen)).toBe('Listen live');
    expect(listen?.getAttribute('href')).toBe('https://live.moafunk.de');
    expect(listen?.getAttribute('target')).toBe('_blank');
    expect(listen?.querySelector('svg')?.getAttribute('aria-hidden')).toBe('true');
    expect(bar()!.querySelector('.np-sep')).toBeNull();
    // A click opens nothing.
    (bar() as HTMLElement).click();
    await nextTick();
    expect(root.querySelector('[role="dialog"]')).toBeNull();
  });

  it('matches the flow', async () => {
    streamActive = true;
    upcoming = [BRUNCH_ON_AIR, ...UPCOMING];
    await mount({ render: () => h(NavBar) });
    useAuthStore().user!.playlists = true;
    await vi.waitFor(() => expect(barText()).toContain('Brunchtime'));
    await expectFlow('now-playing', root);
  });

  it('shows the playlist track, and off air without Listen', async () => {
    playlist = {
      state: 'ok',
      title: 'Night Drive',
      artist: 'Kaito Mura',
      playlist: 'Dub',
      elapsed: 130,
      duration: 340,
      next: { title: 'Lost Signal', artist: 'Ana Rêve' },
    } as PlaylistStatus;
    await mount({ render: () => h(NavBar) });
    await vi.waitFor(() =>
      expect(barText()).toBe(
        'Playlist Dub Night Drive Kaito Mura 2:10 / 5:40 Next track: Lost Signal – Ana Rêve'
      )
    );
    expect(bar()!.classList.contains('playlist')).toBe(true);
    // A divider between the time and the next item, for the eye only.
    expect(bar()!.querySelector('.np-sep')?.getAttribute('aria-hidden')).toBe('true');
    expect(bar()!.querySelector('a.np-listen')).not.toBeNull();
    app!.unmount();
    expect(barH()).toBe('');
    playlist = undefined;
    root.innerHTML = '';
    await mount({ render: () => h(NavBar) });
    await vi.waitFor(() =>
      expect(barText()).toBe('Off air No show and no playlist now. Next: Brunchtime · So 12:00')
    );
    expect(bar()!.querySelector('a.np-listen')).toBeNull();
  });

  it('says Playlists down when only the backup track plays', async () => {
    playlist = { state: 'down' } as PlaylistStatus;
    await mount({ render: () => h(NavBar) });
    await vi.waitFor(() =>
      expect(barText()).toBe('Backup track The backup track plays. Playlists down')
    );
    expect(bar()!.classList.contains('down')).toBe(true);
  });

  it('is not there for guests', async () => {
    await mount({ render: () => h(NavBar) });
    useAuthStore().user = { id: 2, username: 'guest1', role: 'guest' };
    await nextTick();
    expect(bar()).toBeNull();
    expect(barH()).toBe('');
  });
});
