import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App, type VNode } from 'vue';
import { createPinia } from 'pinia';
import {
  createMemoryHistory,
  createRouter,
  RouterView,
  type RouteLocationNormalizedLoaded,
  type Router,
} from 'vue-router';
import NavBar from '@shared/components/NavBar.vue';
import type {
  AnnouncementStatus,
  BookedTime,
  LibraryTrack,
  Playlist,
  PlaylistSettings,
  PlaylistsInfo,
  PlaylistTrack,
  Rerun,
  RerunCandidate,
  ShowDetail,
  TrackItem,
  WeekRerun,
} from '../api';
import { useFlash } from '../composables/useFlash';
import { expectFlow } from '../flow/expectFlow';
import { pageKey } from '../pageKey';
import PlaylistPage from '../pages/PlaylistPage.vue';
import PlaylistSettingsPage from '../pages/PlaylistSettingsPage.vue';
import PlaylistsPage from '../pages/PlaylistsPage.vue';
import SchedulePage from '../pages/SchedulePage.vue';
import TrackLibraryPage from '../pages/TrackLibraryPage.vue';
import { useAuthStore } from '../stores/auth';

const PLAYING: PlaylistTrack = {
  title: 'Night Bus',
  artist: 'Artist A',
  song_id: 'a',
  playlist: 'Dub',
  elapsed: 134,
  duration: 336,
  jingle: null,
  next: { title: 'Slow Tide', artist: 'Artist B' },
};
const PLAYLIST_IDS: Record<string, number> = { Dub: 1, House: 2, Groove: 3 };
/** `usedIn`: "Dub · Late night" = in Dub and its variant Late night. */
const libraryTrack = (id: number, title: string, usedIn: string[]): LibraryTrack => {
  const used_in = usedIn.map((name) => {
    const [playlist, variant] = name.split(' · ');
    const variants = variant ? [variant] : [];
    return { playlist_id: PLAYLIST_IDS[playlist] ?? 9, playlist, variants };
  });
  return {
    id,
    song_id: String(id),
    title,
    artist: 'Artist A',
    length: 336,
    file: `${title}.mp3`,
    added_by: 'jens',
    added_at: '2026-12-15 23:30:00',
    unused_since: used_in.length ? null : '2026-12-16 08:00:00',
    playlists: used_in.map((u) => u.playlist),
    used_in,
    plays: 14,
    can_delete: true,
  };
};
/** sha256 of the 1-byte file "x" that drop() sends. */
const SHA_OF_X = '2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881';
const track = (id: number, title: string, artist: string, extra: Partial<TrackItem> = {}) => ({
  id,
  song_id: String.fromCharCode(96 + id),
  title,
  artist,
  length: 336,
  added_by: 'jens',
  can_remove: true,
  plays: 14,
  ...extra,
});

/** What the fake server has. A change is kept in `calls`, as "PUT /api/… {json}". */
let info: PlaylistsInfo;
let settings: PlaylistSettings;
let tracks: Record<string, TrackItem[]>;
let calls: string[];
/** Paths that answer with this error. */
let failing: Record<string, string>;
/** "DELETE /api/…" that answers 409 with this body, unless sent with force. */
let conflicts: Record<string, object>;
let library: LibraryTrack[];
/** What GET /api/library/tracks/by-sha256/:sha finds. */
let bySha: Record<string, LibraryTrack>;
/** What GET /api/booked-times answers. */
let booked: BookedTime[];
/** GET /api/reruns: the week's reruns. */
let weekReruns: WeekRerun[];
/** GET /api/series and /api/series-overview: the Shows a premiere can be of. */
let seriesList: { id: number; slug: string; name: string; cover_url: null }[];
/** GET /api/reruns/candidates: the episodes Timetable · Replay lists. */
let candidates: RerunCandidate[];
/** GET /api/shows/:id/announcements/status, per episode. */
let postStatus: Record<number, AnnouncementStatus[]>;
/** GET /api/shows/:id: more of an episode than its booked time. */
let details: Record<number, Partial<ShowDetail>>;
/** GET /api/shows/:id/reruns; else the week's reruns of the episode. */
let episodeReruns: Record<number, Rerun[]>;
/** GET /api/calendar: ask "Save this episode to your calendar?" after Book. */
let askAfterBooking: boolean;

let uploaded = 40;
let app: App | undefined;
let root: HTMLDivElement;
let router: Router;

beforeEach(() => {
  const slot = (id: number, days: number[], start: string, end: string) => ({
    id,
    playlist_id: 1,
    days,
    start,
    end,
    every: 1 as const,
    week: null,
    cut: false,
    target: 'all' as const,
    variant_ids: [],
  });
  const list = {
    shuffle: true,
    jingles: true,
    jingle_minutes: 20,
    can_delete: true,
    variants: [],
    links: [],
  };
  info = {
    state: 'ok',
    now: PLAYING,
    live: null,
    next_show: { name: 'Work Life Balance', date: '2026-12-20', start_time: '10:00' },
    playlists: [
      {
        id: 1,
        name: 'Dub',
        created_by: 'jens',
        tracks: 25,
        seconds: 7500,
        jingle_picks: [8, 9, 10],
        jingle_new: false,
        standard: false,
        // 08:12 in Berlin on the day the tests run.
        updated_at: '2026-12-16 07:12:00',
        ...list,
      },
      {
        id: 2,
        name: 'House',
        created_by: 'anton',
        tracks: 42,
        seconds: 11400,
        jingle_picks: null,
        jingle_new: true,
        standard: true,
        updated_at: '2026-12-10 10:00:00',
        ...list,
      },
    ],
    slots: [slot(1, [3], '18:00', '22:00'), slot(2, [5], '20:00', '00:00')],
    jingles: { tracks: 5, seconds: 56 },
    standard_variants: [],
  };
  settings = {
    standard: 2,
    shuffle: true,
    jingles: true,
    jingle_minutes: 20,
    fade: 2,
    same_loudness: true,
    artist_minutes: 60,
    standard_variants: [],
  };
  tracks = {
    1: [track(1, 'Night Bus', 'Artist A'), track(2, 'Slow Tide', 'Artist B')],
    jingles: [
      track(8, 'Moafunk ID 1', '', { length: 8 }),
      track(9, 'Moafunk ID 2', '', { length: 11 }),
      track(10, 'You hear Moafunk Radio', '', { length: 6 }),
      track(11, 'Brunchtime every Sunday', '', { length: 22 }),
      track(12, 'Live from Moabit', '', { length: 9 }),
    ],
  };
  calls = [];
  failing = {};
  conflicts = {};
  uploaded = 40;
  bySha = {};
  booked = [{ id: 70, date: '2026-12-20', start_time: '10:00', end_time: '12:00', name: 'WLB' }];
  weekReruns = [];
  seriesList = ['Brunchtime', 'Night Bus Radio', 'Sunday Service', 'Dub Diaries'].map(
    (name, i) => ({ id: i + 1, slug: name.toLowerCase().replace(/ /g, '-'), name, cover_url: null })
  );
  candidates = [];
  postStatus = {};
  details = {};
  episodeReruns = {};
  askAfterBooking = true;
  library = [
    libraryTrack(1, 'Night Bus', ['Dub · Late night', 'Groove']),
    libraryTrack(2, 'Slow Tide', ['Dub']),
    libraryTrack(5, 'Old Demo', []),
  ];
  useFlash().clear();
  // Node's own localStorage hides jsdom's: give the page a fresh one.
  const items = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => items.get(k) ?? null,
    setItem: (k: string, v: string) => void items.set(k, v),
  });
  root = document.createElement('div');
  document.body.appendChild(root);
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date('2026-12-16T19:24:00Z'));
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init?: RequestInit) => {
      const method = init?.method ?? 'GET';
      const path = url.split('?')[0];
      if (method !== 'GET')
        calls.push(
          [
            method,
            path + (url.includes('force=true') ? '?force=true' : ''),
            typeof init?.body === 'string' ? init.body : '',
          ]
            .join(' ')
            .trim()
        );
      if (failing[path]) return Response.json({ error: failing[path] }, { status: 400 });
      const conflict = conflicts[`${method} ${path}`];
      if (conflict && !url.includes('force=true')) return Response.json(conflict, { status: 409 });
      if (method === 'POST' && path.endsWith('/library-tracks'))
        return Response.json({ added: [5], skipped: [] });
      if (method === 'POST' && path.endsWith('/tracks'))
        return Response.json({ added: true, track_id: uploaded++ });
      if (method === 'POST' && /\/(variants|links)$/.test(path))
        return Response.json({ id: 30 }, { status: 201 });
      if (method === 'POST' && path === '/api/playlists')
        return Response.json({ id: 7 }, { status: 201 });
      if (method === 'POST' && /^\/api\/series\/[\w-]+\/episodes$/.test(path)) {
        const slot = JSON.parse(String(init!.body));
        booked.push({ id: 80, ...slot, name: 'Night Bus Radio', mine: true });
        return Response.json({ id: 80, ...slot }, { status: 201 });
      }
      if (method === 'POST' && path.endsWith('/share'))
        return Response.json({ id: 31 }, { status: 201 });
      if (method !== 'GET') return new Response(null, { status: 204 });
      if (path === '/api/reruns') return Response.json({ reruns: weekReruns });
      if (path === '/api/reruns/candidates') return Response.json({ episodes: candidates });
      if (path === '/api/calendar')
        return Response.json({
          feed_url: 'https://x/feed.ics',
          ask_after_booking: askAfterBooking,
        });
      if (path === '/api/shows/80') {
        const b = booked.find((t) => t.id === 80)!;
        return Response.json({ ...b, title: 'Night Bus Radio #3', series_name: b.name });
      }
      const episode = Number(path.match(/^\/api\/shows\/(\d+)$/)?.[1]);
      if (episode) {
        const b = booked.find((t) => t.id === episode);
        const title = b?.title ?? weekReruns.find((r) => r.show_id === episode)?.title;
        return Response.json({ id: episode, title, ...details[episode] });
      }
      const again = Number(path.match(/^\/api\/shows\/(\d+)\/reruns$/)?.[1]);
      if (again) {
        const reruns = episodeReruns[again] ?? weekReruns.filter((r) => r.show_id === again);
        return Response.json({ can_edit: true, can_add: true, reruns, free: [] });
      }
      const posts = path.match(/^\/api\/shows\/(\d+)\/announcements\/status$/)?.[1];
      if (posts) return Response.json(postStatus[Number(posts)] ?? []);
      if (path === '/api/series' || path === '/api/series-overview')
        return Response.json({ series: seriesList });
      if (path === '/api/playlists') return Response.json(info);
      if (path === '/api/playlists/settings') return Response.json(settings);
      const sha = path.match(/^\/api\/library\/tracks\/by-sha256\/(\w+)$/)?.[1];
      if (sha) return Response.json({ track: bySha[sha] ?? null });
      if (path === '/api/library/tracks') {
        const q = new URL(url, 'http://x').searchParams;
        const word = q.get('q')!.toLowerCase();
        const found = library.filter(
          (t) =>
            (q.get('in_no_playlist') !== 'true' || !t.playlists.length) &&
            `${t.title} ${t.artist}`.toLowerCase().includes(word)
        );
        return Response.json({ tracks: found, page: 1, pages: 1, total: found.length });
      }
      if (path === '/api/booked-times') {
        // Like the API: at most 62 days.
        const q = new URL(url, 'http://x').searchParams;
        const days = (Date.parse(q.get('to')!) - Date.parse(q.get('from')!)) / 86_400_000;
        if (!(days >= 0 && days <= 62)) return new Response(null, { status: 400 });
        return Response.json({ times: booked });
      }
      const owner = path.match(/^\/api\/playlists\/(\w+)\/tracks$/)?.[1];
      if (owner) return Response.json({ tracks: tracks[owner] ?? [] });
      throw new Error(`Unexpected API request: ${url}`);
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

async function settle() {
  for (let i = 0; i < 8; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
}

async function open(path: string, nav = false, role: 'host' | 'admin' = 'host', playlists = true) {
  router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/playlists', name: 'playlists', component: PlaylistsPage },
      { path: '/timetable', name: 'schedule', component: SchedulePage },
      { path: '/playlists/week', redirect: '/timetable' },
      { path: '/playlists/jingles', redirect: '/playlists' },
      { path: '/playlists/:id(\\d+)', name: 'playlist', component: PlaylistPage },
      { path: '/playlists/:id(\\d+)/when', name: 'playlist-when', component: PlaylistPage },
      { path: '/playlists/:id(\\d+)/jingles', name: 'playlist-jingles', component: PlaylistPage },
      {
        path: '/playlist-settings',
        name: 'admin-playlist-settings',
        component: PlaylistSettingsPage,
      },
      { path: '/track-library', name: 'admin-track-library', component: TrackLibraryPage },
      { path: '/shows/:id(\\d+)', name: 'show-detail', component: { render: () => h('div') } },
      { path: '/:rest(.*)', component: { render: () => h('div') } },
    ],
  });
  const pinia = createPinia();
  app = createApp({
    render: () =>
      h('div', [
        nav ? h(NavBar) : null,
        // As in App.vue.
        h(RouterView, null, {
          default: ({
            Component,
            route,
          }: {
            Component?: VNode;
            route: RouteLocationNormalizedLoaded;
          }) => Component && h(Component, { key: pageKey(route) }),
        }),
      ]),
  });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = {
    id: 1,
    username: role === 'host' ? 'lena' : 'anton',
    role,
    playlists,
  };
  await router.push(path);
  app.mount(root);
  await settle();
}

const text = (el: Element | null | undefined) =>
  (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]');
/** A button by its name, in the popup when one is open. */
function button(name: string, within: ParentNode = dialog() ?? root): HTMLButtonElement {
  const found = [...within.querySelectorAll('button')].find(
    (b) => (b.getAttribute('aria-label') ?? text(b)) === name
  );
  if (!found) throw new Error(`No button "${name}"`);
  return found;
}
async function click(name: string, within?: ParentNode) {
  button(name, within).click();
  await settle();
}
async function type(el: HTMLInputElement | HTMLSelectElement, value: string, event = 'input') {
  el.value = value;
  el.dispatchEvent(new Event(event));
  await settle();
}
/** Clicks the checkbox of a label on the page. */
async function check(name: string) {
  const label = [...root.querySelectorAll('label')].find((l) => text(l) === name);
  if (!label) throw new Error(`No checkbox "${name}"`);
  label.querySelector('input')!.click();
  await settle();
}
/** Clicks the radio of a label in the popup, else on the page. */
async function choose(name: string) {
  const label = [...(dialog() ?? root).querySelectorAll('label')].find((l) => text(l) === name);
  if (!label) throw new Error(`No choice "${name}"`);
  label.querySelector('input')!.click();
  await settle();
}
async function drop(...names: string[]) {
  const event = new Event('drop') as Event & { dataTransfer: unknown };
  // jsdom's File has no arrayBuffer(); browsers have it.
  const file = (n: string) =>
    Object.assign(new File(['x'], n), {
      arrayBuffer: async () => new TextEncoder().encode('x').buffer,
    });
  event.dataTransfer = { files: names.map(file) };
  // The Jingles tab takes files anywhere on its table.
  (document.querySelector('.drop') ??
    document.querySelector('[data-tour="pl-jingles-all"]'))!.dispatchEvent(event);
  await settle();
}

type Variant = Playlist['variants'][number];
const variant = (id: number, name: string, n: number): Variant => ({
  id,
  name,
  tracks: n,
  seconds: n * 300,
  created_by: 'jens',
  can_edit: true,
  shuffle: true,
});
/** Dub has 3 variants and links House · Warm-up; Groove links Dub · Late night. */
function withVariants() {
  const [dub, house] = info.playlists;
  Object.assign(dub, {
    tracks: 29,
    seconds: 8700,
    variants: [
      variant(11, 'Late night', 9),
      variant(12, 'Warm-up', 7),
      variant(13, 'Peak time', 6),
    ],
    links: [
      {
        id: 21,
        source_playlist_id: 2,
        source_variant_id: 14,
        name: 'House · Warm-up',
        tracks: 4,
        can_remove: true,
      },
    ],
  });
  Object.assign(house, { tracks: 8, seconds: 2400, variants: [variant(14, 'Warm-up', 4)] });
  info.playlists.push({
    ...house,
    id: 3,
    name: 'Groove',
    standard: false,
    tracks: 30,
    variants: [],
    links: [
      {
        id: 22,
        source_playlist_id: 1,
        source_variant_id: 11,
        name: 'Dub · Late night',
        tracks: 9,
        can_remove: true,
      },
    ],
  });
  info.slots[1] = { ...info.slots[1], target: 'variants', variant_ids: [11, 13] };
  info.slots.push({
    ...info.slots[0],
    id: 3,
    days: [4],
    start: '12:00',
    end: '16:00',
    target: 'random',
    variant_ids: [11, 12],
    picks: { '2026-12-17': 11 },
  });
  tracks[1] = [
    track(1, 'Night Bus', 'Artist A', { variants: [11, 12] }),
    track(2, 'Slow Tide', 'Artist B'),
    track(30, 'Warm Air', 'Artist H', {
      source: { link_id: 21, from: 'House · Warm-up' },
      can_remove: false,
      variants: [11],
    }),
  ];
}
/** Jazz plays Mo 12:00–15:00 every week; the live show UNHEARD cuts into Dub on Mi 19:00–21:00. */
function withJazz() {
  const house = info.playlists[1];
  info.playlists.push({ ...house, id: 4, name: 'Jazz', standard: false, variants: [], links: [] });
  info.slots.push({
    ...info.slots[0],
    id: 9,
    playlist_id: 4,
    days: [1],
    start: '12:00',
    end: '15:00',
  });
  booked = [
    { id: 71, date: '2026-12-16', start_time: '19:00', end_time: '21:00', name: 'UNHEARD' },
  ];
}
const JAZZ = 'Playlist: Jazz, Mo 12:00–15:00';
/** No one uses a variant of Dub, and no one links Dub. */
function unused() {
  info.slots = [info.slots[0]];
  info.playlists.pop();
}
/** The tabs of a playlist with their facts. */
const tabTexts = () => [...root.querySelectorAll('.pl-tabs a')].map(text);
const rowsText = () =>
  [...root.querySelectorAll('tbody tr:not(.link-head) .track-title')].map((t) =>
    text(t).replace('Playing now', '')
  );
/** The open popup without its tabs and buttons: the part one tab shows. */
function panel(): Element[] {
  const body = (dialog()!.cloneNode(true) as Element).querySelector('.ways')!.parentElement!;
  return [...body.children].filter((e) => !e.matches('.ways, .pl-actions'));
}

const rerunOf = (number: number, date: string, start: string, state: 'aired' | 'planned') => ({
  id: 100 + number,
  number,
  starts_at: `${date}T12:00:00Z`,
  ends_at: `${date}T14:00:00Z`,
  date,
  start_time: start,
  end_time: start,
  state,
  kind: 'day' as const,
  set_by_host: false,
  reason: null,
  ...(state === 'planned' ? { fit: { end_time: '20:00', cut: false } } : {}),
});
const aired = (n: number) => rerunOf(n, '2026-12-14', '13:00', 'aired');
const planned = (n: number, date: string, start: string) => rerunOf(n, date, start, 'planned');
/** An episode of Timetable · Replay; by default a new rerun fits at the hour. */
const candidate = (
  title: string,
  date: string,
  minutes: number,
  extra: Partial<RerunCandidate> = {}
): RerunCandidate => ({
  show_id: Number(title.split('#')[1]),
  name: 'Brunchtime',
  title,
  date,
  start_time: '12:00',
  end_time: '14:00',
  minutes,
  cover_srcset: null,
  after: false,
  can_add: true,
  fit: { end_time: '20:00', cut: false },
  reruns: [],
  ...extra,
});

describe('flow screens', () => {
  it('shows Playlists, and the nav item', async () => {
    // The flow shows Dub with 3 variants, House in order and without jingles.
    info.playlists[0].variants = [
      variant(11, 'Late night', 9),
      variant(12, 'Warm-up', 7),
      variant(13, 'Peak time', 6),
    ];
    Object.assign(info.playlists[1], { shuffle: false, jingles: false });
    await open('/playlists', true);
    await expectFlow('playlists', root);
  });

  it('shows one playlist with its variants and a link', async () => {
    withVariants();
    await open('/playlists/1', true);
    await click('Late night · 9');
    const line = root.querySelector('.variant-line')!.cloneNode(true);
    await click('All tracks · 29');
    const page = root.cloneNode(true) as Element;
    page.querySelector('[data-tour="pl-tracks"]')!.append(line);
    await expectFlow('playlist', page);
  });

  it('shows When it plays with the week of the Timetable', async () => {
    withVariants();
    withJazz();
    booked = [];
    await open('/playlists/1/when', true);
    const page = root.cloneNode(true) as Element;
    // Free hours are in the flow notes only.
    page.querySelectorAll('button[aria-label^="Standard: "]').forEach((b) => b.remove());
    await expectFlow('playlist-when', page);
  });

  it('loads the booked shows in every week', async () => {
    withJazz();
    await open('/playlists/1/when');
    for (let i = 0; i < 12; i++) {
      expect(text(root)).not.toContain('Could not load the booked shows');
      await click('Next week');
    }
    expect(text(root)).not.toContain('Could not load the booked shows');
  });

  it('shows Taken by for a playlist', async () => {
    withVariants();
    withJazz();
    await open('/playlists/1/when');
    await click(JAZZ);
    const popup = dialog()!;
    await expectFlow('playlist-taken', popup);
  });

  const brunchtime: BookedTime = {
    id: 71,
    date: '2026-12-17',
    start_time: '12:00',
    end_time: '14:00',
    name: 'Brunchtime',
    title: 'Brunchtime #31',
    mode_label: 'Live',
    hosts: ['lena', 'phil'],
    mine: true,
  };
  const nightBus: WeekRerun = {
    id: 6,
    number: 1,
    starts_at: '2026-12-18T13:00:00Z',
    ends_at: '2026-12-18T16:00:00Z',
    date: '2026-12-18',
    start_time: '14:00',
    end_time: '17:00',
    state: 'planned',
    kind: 'day',
    set_by_host: false,
    reason: null,
    show_id: 43,
    total: 2,
    name: 'Night Bus Radio',
    title: 'Night Bus Radio #8',
    mine: true,
    first: {
      date: '2026-12-16',
      start_time: '12:00',
      end_time: '15:00',
      mode: 'live',
      mode_label: 'Live',
    },
  };

  it('shows the Schedule with variants and a random variant', async () => {
    withVariants();
    booked = [...booked, brunchtime];
    weekReruns = [nightBus];
    episodeReruns[71] = [planned(1, '2026-12-18', '14:00'), planned(2, '2026-12-22', '01:00')];
    postStatus[71] = [
      {
        slot: 'pre',
        channel: 'instagram',
        state: 'scheduled',
        scheduled_at: '2026-12-16T11:00:00Z',
        sent_at: null,
        permalink: null,
      },
    ];
    episodeReruns[43] = [nightBus, planned(2, '2026-12-21', '00:00')];
    details[43] = { soundcloud_url: 'https://soundcloud.com/x', recording_edited_seconds: 10680 };
    await open('/timetable', true);
    // The card shows one thing at a time: Plan this hour, then each card of the flow.
    await click('Standard: House, Do 16:00–00:00');
    const states: Node[] = [root.querySelector('.plan-hour')!.cloneNode(true)];
    const page = root.cloneNode(true) as Element;
    // Each card at the clock of the flow's example.
    const cardAt = async (time: string, block: string) => {
      app!.unmount();
      vi.setSystemTime(new Date(time));
      await open('/timetable', true);
      await click(block);
      states.push(...[...card().children].map((c) => c.cloneNode(true)));
    };
    await cardAt('2026-12-15T10:00:00Z', 'Episode: Brunchtime, Do 12:00–14:00');
    await cardAt('2026-12-17T10:00:00Z', 'Replay: Night Bus Radio, Fr 14:00–17:00');
    // Dub · Late night plays now, its only time this week.
    booked = booked.filter((t) => t !== brunchtime);
    const [dub] = info.playlists;
    Object.assign(dub, { tracks: 16, seconds: 4740 });
    dub.variants[0].seconds = 2460;
    info.slots = [
      {
        ...info.slots[0],
        days: [4],
        start: '12:00',
        end: '16:00',
        target: 'variants',
        variant_ids: [11],
      },
    ];
    await cardAt('2026-12-17T12:10:00Z', 'Playlist: Dub · Late night, Do 12:00–16:00');
    page.querySelector('.side [aria-live]')!.replaceChildren(...states);
    await expectFlow('schedule', page);
  });

  it('shows Timetable · Edit episode time', async () => {
    booked = [...booked, { ...brunchtime, start_time: '18:00', end_time: '20:00' }];
    postStatus[71] = [
      {
        slot: 'pre',
        channel: 'instagram',
        state: 'scheduled',
        scheduled_at: '2026-12-16T17:00:00Z',
        sent_at: null,
        permalink: null,
      },
      {
        slot: 'post',
        channel: 'instagram',
        state: 'scheduled',
        scheduled_at: '2026-12-19T11:00:00Z',
        sent_at: null,
        permalink: null,
      },
    ];
    await open('/timetable');
    await click('Episode: Brunchtime, Do 18:00–20:00');
    await click('Edit', card());
    const date = card().querySelector<HTMLInputElement>('input[type="date"]')!;
    date.value = '2026-12-18';
    date.dispatchEvent(new Event('change'));
    await settle();
    const plan = card();
    await expectFlow('schedule-edit-premiere', plan);
  });

  it('shows Timetable · Edit replay', async () => {
    weekReruns = [nightBus];
    candidates = [
      candidate('Night Bus Radio #8', '2026-12-16', 180, {
        show_id: 43,
        name: 'Night Bus Radio',
        can_add: false,
        reruns: [{ ...nightBus, fit: { end_time: '17:00', cut: false } }],
      }),
    ];
    await open('/timetable');
    await click('Replay: Night Bus Radio, Fr 14:00–17:00');
    await click('Edit', card());
    const plan = card();
    await expectFlow('schedule-edit-rerun', plan);
  });

  it('shows Timetable · Edit playlist time', async () => {
    const [dub, house] = info.playlists;
    Object.assign(dub, {
      tracks: 16,
      variants: [variant(11, 'Late night', 4), variant(13, 'Peak time', 12)],
    });
    info.playlists.push(
      { ...house, id: 4, name: 'Ambient', standard: false },
      { ...house, id: 5, name: 'Disco Edits', standard: false }
    );
    info.slots[0].days = [4];
    await open('/timetable');
    await click('Playlist: Dub, Do 18:00–22:00');
    await click('Edit', card());
    const plan = card();
    await expectFlow('schedule-edit-playlist', plan);
  });

  /** Do 17.12. 18:00 is free until 00:00, as in the flow. */
  const freeDo = () =>
    info.slots.push({ ...info.slots[0], id: 3, days: [4], start: '12:00', end: '18:00' });
  const card = () => root.querySelector<HTMLElement>('.side [aria-live]')!;

  it('shows Timetable · Episode', async () => {
    freeDo();
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Episode', card());
    const plan = card();
    await expectFlow('schedule-premiere', plan);
  });

  it('shows Timetable · Replay', async () => {
    freeDo();
    candidates = [
      candidate('Brunchtime #31', '2026-12-13', 120, { can_add: true, reruns: [aired(1)] }),
      candidate('Sunday Service #12', '2026-12-12', 480, {
        name: 'Sunday Service',
        fit: { end_time: '00:00', cut: true },
      }),
      candidate('Brunchtime #30', '2026-12-06', 120, {
        can_add: false,
        reruns: [aired(1), planned(2, '2026-12-21', '13:00')],
      }),
      candidate('Night Bus Radio #8', '2026-12-16', 180, {
        name: 'Night Bus Radio',
        can_add: false,
        reruns: [planned(1, '2026-12-18', '14:00'), planned(2, '2026-12-22', '00:00')],
      }),
      candidate('Night Bus Radio #9', '2026-12-20', 180, { name: 'Night Bus Radio', after: true }),
      candidate('Brunchtime #29', '2026-11-29', 120, {
        can_add: false,
        reruns: [aired(1), aired(2)],
      }),
    ];
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Replay', card());
    await click('Brunchtime #31 · So 13.12. · 2 h Becomes replay 2.', card());
    const plan = card();
    await expectFlow('schedule-rerun', plan);
  });

  it('shows Timetable · Playlist', async () => {
    freeDo();
    const [dub, house] = info.playlists;
    Object.assign(dub, {
      tracks: 16,
      variants: [variant(11, 'Late night', 4), variant(13, 'Peak time', 12)],
    });
    info.playlists.push(
      { ...house, id: 4, name: 'Ambient', standard: false },
      { ...house, id: 5, name: 'Disco Edits', standard: false }
    );
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Playlist', card());
    const list = card();
    await expectFlow('schedule-playlist', list);
    await click('Dub', card());
    const plan = card();
    await expectFlow('schedule-playlist-time', plan);
  });

  it('shows Add tracks with its three tabs', async () => {
    withVariants();
    library.push(
      { ...libraryTrack(6, 'Night Shift', ['Techno']), artist: 'Artist N', length: 380 },
      { ...libraryTrack(7, 'Nightjar', []), artist: 'Artist O', length: 281 }
    );
    await open('/playlists/1');
    await click('Add tracks');
    const popup = dialog()!.cloneNode(true) as Element;
    await click('From library');
    await click('Late night');
    await type(dialog()!.querySelector('input')!, 'night');
    await vi.waitFor(() => expect(dialog()!.querySelectorAll('.found li')).toHaveLength(3), 2000);
    const fromLibrary = panel();
    await click('Link');
    const actions = popup.querySelector('.pl-actions')!;
    actions.before(...fromLibrary, ...panel());
    await expectFlow('playlist-add', popup);
  });

  it('shows the popup to delete a variant', async () => {
    withVariants();
    unused();
    await open('/playlists/1');
    await click('Late night · 9');
    await click('Delete Late night');
    const popup = dialog()!;
    await expectFlow('playlist-variant-delete', popup);
  });

  it('shows the track library', async () => {
    library.push(libraryTrack(8, 'Test Tone', []), libraryTrack(9, 'Click', []));
    await open('/track-library', true, 'admin');
    await click('Not used');
    const deleteAll = button('Delete all 3').cloneNode(true);
    await click('All');
    const page = root.cloneNode(true) as Element;
    page.querySelector('.filter')!.after(deleteAll);
    await expectFlow('admin-track-library', page);
  });

  it('shows Playlist settings, and the admin menu', async () => {
    await open('/playlist-settings', true, 'admin');
    await expectFlow('admin-playlist-settings', root);
  });

  it('shows the Jingles tab of one playlist', async () => {
    withVariants();
    await open('/playlists/1/jingles', true);
    await expectFlow('playlist-jingles', root);
  });

  it('shows the popups', async () => {
    let popup: HTMLElement;
    await open('/playlists');
    await click('New playlist');
    popup = dialog()!;
    await expectFlow('playlist-new', popup);
    app!.unmount();

    withVariants();
    await open('/playlists/1');
    await click('Remove Night Bus');
    popup = dialog()!;
    await expectFlow('playlist-remove-track', popup);
    await click('Cancel');
    app!.unmount();

    info.playlists.pop(); // Groove: a link would block the delete.
    await open('/playlists/1');
    await click('Edit');
    popup = dialog()!;
    await expectFlow('playlist-edit', popup);
    await click('Delete playlist');
    popup = dialog()!;
    await expectFlow('playlist-delete', popup);
    await click('Cancel');
  });

  it('shows the card for a new time on When it plays', async () => {
    info.slots.push({ ...info.slots[0], id: 3, days: [4], start: '12:00', end: '18:00' });
    Object.assign(info.playlists[0], {
      tracks: 16,
      variants: [variant(11, 'Late night', 4), variant(13, 'Peak time', 12)],
    });
    await open('/playlists/1/when');
    await click('Standard: House, Do 18:00–00:00');
    const side = root.querySelector('.side')!;
    await expectFlow('playlist-slot', side);
  });
});

describe('nav', () => {
  it('has Playlists only where the server has them', async () => {
    await open('/playlists', true);
    const links = () => [...root.querySelectorAll('.nav-links a')].map(text);
    expect(links()).toEqual(['Dashboard', 'Timetable', 'Shows', 'Playlists']);
    useAuthStore().user = { id: 1, username: 'lena', role: 'host', playlists: false };
    await settle();
    expect(links()).toEqual(['Dashboard', 'Timetable', 'Shows']);
  });
});

describe('Playlists', () => {
  const card = (name: string) => root.querySelector(`section[aria-label="${name}"]`)!;

  it('starts with All playlists: no tabs, no Now strip, cards three per row', async () => {
    await open('/playlists');
    expect(root.querySelector('h1')!.className).toBe('sr-only');
    expect(root.querySelector('.pl-tabs, .now-strip, .today')).toBeNull();
    expect(() => button('Skip track')).toThrow();
    expect(root.querySelector('.grid')!.children).toHaveLength(2);
    expect(card('Dub').querySelector('svg.pattern-cover')).not.toBeNull();
  });

  it('says on a card how it plays, what it has and this week', async () => {
    info.playlists[0].variants = [variant(11, 'Late night', 9), variant(12, 'Warm-up', 7)];
    Object.assign(info.playlists[1], { shuffle: false, jingles: false, tracks: 0, seconds: 0 });
    await open('/playlists');
    const facts = (name: string) =>
      [...card(name).querySelectorAll('.facts > div')].map((row) => text(row));
    expect(text(card('Dub').querySelector('.count'))).toBe('Shuffle · jingles every 20 min');
    expect(text(card('Dub').querySelector('.tags'))).toBe('Playing now');
    expect(facts('Dub')).toEqual([
      'Tracks25',
      'Duration2 h 05 min',
      'Variants2',
      'This week2 times · 8 h',
      'Last updatedToday, 08:12',
    ]);
    expect(text(card('House').querySelector('.count'))).toBe('In order · no jingles');
    expect(text(card('House').querySelector('.tags'))).toBe('Standard');
    expect(facts('House')).toEqual([
      'Tracks0',
      'Duration0 min',
      'Variants0',
      'This weekNot this week',
      'Last updated6 days ago',
    ]);
    expect(text(card('Dub'))).not.toContain('jens');
    expect(root.querySelector('.pl-item [role="switch"]')).toBeNull();
  });

  it('sorts the cards by a row, newest change first at the start', async () => {
    info.playlists.push({ ...info.playlists[1], id: 3, name: 'Ambient', standard: false });
    Object.assign(info.playlists[2], { tracks: 25, updated_at: '2026-12-01 09:00:00' });
    await open('/playlists');
    const order = () =>
      [...root.querySelectorAll('.pl-item')].map((c) => c.getAttribute('aria-label'));
    const sortBy = root.querySelector<HTMLSelectElement>('.sort select')!;
    expect(sortBy.value).toBe('updated');
    expect(order()).toEqual(['Dub', 'House', 'Ambient']);
    await click('Descending');
    expect(order()).toEqual(['Ambient', 'House', 'Dub']);

    // Same values by name, in both directions.
    await type(sortBy, 'tracks', 'change');
    expect(order()).toEqual(['Ambient', 'Dub', 'House']);
    await click('Ascending');
    expect(order()).toEqual(['House', 'Ambient', 'Dub']);
    await type(sortBy, 'week', 'change');
    expect(order()).toEqual(['Dub', 'Ambient', 'House']);
  });

  it('opens Add tracks and Book schedule from a card, once', async () => {
    await open('/playlists');
    await click('Add tracks', card('Dub'));
    expect(router.currentRoute.value.name).toBe('playlist');
    expect(router.currentRoute.value.params.id).toBe(String(info.playlists[0].id));
    expect(router.currentRoute.value.query).toEqual({});
    expect(text(dialog()!.querySelector('.modal-title'))).toBe('Add tracks to Dub');
    await click('Close');
    await router.push('/playlists');
    await settle();
    await click('Book schedule', card('House'));
    expect(router.currentRoute.value.name).toBe('playlist-when');
    expect(router.currentRoute.value.params.id).toBe(String(info.playlists[1].id));
    expect(router.currentRoute.value.query).toEqual({});
    // Its page says which playlist it is: no list, no ‹ Back, no cover.
    expect(dialog()).toBeNull();
    const side = root.querySelector('.side')!;
    expect(text(side.querySelector('h2'))).toBe('Plan this hour');
    expect(() => button('‹ Back')).toThrow();
    expect(side.querySelector('.pattern-cover')).toBeNull();
    expect(text(side)).toContain('Repeat');
  });

  it('opens the playlist from the rest of the card', async () => {
    await open('/playlists');
    card('Dub').querySelector<HTMLAnchorElement>('.name-link')!.click();
    await settle();
    expect(router.currentRoute.value.name).toBe('playlist');
    expect(dialog()).toBeNull();
  });

  it('makes a playlist and opens it, a used name is refused', async () => {
    await open('/playlists');
    await click('New playlist');
    const name = dialog()!.querySelector('input')!;
    expect(button('Create playlist').disabled).toBe(true);
    await type(name, ' dub ');
    expect(text(dialog())).toContain('This name is taken.');
    expect(button('Create playlist').disabled).toBe(true);
    await type(name, 'Late Night ');
    button('Create playlist').click();
    await settle();
    expect(calls).toEqual(['POST /api/playlists {"name":"Late Night"}']);
    expect(router.currentRoute.value.path).toBe('/playlists/7');
  });

  it('greys New playlist while the playlists are down', async () => {
    info.state = 'down';
    info.now = null;
    await open('/playlists');
    expect(button('New playlist').disabled).toBe(true);
    expect(button('Add tracks', card('Dub')).disabled).toBe(false);
  });

  it('asks for the first playlist', async () => {
    info.playlists = [];
    info.slots = [];
    await open('/playlists');
    expect(text(root)).toContain('No playlist yet');
    expect(button('New playlist').disabled).toBe(false);
  });
});

describe('one playlist', () => {
  it('marks the track that plays', async () => {
    await open('/playlists/1');
    expect(text(root.querySelector('.pl-head'))).toContain('Playing now');
    expect(tabTexts()[1]).toBe('When it plays · 2× a week · 8 h · On air until 22:00 · All tracks');
    expect(text(root.querySelector('tr.now'))).toContain('Night Bus');
  });

  it('uploads files one after another in Add tracks and names the one that failed', async () => {
    await open('/playlists/1');
    await click('Add tracks');
    failing['/api/playlists/1/tracks'] = 'notes.mp3 has no music we can play. It was not added.';
    await drop('notes.mp3', 'cover.jpg');
    const notes = () => [...dialog()!.querySelectorAll('.uploads li')].map(text);
    expect(notes()).toEqual([
      '!notes.mp3notes.mp3 has no music we can play. It was not added.',
      '!cover.jpgNot an audio file. Skipped.',
    ]);
    failing = {};
    calls = [];
    tracks[1].push(track(40, 'One', ''), track(41, 'Two', 'Artist B'));
    info.playlists[0].tracks = 4;
    await drop('one.mp3', 'two.mp3');
    expect(calls).toEqual(['POST /api/playlists/1/tracks', 'POST /api/playlists/1/tracks']);
    expect(notes().slice(2)).toEqual([
      '✓one.mp3Added · 5:36 · One',
      '✓two.mp3Added · 5:36 · Two · Artist B',
    ]);
    await click('Done');
    expect(root.querySelectorAll('tbody tr')).toHaveLength(4);
  });

  it('removes a track after asking; × only shows for who may', async () => {
    tracks[1][1].can_remove = false;
    await open('/playlists/1');
    expect(() => button('Remove Slow Tide')).toThrow();
    await click('Remove Night Bus');
    expect(calls).toEqual([]);
    await click('Remove');
    expect(calls).toEqual(['DELETE /api/playlists/1/tracks/1']);
    expect(dialog()).toBeNull();
    expect(root.querySelectorAll('tbody tr')).toHaveLength(1);
  });

  it('sorts with the arrow keys only while shuffle is off', async () => {
    await open('/playlists/1');
    expect(root.querySelector('.grip')).toBeNull();
    app!.unmount();
    info.playlists[0].shuffle = false;
    await open('/playlists/1');
    const handle = button('Move Slow Tide');
    handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp' }));
    await settle();
    expect([...root.querySelectorAll('.track-title')].map(text)[0]).toBe('Slow Tide');
    await vi.waitFor(
      () => expect(calls).toEqual(['PUT /api/playlists/1/order {"tracks":[2,1]}']),
      2000
    );
  });

  it('saves the order when the page closes before the pause is over', async () => {
    info.playlists[0].shuffle = false;
    await open('/playlists/1');
    button('Move Night Bus').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown' }));
    app!.unmount();
    await settle();
    expect(calls).toEqual(['PUT /api/playlists/1/order {"tracks":[2,1]}']);
  });

  it('has a Shuffle per tab that acts at once', async () => {
    withVariants();
    info.playlists[0].variants[0].shuffle = false;
    await open('/playlists/1');
    const line = () => text(root.querySelector('.shuffle-text'));
    expect(line()).toBe(
      'All tracks: tracks are mixed. Each track plays once before it starts again.'
    );
    expect(button('Shuffle in All tracks').getAttribute('aria-checked')).toBe('true');
    // A tab that shuffles shows the shuffle icon: all but Late night.
    expect(
      [...root.querySelectorAll('[role="tab"]')].filter((t) => t.querySelector('svg')).map(text)
    ).toEqual(['All tracks · 29', 'Warm-up · 7', 'Peak time · 6']);
    await click('Late night · 9');
    expect(line()).toBe('Late night: tracks play in the order of All tracks.');
    expect(root.querySelector('.number')).not.toBeNull();
    expect(root.querySelector('.grip')).toBeNull();
    await click('Shuffle in Late night');
    failing['/api/playlists/1'] = 'The playlists are down.';
    await click('All tracks · 29');
    await click('Shuffle in All tracks');
    expect(calls).toEqual([
      'PUT /api/playlist-variants/11 {"shuffle":true}',
      'PUT /api/playlists/1 {"shuffle":false}',
    ]);
    expect(useFlash().messages.value.map((m) => m.message)).toEqual(['The playlists are down.']);
  });

  it('names the playlist in one row: the same cover as on Playlists, no switches', async () => {
    await open('/playlists');
    const cover = root.querySelector('[aria-label="Dub"] .pattern-cover')!.innerHTML;
    app!.unmount();
    await open('/playlists/1');
    const head = root.querySelector('.pl-head')!;
    expect(head.querySelector('.pattern-cover')!.innerHTML).toBe(cover);
    expect(text(head.querySelector('.pl-name p'))).toBe('Updated today, 08:12');
    expect(head.querySelector('[role="switch"]')).toBeNull();
    app!.unmount();
    await open('/playlists/2');
    expect(text(root.querySelector('.pl-head .pl-tag'))).toBe('Standard');
  });

  it('sets the minutes, the ticks and new jingles of a playlist at once', async () => {
    await open('/playlists/1/jingles');
    expect(text(root.querySelector('.head-text'))).toBe('3 of 5 play here · one after 20 min');
    expect(text(root)).toContain('Jingles play while Dub plays.');
    expect(text(root)).toContain('Only uploads made here get a tick.');
    await click('More minutes between jingles');
    await check('Brunchtime every Sunday');
    await check('Moafunk ID 1');
    await check('Pick all jingles');
    await check('Tick new jingles here by themselves');
    await click('Jingles in Dub');
    const set = (minutes: number, picks: number[] | null, isNew: boolean) =>
      `PUT /api/playlists/1 {"jingle_set":{"jingle_minutes":${minutes},"jingle_picks":${JSON.stringify(picks)},"jingle_new":${isNew}}}`;
    expect(calls).toEqual([
      set(25, [8, 9, 10], false),
      set(20, [8, 9, 10, 11], false),
      set(20, [9, 10], false),
      set(20, [8, 9, 10, 11, 12], false),
      set(20, [8, 9, 10], true),
      'PUT /api/playlists/1 {"jingles":false}',
    ]);
  });

  it('keeps all jingles of a playlist without a pick list until a tick', async () => {
    await open('/playlists/2/jingles');
    expect(text(root.querySelector('.head-text'))).toBe('5 of 5 play here · one after 20 min');
    await click('More minutes between jingles');
    await check('Tick new jingles here by themselves');
    await check('Pick all jingles');
    const set = (minutes: number, picks: number[] | null, isNew: boolean) =>
      `PUT /api/playlists/2 {"jingle_set":{"jingle_minutes":${minutes},"jingle_picks":${JSON.stringify(picks)},"jingle_new":${isNew}}}`;
    expect(calls).toEqual([
      set(25, null, true),
      set(20, [8, 9, 10, 11, 12], false),
      set(20, [], true),
    ]);
  });

  it('says when no jingle is ticked or Jingles are off', async () => {
    info.playlists[0].jingle_picks = [];
    await open('/playlists/1/jingles');
    const head = root.querySelector('.head-text')!;
    expect(text(head)).toBe('0 of 5 play here · one after 20 min');
    expect(head.classList.contains('bad')).toBe(true);
    expect(text(root.querySelector('[role="alert"]'))).toBe(
      'Tick a jingle, or switch Jingles off.'
    );
    app!.unmount();
    info.playlists[0].jingles = false;
    await open('/playlists/1/jingles');
    expect(text(root.querySelector('.head-text'))).toBe('0 of 5 ticked · Jingles off');
    expect(text(root)).toContain('No jingles while Dub plays.');
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });

  it('shows per jingle its plays here, the other playlists and who added it', async () => {
    tracks.jingles[0].plays_in = { 1: 4, 2: 9 };
    tracks.jingles[0].added_by = 'lena';
    await open('/playlists/1/jingles');
    const row = (name: string) =>
      [...root.querySelectorAll('tbody tr')].find(
        (r) => r.querySelector('label')?.textContent === name
      )!;
    const cells = (name: string) => [...row(name).querySelectorAll('td')].map(text).slice(1, 4);
    expect(cells('Moafunk ID 1')).toEqual(['4', 'House', 'lena']);
    expect(row('Live from Moabit').classList.contains('off')).toBe(true);
    app!.unmount();
    info.playlists[1].jingles = false;
    await open('/playlists/1/jingles');
    expect(cells('Moafunk ID 2')).toEqual(['0', 'No other playlist', 'jens']);
  });

  it('plays a track only here, with Plays in the table', async () => {
    const played: string[] = [];
    vi.stubGlobal(
      'Audio',
      class {
        constructor(public src: string) {}
        addEventListener() {}
        play() {
          played.push(this.src);
          return Promise.resolve();
        }
        pause() {
          played.push('pause');
        }
      }
    );
    await open('/playlists/1');
    expect([...root.querySelectorAll('thead th')].map(text)).toEqual([
      'Listen',
      'Title',
      'Artist',
      'In variants',
      'Also in',
      'Plays',
      'Last played',
      'Added',
      'Length',
      'Remove',
    ]);
    expect(text(root.querySelector('tbody td.plays'))).toBe('14');
    await click('Listen to Night Bus');
    expect(played).toEqual(['/api/playlist-tracks/1/audio']);
    await click('Stop Night Bus');
    expect(played).toEqual(['/api/playlist-tracks/1/audio', 'pause']);
    expect(calls).toEqual([]);
  });

  it('does not delete the standard while there are others', async () => {
    await open('/playlists/2');
    await click('Edit');
    expect(button('Delete playlist').disabled).toBe(true);
    expect(text(dialog())).toContain('An admin must make another playlist the standard first.');
    await click('Cancel');
    info.playlists[0].can_delete = false;
    app!.unmount();
    await open('/playlists/1');
    await click('Edit');
    expect(() => button('Delete playlist')).toThrow();
  });

  it('says so when the playlist is gone', async () => {
    await open('/playlists/99');
    expect(text(root)).toContain('This playlist does not exist.');
  });
});

describe('Schedule', () => {
  const card = () => root.querySelector<HTMLElement>('.side [aria-live]');
  const side = () => text(card());
  /** A Time or Length box of the playlist's card: its value and the line under it. */
  /** A small box of the playlist's card (Time or Length): its name over its value. */
  const boxText = (name: string) => {
    const box = card()!.querySelector(`.step-box[aria-label="${name}"]`)!;
    return `${text(box.querySelector('.label'))} ${text(box.querySelector('b'))}`;
  };
  /** The day chips of the playlist's card, in order. */
  const chips = () =>
    [...card()!.querySelectorAll('.days button')].map((b) => b.getAttribute('aria-label'));
  /** The card of a picked block: its tags, and its rows as label → value. */
  const tags = () => [...card()!.querySelectorAll('.tags .pl-tag')].map(text);
  const facts = () =>
    Object.fromEntries(
      [...card()!.querySelectorAll('.facts > div')].map((d) => [
        text(d.querySelector('dt')),
        text(d.querySelector('dd')),
      ])
    );

  it('starts with what plays now and shows the block you click', async () => {
    await open('/timetable');
    // Mi 20:24: Dub plays, shown like a card on Playlists with rows about this time.
    expect(tags()).toEqual(['Playing now', 'Playlist']);
    expect(text(card()!.querySelector('.name'))).toBe('Dub');
    expect(text(card()!.querySelector('.line'))).toBe('Shuffle · jingles every 20 min');
    expect(facts()).toEqual({
      'This time': 'Now · 18:00–22:00 · 1 h 36 min left',
      Repeats: 'Every week · Mi',
      Plays: 'All tracks · 25 tracks · 2 h 05 min',
      Tracks: '25 · 2 h 05 min',
      'This week': '2 times · 8 h',
    });
    expect(text(root.querySelector('.legend'))).toContain('Empty hours: standard playlist');
    await click('Standard: House, Do 00:00–00:00');
    expect(side()).toContain('Plan this hourDo 17.12. · 00:00 Free until 00:00 · 24 h');
    await click('Episode: WLB, So 10:00–12:00');
    expect(tags()).toEqual(['In 4 days', 'Episode', 'Live']);
    expect(facts()).toEqual({
      When: 'So 20.12. · 10:00–12:00',
      Mode: 'Live',
      Hosts: 'None',
      Replays: 'None planned',
      Posts: 'No post booked',
    });
    await click('Go to episode');
    expect(router.currentRoute.value.path).toBe('/shows/70');
  });

  it('shows a premiere as on air, aired or pre-recorded, with its reruns and posts', async () => {
    booked = [
      {
        id: 71,
        date: '2026-12-16',
        start_time: '19:00',
        end_time: '21:00',
        name: 'Brunchtime',
        title: 'Winter Warmers',
        mode: 'live',
        hosts: ['lena', 'phil'],
        mine: true,
      },
      {
        id: 72,
        date: '2026-12-14',
        start_time: '18:00',
        end_time: '20:00',
        name: 'Brunchtime',
        title: 'Snow Lines',
        mode: 'live',
        hosts: ['lena'],
        mine: true,
      },
      {
        id: 73,
        date: '2026-12-18',
        start_time: '12:00',
        end_time: '14:00',
        name: 'Brunchtime',
        title: 'New Year',
        mode: 'prerecorded',
        hosts: ['lena'],
        mine: true,
      },
    ];
    details[71] = { series_slug: 'brunchtime', series_name: 'Brunchtime' };
    details[72] = { soundcloud_url: 'https://soundcloud.com/x', recording_edited_seconds: 7320 };
    details[73] = { prerecorded_key: 'sets/73.mp3' };
    episodeReruns[71] = [planned(1, '2026-12-18', '14:00'), planned(2, '2026-12-22', '01:00')];
    postStatus[73] = [
      {
        slot: 'pre',
        channel: 'instagram',
        state: 'scheduled',
        scheduled_at: '2026-12-17T11:00:00Z',
        sent_at: null,
        permalink: null,
      },
      {
        slot: 'post',
        channel: 'instagram',
        state: 'draft',
        scheduled_at: null,
        sent_at: null,
        permalink: null,
      },
    ];
    await open('/timetable');
    // Mi 20:24: on air since 19:00, a yellow line round the card; Edit is grey.
    await click('Episode: Brunchtime, Mi 19:00–21:00');
    expect(card()!.classList).toContain('on-air');
    expect(tags()).toEqual(['● On air', 'Episode', 'Live']);
    expect(text(card()!.querySelector('.line'))).toBe('Winter Warmers');
    expect(facts()).toEqual({
      'On air': 'Since 19:00 · 1 h 24 min',
      When: 'Mi 16.12. · 19:00–21:00',
      Hosts: 'lena, phil',
      Replays: 'Fr 18.12. 14:00 · Di 22.12. 01:00',
      Mode: 'Live',
    });
    expect(button('Edit', card()!).disabled).toBe(true);
    expect(text(card()!.querySelector('.why'))).toBe('On air now. It can no longer be changed.');
    expect(card()!.querySelector('.name a')!.getAttribute('href')).toBe('/shows/brunchtime');
    await click('Episode: Brunchtime, Mo 18:00–20:00');
    expect(tags()).toEqual(['2 days ago', 'Episode', 'Live']);
    expect(facts()).toMatchObject({ Recording: 'On SoundCloud · 2 h 02 min' });
    expect(text(card()!.querySelector('.why'))).toBe('Aired. It can no longer be changed.');
    await click('Episode: Brunchtime, Fr 12:00–14:00');
    expect(tags()).toEqual(['In 2 days', 'Episode', 'Pre-recorded']);
    expect(facts()).toMatchObject({
      Mode: 'Pre-recorded · file uploaded',
      Posts: 'Story Do 17.12. 12:00',
    });
    expect(button('Edit', card()!).disabled).toBe(false);
    expect(card()!.querySelector('.why')).toBeNull();
  });

  it('has no Add to the week button and starts without a free hour picked', async () => {
    vi.setSystemTime(new Date('2026-12-16T21:30:00Z')); // Mi 22:30: House, nothing planned.
    await open('/timetable');
    expect(root.querySelectorAll('.side > *')).toHaveLength(1);
    expect(() => button('Add to the week', root)).toThrow();
    expect(side()).toBe('Pick a block to see it here.');
  });

  it('starts another week with nothing picked', async () => {
    await open('/timetable');
    await click('Next week');
    expect(text(root.querySelector('.week h2'))).toBe('21.12.–27.12.');
    expect(side()).toContain('Pick a block to see it here.');
  });

  it('plans a playlist for only this day and time', async () => {
    await open('/timetable');
    await click('Standard: House, Mi 22:00–00:00');
    expect(side()).toContain('Mi 16.12. · 22:00 Free until 00:00 · 2 h');
    await click('Playlist', card()!);
    // All playlists first, with their size; a cover opens that playlist's card.
    expect(side()).toContain('42 tracks · 3 h 10 min');
    await click('House', card()!);
    expect(text(card()!.querySelector('.banner'))).toContain('House');
    expect(boxText('Time')).toBe('Time 22:00');
    // The top step is the free time: the box reads Until over its end.
    expect(boxText('Length')).toBe('Until 00:00');
    // Repeat starts empty: Add is grey, and a click on it marks Repeat.
    expect(text(card()!.querySelector('.rhythm-name'))).toBe('Pick one');
    expect(button('Add · 22:00–00:00', card()!).getAttribute('aria-disabled')).toBe('true');
    await click('Add · 22:00–00:00', card()!);
    expect(calls).toEqual([]);
    expect(text(card()!.querySelector('.rhythm-name'))).toBe('Pick a repeat');
    expect(card()!.querySelector('.rhythms.has-error')).not.toBeNull();
    await click('No rhythm', card()!);
    expect(button('Add · 22:00–00:00', card()!).getAttribute('aria-disabled')).toBe('false');
    // No rhythm: one date, from today on for seven days.
    expect(chips()).toEqual([
      'Mi 16.12.',
      'Do 17.12.',
      'Fr 18.12.',
      'Sa 19.12.',
      'So 20.12.',
      'Mo 21.12.',
      'Di 22.12.',
    ]);
    expect(button('Mi 16.12.', card()!).getAttribute('aria-pressed')).toBe('true');
    await click('Do 17.12.', card()!);
    expect(button('Do 17.12.', card()!).getAttribute('aria-pressed')).toBe('true');
    // A date in the next week: the week follows, the card stays.
    await click('Mo 21.12.', card()!);
    expect(text(root.querySelector('.week h2'))).toBe('21.12.–27.12.');
    expect(button('Mo 21.12.', card()!).getAttribute('aria-pressed')).toBe('true');
    expect(chips()[0]).toBe('Mi 16.12.');
    await click('Mi 16.12.', card()!);
    expect(text(root.querySelector('.week h2'))).toBe('14.12.–20.12.');
    // The server has the new time after the save: the card shows it.
    info.slots.push({ ...info.slots[0], id: 9, playlist_id: 2, start: '22:00', end: '00:00' });
    info.slots.at(-1)!.every = 0;
    info.slots.at(-1)!.week = '2026-12-14';
    await click('Add · 22:00–00:00', card()!);
    expect(calls).toEqual([
      'POST /api/playlist-slots {"playlist_id":2,"days":[3],"start":"22:00","end":"00:00","every":0,"week":"2026-12-14","cut":false,"target":"all","variant_ids":[]}',
    ]);
    expect(text(card()!.querySelector('.name'))).toBe('House');
    expect(tags()).toEqual(['Today', 'Standard', 'Playlist']);
    expect(facts()).toMatchObject({ 'This time': 'Mi 16.12. · 22:00–00:00', Repeats: 'Once' });
  });

  it('moves to the next full hour when today is picked and its time is over', async () => {
    vi.setSystemTime(new Date('2026-12-16T21:30:00Z')); // Mi 22:30
    await open('/timetable');
    await click('Standard: House, Sa 00:00–00:00');
    await click('Playlist', card()!);
    await click('House', card()!);
    expect(boxText('Time')).toBe('Time 00:00');
    // Mi 00:00 is over: Mi starts at 23:00, and 2 h fit into its free hour.
    expect(button('Mi 16.12.', card()!).disabled).toBe(false);
    await click('Mi 16.12.', card()!);
    expect(button('Mi 16.12.', card()!).getAttribute('aria-pressed')).toBe('true');
    expect(boxText('Time')).toBe('Time 23:00');
    expect(boxText('Length')).toBe('Until 00:00');
  });

  it('keeps today off when no full hour of it is left', async () => {
    vi.setSystemTime(new Date('2026-12-16T22:30:00Z')); // Mi 23:30
    await open('/timetable');
    await click('Standard: House, Sa 00:00–00:00');
    await click('Playlist', card()!);
    await click('House', card()!);
    expect(button('Mi 16.12.', card()!).disabled).toBe(true);
    expect(button('Sa 19.12.', card()!).getAttribute('aria-pressed')).toBe('true');
  });

  it('plans a playlist every 2 weeks from the clicked date on', async () => {
    await open('/timetable');
    await click('Standard: House, Sa 00:00–00:00');
    await click('Playlist', card()!);
    await click('Dub', card()!);
    expect(boxText('Length')).toBe('Length 2 h');
    await click('Longer', card()!);
    await click('2 weeks', card()!);
    expect(text(card()!.querySelector('.rhythm-name'))).toBe('2 weeks');
    expect(side()).toContain('Every 2 weeks from Sa 19.12.');
    await click('Add · 00:00–03:00', card()!);
    expect(calls).toEqual([
      'POST /api/playlist-slots {"playlist_id":1,"days":[6],"start":"00:00","end":"03:00","every":2,"week":"2026-12-14","cut":false,"target":"all","variant_ids":[]}',
    ]);
  });

  it('plans a playlist on more weekdays with a rhythm', async () => {
    await open('/timetable');
    await click('Standard: House, Mi 22:00–00:00');
    await click('Playlist', card()!);
    await click('House', card()!);
    await click('1 week', card()!);
    expect(text(card()).includes('one or more')).toBe(true);
    // Weekdays from today on, without dates.
    expect(chips()).toEqual(['Mi', 'Do', 'Fr', 'Sa', 'So', 'Mo', 'Di']);
    expect(card()!.querySelector('.days small')).toBeNull();
    // Fr 20:00–00:00 is Dub's: one playlist at a time.
    await click('Fr', card()!);
    expect(text(card()!.querySelector('[role="alert"]'))).toBe(
      'Fr 20:00–00:00 is taken by Dub. Only one playlist can play at a time.'
    );
    expect(button('Add · 22:00–00:00', card()!).getAttribute('aria-disabled')).toBe('true');
    await click('Fr', card()!);
    await click('Do', card()!);
    await click('So', card()!);
    expect(side()).toContain('Every week from Mi 16.12.');
    // The week shows copies of the time on the other picked days.
    const cols = [...root.querySelectorAll('.day-col')];
    const copyCols = () =>
      [...root.querySelectorAll('.hour-mark.copy')].map((c) => cols.indexOf(c.parentElement!));
    expect(copyCols()).toEqual([3, 6]);
    // Taking off Mi, the clicked day, moves the card to the next picked day.
    await click('Mi', card()!);
    expect(side()).toContain('Every week from Do 17.12.');
    // The last day stays.
    await click('So', card()!);
    await click('Do', card()!);
    expect(button('Do', card()!).getAttribute('aria-pressed')).toBe('true');
    await click('So', card()!);
    await click('Add · 22:00–00:00', card()!);
    expect(calls).toEqual([
      'POST /api/playlist-slots {"playlist_id":2,"days":[4,7],"start":"22:00","end":"00:00","every":1,"week":null,"cut":false,"target":"all","variant_ids":[]}',
    ]);
    expect(copyCols()).toEqual([]);
  });

  it('moves the start with Time, keeps it after now and fits the length', async () => {
    await open('/timetable');
    await click('Standard: House, Mi 22:00–00:00');
    await click('Playlist', card()!);
    await click('House', card()!);
    // 21:00 is Dub's: Add is grey. 20:00 is before now (20:24).
    await click('Earlier', card()!);
    expect(boxText('Time')).toBe('Time 21:00');
    expect(text(card()!.querySelector('.bar'))).toContain('This hour is not free.');
    await click('No rhythm', card()!);
    expect(button('Add · 21:00–23:00', card()!).getAttribute('aria-disabled')).toBe('true');
    expect(button('Earlier', card()!).disabled).toBe(true);
    await click('Later', card()!);
    await click('Later', card()!);
    // Free until 00:00: 2 h becomes 1 h, the top step.
    expect(boxText('Time')).toBe('Time 23:00');
    expect(boxText('Length')).toBe('Until 00:00');
    expect(text(card()!.querySelector('.bar'))).not.toContain('This hour is not free.');
    expect(button('Later', card()!).disabled).toBe(true);
  });

  it('plays one variant or a random one, starts after the track, and ‹ Back shows the tiles', async () => {
    withVariants();
    await open('/timetable');
    await click('Standard: House, Fr 00:00–20:00');
    await click('Playlist', card()!);
    await click('Dub', card()!);
    // Variant starts empty: a click on the grey Add marks it and saves nothing.
    await click('No rhythm', card()!);
    await click('Add · 00:00–02:00', card()!);
    expect(calls).toEqual([]);
    expect(text(card()!.querySelector('.days-head .missing'))).toBe('Pick a variant');
    expect(card()!.querySelector('.variants.has-error')).not.toBeNull();
    await click('Late night · 9', card()!);
    expect(card()!.querySelector('.days-head .missing')).toBeNull();
    await click('Add · 00:00–02:00', card()!);
    expect(calls.pop()).toContain('"cut":false,"target":"variants","variant_ids":[11]}');
    await click('Standard: House, Fr 00:00–20:00');
    await click('Playlist', card()!);
    await click('Dub', card()!);
    await click('No rhythm', card()!);
    await click('Random variant', card()!);
    await click('Add · 00:00–02:00', card()!);
    expect(calls.pop()).toContain('"target":"random","variant_ids":[11,12,13]}');
    await click('Standard: House, Fr 00:00–20:00');
    await click('Playlist', card()!);
    await click('Dub', card()!);
    // ‹ Back goes one step: All playlists (Dub marked), then the tiles.
    await click('‹ Back', card()!);
    expect(button('Dub', card()!).getAttribute('aria-pressed')).toBe('true');
    await click('‹ Back', card()!);
    expect(['Episode', 'Replay', 'Playlist'].map((n) => !!button(n, card()!))).toEqual([
      true,
      true,
      true,
    ]);
  });

  /** Do 17.12. 18:00 is free until 00:00. */
  const freeDo = () =>
    info.slots.push({ ...info.slots[0], id: 3, days: [4], start: '12:00', end: '18:00' });
  const markOf = () => root.querySelector<HTMLElement>('.hour-mark');

  it('marks the clicked full hour, and the mark grows to the form', async () => {
    freeDo();
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    expect(markOf()!.style.top).toBe('505px');
    expect(markOf()!.style.height).toBe('26px');
    expect(side()).toContain('Standard playlist House plays here.');
    await click('Episode', card()!);
    expect(markOf()!.classList).toContain('premiere');
    expect(markOf()!.style.height).toBe('54px');
    await click('Longer', card()!);
    expect(markOf()!.style.height).toBe('82px');
    // ‹ Back sits in the head row and brings the tiles back.
    expect(text(card()!.querySelector('.board-card-head'))).toContain('‹ Back');
    await click('‹ Back', card()!);
    expect(markOf()!.style.height).toBe('26px');
    expect(() => button('‹ Back', card()!)).toThrow();
    // Cancel at the bottom closes the card and the mark.
    await click('Replay', card()!);
    await click('Cancel', card()!);
    expect(side()).toBe('Pick a block to see it here.');
    expect(markOf()).toBeNull();
    await click('Standard: House, Do 18:00–00:00');
    await click('Episode: WLB, So 10:00–12:00');
    expect(markOf()).toBeNull();
  });

  it('plans the first full hour ahead when the free block of now is clicked', async () => {
    freeDo();
    vi.setSystemTime(new Date('2026-12-17T18:06:00Z')); // Do 19:06: 18:00 has begun.
    await open('/timetable');
    // A tap on the block marks its first hour, but that is over: 20:00 instead.
    await click('Standard: House, Do 18:00–00:00');
    expect(side()).toContain('Do 17.12. · 20:00 Free until 00:00 · 4 h');
    expect(markOf()!.classList).not.toContain('past');
    expect(button('Playlist', card()!).classList).not.toContain('ro');
    await click('Playlist', card()!);
    await click('Dub', card()!);
    expect(side()).not.toContain('This hour is over.');
    // Time and Length can change; Time cannot go back into the hour of now.
    expect(boxText('Time')).toBe('Time 20:00');
    expect(button('Earlier', card()!).disabled).toBe(true);
    await click('Later', card()!);
    expect(boxText('Time')).toBe('Time 21:00');
    await click('Longer', card()!);
    expect(boxText('Length')).toBe('Until 00:00');
    await click('No rhythm', card()!);
    await click('Add · 21:00–00:00', card()!);
    expect(calls).toEqual([
      'POST /api/playlist-slots {"playlist_id":1,"days":[4],"start":"21:00","end":"00:00","every":0,"week":"2026-12-14","cut":false,"target":"all","variant_ids":[]}',
    ]);
  });

  it('books a premiere from a free hour, stays and asks about the calendar', async () => {
    freeDo();
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Episode', card()!);
    expect(text(card())).toContain('Pick Live or Pre-recorded to book.');
    await click('Night Bus Radio', card()!);
    await choose('Pre-recorded');
    expect(text(card())).toContain('Upload the set later on the Episode page.');
    await click('Book · 18:00–20:00', card()!);
    expect(calls).toEqual([
      'POST /api/series/night-bus-radio/episodes {"date":"2026-12-17","start_time":"18:00","end_time":"20:00","mode":"prerecorded"}',
    ]);
    expect(router.currentRoute.value.path).toBe('/timetable');
    // The card shows the new premiere.
    expect(side()).toContain('Night Bus Radio');
    expect(button('Go to episode', card()!)).toBeTruthy();
    expect(text(dialog())).toContain('Save this episode to your calendar?');
    expect(text(dialog())).toContain('Booked: Do 17.12. · 18:00–20:00 · Night Bus Radio');
    await click('Not now');
    expect(dialog()).toBeNull();
    expect(router.currentRoute.value.path).toBe('/timetable');
  });

  it('does not ask about the calendar after Don’t ask again', async () => {
    askAfterBooking = false;
    freeDo();
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Episode', card()!);
    await click('Night Bus Radio', card()!);
    await choose('Live');
    await click('Book · 18:00–20:00', card()!);
    expect(side()).toContain('Night Bus Radio');
    expect(dialog()).toBeNull();
  });

  it('lists every Show for admins, without a way out to Book Slot', async () => {
    freeDo();
    await open('/timetable', false, 'admin');
    await click('Standard: House, Do 18:00–00:00');
    await click('Episode', card()!);
    const urls = vi.mocked(fetch).mock.calls.map(([url]) => String(url).split('?')[0]);
    expect(urls).toContain('/api/series-overview');
    expect(urls).not.toContain('/api/series');
    expect(() => button('Book Slot ›', card()!)).toThrow();
  });

  it('sets a new rerun at a free hour and shows it; moves stay on the episode page', async () => {
    freeDo();
    candidates = [
      candidate('Sunday Service #12', '2026-12-12', 480, {
        name: 'Sunday Service',
        fit: { end_time: '00:00', cut: true },
      }),
      candidate('Night Bus Radio #8', '2026-12-16', 180, {
        name: 'Night Bus Radio',
        fit: { end_time: '21:00', cut: false },
        reruns: [aired(1)],
      }),
      // A planned rerun that could move here, an episode before its premiere
      // and one with no rerun left: none of them is in the card.
      candidate('Night Bus Radio #7', '2026-12-09', 180, {
        name: 'Night Bus Radio',
        can_add: false,
        reruns: [aired(1), planned(2, '2026-12-18', '14:00')],
      }),
      candidate('Night Bus Radio #9', '2026-12-20', 180, { name: 'Night Bus Radio', after: true }),
      candidate('Brunchtime #29', '2026-11-29', 120, {
        can_add: false,
        reruns: [aired(1), aired(2)],
      }),
    ];
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Replay', card()!);
    expect(button('Replay here · 18:00–19:00', card()!).disabled).toBe(true);
    for (const gone of ['Moves a planned rerun', 'Not possible', '#7', '#9', '#29'])
      expect(text(card())).not.toContain(gone);
    expect(() => button('Brunchtime', card()!)).toThrow();
    const cut =
      'Sunday Service #12 · Sa 12.12. · 8 h Becomes replay 1. Needs 8 h; it gets cut at 00:00.';
    await click(cut, card()!);
    expect(markOf()!.classList).toContain('rerun');
    expect(markOf()!.style.height).toBe('166px');
    // Find an episode and the chips filter the list.
    await type(card()!.querySelector('input[type="search"]')!, '#8');
    expect(() => button(cut, card()!)).toThrow();
    await click('Night Bus Radio #8 · Mi 16.12. · 3 h Becomes replay 2.', card()!);
    weekReruns = [
      {
        ...planned(2, '2026-12-17', '18:00'),
        end_time: '21:00',
        set_by_host: true,
        show_id: 8,
        total: 2,
        name: 'Night Bus Radio',
        title: 'Night Bus Radio #8',
        mine: true,
        first: {
          date: '2026-12-16',
          start_time: '12:00',
          end_time: '15:00',
          mode: 'live',
          mode_label: 'Live',
        },
      },
    ];
    await click('Replay here · 18:00–21:00', card()!);
    expect(calls).toEqual([
      'POST /api/shows/8/reruns {"date":"2026-12-17","start_time":"18:00","cut":false}',
    ]);
    expect(tags()).toEqual(['Tomorrow', 'Replay 2 of 2']);
    expect(text(card()!.querySelector('.line'))).toBe('Night Bus Radio #8');
    expect(facts()).toMatchObject({ When: 'Do 17.12. · 18:00–21:00', 'Set by': 'A host' });
  });

  it('says so when no episode can get a new rerun here', async () => {
    freeDo();
    candidates = [
      candidate('Brunchtime #29', '2026-11-29', 120, {
        can_add: false,
        reruns: [aired(1), planned(2, '2026-12-18', '14:00')],
      }),
    ];
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Replay', card()!);
    expect(text(card())).toContain('No episode of yours can be played again here.');
  });

  it('adds a rerun that a premiere cuts', async () => {
    freeDo();
    candidates = [
      candidate('Sunday Service #12', '2026-12-12', 480, {
        name: 'Sunday Service',
        fit: { end_time: '00:00', cut: true },
      }),
    ];
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Replay', card()!);
    await click(
      'Sunday Service #12 · Sa 12.12. · 8 h Becomes replay 1. Needs 8 h; it gets cut at 00:00.',
      card()!
    );
    await click('Replay here · 18:00–00:00', card()!);
    expect(calls).toEqual([
      'POST /api/shows/12/reruns {"date":"2026-12-17","start_time":"18:00","cut":true}',
    ]);
  });

  it('opens a past hour read-only and less bright', async () => {
    info.slots.push({ ...info.slots[0], id: 4, days: [1], start: '10:00', end: '12:00' });
    await open('/timetable');
    const past = root.querySelector('[aria-label="Playlist: Dub, Mo 10:00–12:00"]')!;
    expect(past.classList).toContain('past');
    await click('Playlist: Dub, Mo 10:00–12:00');
    expect(tags()).toEqual(['2 days ago', 'Playlist']);
    expect(button('Edit', card()!).disabled).toBe(true);
    expect(text(card()!.querySelector('.why'))).toBe('Played. It can no longer be changed.');
    expect(() => button('Remove', card()!)).toThrow();
    await click('Standard: House, Mo 12:00–00:00');
    expect(side()).toContain('Mo 14.12. · 12:00');
    expect(markOf()!.classList).toContain('past');
    expect(button('Episode', card()!).classList).toContain('ro');
    for (const [tile, action] of [
      ['Episode', 'Book · 12:00–14:00'],
      ['Replay', 'Replay here · 12:00–13:00'],
      ['Playlist', 'Add · 12:00–14:00'],
    ]) {
      await click(tile, card()!);
      expect(side()).toContain('This hour is over.');
      expect(() => button(action, card()!)).toThrow();
      await click('‹ Back', card()!);
    }
  });

  it('shows the block a switched-off filter hides when its hour is clicked', async () => {
    await open('/timetable');
    await click('Filter');
    [...root.querySelectorAll('label')]
      .find((l) => text(l) === 'Episodes')!
      .querySelector('input')!
      .click();
    await settle();
    expect(labels()).not.toContain('Episode: WLB, So 10:00–12:00');
    const sunday = root.querySelector('[aria-label="Standard: House, So 00:00–00:00"]')!;
    // A click at 10:20 (28 px an hour): the hidden premiere has that hour.
    sunday.dispatchEvent(new MouseEvent('click', { bubbles: true, clientY: 290 }));
    await settle();
    expect(text(card()!.querySelector('.name'))).toBe('WLB');
    expect(facts()).toMatchObject({ When: 'So 20.12. · 10:00–12:00' });
    // At the top it is free.
    await click('Standard: House, So 00:00–00:00');
    expect(side()).toContain('Plan this hourSo 20.12. · 00:00 Free until 10:00 · 10 h');
  });

  it('changes a time in the card, not in a popup, and removes it', async () => {
    await open('/timetable');
    // Dub plays now (Mi 18:00–22:00): it can still change.
    await click('Edit');
    expect(dialog()).toBeNull();
    expect(text(card()!.querySelector('h2'))).toBe('Edit playlist time');
    expect(boxText('Length')).toBe('Length 4 h');
    expect(button('1 week', card()!).getAttribute('aria-checked')).toBe('true');
    // ‹ Back opens All playlists with this time's playlist marked; its ‹ Back leaves it as it was.
    await click('‹ Back', card()!);
    expect(text(card()!.querySelector('h2'))).toBe('Edit playlist time');
    expect(button('Dub', card()!).getAttribute('aria-pressed')).toBe('true');
    await click('‹ Back', card()!);
    expect(facts()).toMatchObject({ 'This time': 'Now · 18:00–22:00 · 1 h 36 min left' });
    await click('Edit');
    await click('‹ Back', card()!);
    await click('House', card()!);
    await click('Longer', card()!);
    await click('Save', card()!);
    expect(calls.pop()).toBe(
      'PUT /api/playlist-slots/1 {"playlist_id":2,"days":[3],"start":"18:00","end":"23:00","every":1,"week":null,"cut":false,"target":"all","variant_ids":[]}'
    );
    expect(text(card()!.querySelector('.name'))).toBe('Dub');
    expect(() => button('Remove', card()!)).toThrow();
    // Remove is in Edit: it takes the time off at once, then nothing is picked.
    await click('Edit');
    await click('Remove', card()!);
    expect(calls).toEqual(['DELETE /api/playlist-slots/1']);
    expect(side()).toBe('Pick a block to see it here.');
  });

  it('keeps the days, Start and variants of a time it changes', async () => {
    withVariants();
    Object.assign(info.slots[1], { days: [5, 6], cut: true });
    await open('/timetable');
    root
      .querySelector<HTMLElement>('[aria-label^="Playlist: Dub"][aria-label$="Fr 20:00–00:00"]')!
      .click();
    await settle();
    await click('Edit');
    expect(button('Late night + Peak time', card()!).getAttribute('aria-checked')).toBe('true');
    const days = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So'];
    expect(days.filter((d) => button(d, card()!).getAttribute('aria-pressed') === 'true')).toEqual([
      'Fr',
      'Sa',
    ]);
    await click('Save', card()!);
    expect(calls.pop()).toBe(
      'PUT /api/playlist-slots/2 {"playlist_id":1,"days":[5,6],"start":"20:00","end":"00:00","every":1,"week":null,"cut":true,"target":"variants","variant_ids":[11,13]}'
    );
  });

  it('opens the page of a playlist time', async () => {
    await open('/timetable');
    await click('Go to playlist');
    expect(router.currentRoute.value.fullPath).toBe('/playlists/1/when');
    await open('/timetable');
    card()!.querySelector<HTMLElement>('.name a')!.click();
    await settle();
    expect(router.currentRoute.value.fullPath).toBe('/playlists/1');
  });

  it('shows the empty hours as off air without a standard', async () => {
    info.playlists.forEach((p) => (p.standard = false));
    await open('/timetable');
    // Off air is the default: no legend item, the hour just looks empty.
    expect(text(root.querySelector('.legend'))).not.toContain('Empty hours');
    // An off-air block looks empty: no name, no time.
    expect(text(root.querySelector('[aria-label="Off air: nothing plays, Mo 00:00–00:00"]'))).toBe(
      ''
    );
    await click('Off air: nothing plays, Do 00:00–00:00');
    expect(side()).toContain('Nothing is planned, so the station is off air.');
  });

  it('opens Playlist read-only when playlists cannot change', async () => {
    info.playlists.forEach((p) => (p.standard = false));
    info.state = 'down';
    await open('/timetable');
    await click('Off air: nothing plays, Do 00:00–00:00');
    expect(button('Playlist', card()!).classList).toContain('ro');
    await click('Playlist', card()!);
    expect(side()).toContain('Only people who may change playlists can add one.');
    expect(() => button('Add · 00:00–02:00', card()!)).toThrow();
  });

  it('has no Empty hours: admins pick the standard on Playlist settings', async () => {
    await open('/timetable');
    expect(root.querySelector('.side select')).toBeNull();
    expect([...root.querySelectorAll('h2')].map(text)).not.toContain('Empty hours');
  });

  const rerun = (extra: Partial<WeekRerun>): WeekRerun => ({
    id: 5,
    number: 1,
    starts_at: '2026-12-15T13:00:00Z',
    ends_at: '2026-12-15T15:00:00Z',
    date: '2026-12-15',
    start_time: '14:00',
    end_time: '16:00',
    state: 'planned',
    kind: 'day',
    set_by_host: false,
    reason: null,
    show_id: 42,
    total: 2,
    name: 'Brunchtime',
    title: 'Brunchtime #31',
    mine: false,
    first: {
      date: '2026-12-13',
      start_time: '12:00',
      end_time: '14:00',
      mode: 'live',
      mode_label: 'Live',
    },
    ...extra,
  });
  const labels = () =>
    [...root.querySelectorAll('.week .block')].map((b) => b.getAttribute('aria-label'));

  it('shows reruns before the playlist, and nothing for rerun times', async () => {
    weekReruns = [
      rerun({}),
      rerun({
        id: 6,
        number: 2,
        date: '2026-12-18',
        start_time: '00:00',
        end_time: '02:00',
        kind: 'night',
        set_by_host: true,
        mine: true,
      }),
    ];
    await open('/timetable');
    expect(labels()).toEqual(
      expect.arrayContaining([
        'Standard: House, Di 00:00–14:00',
        'Replay: Brunchtime, Di 14:00–16:00',
        'Standard: House, Di 16:00–00:00',
        'Replay: Brunchtime, Fr 00:00–02:00',
      ])
    );
    expect(labels().some((l) => l!.startsWith('Replay time'))).toBe(false);
    // Every block shows the icon of its kind, so the color is not the only sign.
    expect(root.querySelectorAll('.grid .block:not(.off)')).toHaveLength(
      root.querySelectorAll('.grid .block:not(.off) svg').length
    );
    expect(
      root.querySelector('[aria-label="Replay: Brunchtime, Fr 00:00–02:00"]')!.classList
    ).toContain('mine');
    details[42] = { soundcloud_url: 'https://soundcloud.com/x', recording_edited_seconds: 7200 };
    await click('Replay: Brunchtime, Di 14:00–16:00');
    // Aired: a dimmed cover, a pink line round the card, Edit grey.
    expect(card()!.classList).toContain('rerun');
    expect(tags()).toEqual(['Yesterday', 'Replay 1 of 2']);
    expect(text(card()!.querySelector('.line'))).toBe('Brunchtime #31');
    expect(facts()).toEqual({
      When: 'Di 15.12. · 14:00–16:00',
      'First aired': 'So 13.12. · 12:00',
      'Set by': 'The app',
      'Replay 2': 'Fr 18.12. · 00:00',
      Plays: 'SoundCloud file · 2 h 00 min',
    });
    expect(text(card()!.querySelector('.why'))).toBe('Aired. It can no longer be changed.');
    await click('Replay: Brunchtime, Fr 00:00–02:00');
    expect(facts()).toMatchObject({ 'Set by': 'A host', 'Replay 1': 'Di 15.12. · 14:00' });
    expect(button('Edit', card()!).disabled).toBe(false);
    await click('Go to episode');
    expect(router.currentRoute.value.path).toBe('/shows/42');
  });

  it('shows what the switches say and keeps them in this browser', async () => {
    weekReruns = [rerun({}), rerun({ id: 6, date: '2026-12-18', mine: true })];
    await open('/timetable');
    expect(root.querySelector('.filters')).toBeNull();
    await click('Filter');
    const box = (name: string) =>
      [...root.querySelectorAll('label')].find((l) => text(l) === name)!.querySelector('input')!;
    expect(['Episodes', 'Replays', 'Playlists', 'Only mine'].map((n) => box(n).checked)).toEqual([
      true,
      true,
      true,
      false,
    ]);
    box('Only mine').click();
    await settle();
    expect(labels()).toContain('Replay: Brunchtime, Fr 14:00–16:00');
    expect(labels()).not.toContain('Replay: Brunchtime, Di 14:00–16:00');
    expect(labels()).not.toContain('Episode: WLB, So 10:00–12:00');
    box('Replays').click();
    box('Playlists').click();
    await settle();
    expect(labels().some((l) => /^(Replay|Playlist)/.test(l!))).toBe(false);
    // The free hours stay to click, but look empty.
    const free = [...root.querySelectorAll('.week .block.standard')];
    expect(free.length).toBeGreaterThan(0);
    expect(free.every((b) => b.classList.contains('off'))).toBe(true);
    expect(JSON.parse(localStorage.getItem('schedule_filters')!)).toEqual({
      premieres: true,
      reruns: false,
      playlists: false,
      mine: true,
    });
    app!.unmount();
    await open('/timetable');
    await click('Filter');
    expect(box('Replays').checked).toBe(false);
  });

  it('closes Filter with a second click, Escape or a click outside', async () => {
    await open('/timetable');
    const shown = () => !!root.querySelector('.filters');
    await click('Filter');
    expect(button('Filter').getAttribute('aria-expanded')).toBe('true');
    root.querySelector<HTMLInputElement>('.filters input')!.click();
    await settle();
    expect(shown()).toBe(true);
    await click('Filter');
    expect(shown()).toBe(false);
    await click('Filter');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await settle();
    expect(shown()).toBe(false);
    await click('Filter');
    await click('This week');
    expect(shown()).toBe(false);
  });

  // ---------- Edit and drag (flow rev 134) ----------
  const premiere: BookedTime = {
    id: 71,
    date: '2026-12-17',
    start_time: '18:00',
    end_time: '20:00',
    name: 'Brunchtime',
    title: 'Brunchtime #31',
    mode_label: 'Live',
    hosts: ['lena', 'phil'],
    mine: true,
  };
  const field = (label: string) =>
    [...card()!.querySelectorAll('.pl-field')]
      .find((f) => text(f.querySelector('.label')) === label)!
      .querySelector<HTMLInputElement>('input, select')!;
  async function set(el: HTMLInputElement | HTMLSelectElement, value: string) {
    el.value = value;
    el.dispatchEvent(new Event('change'));
    await settle();
  }
  const ghost = () => root.querySelector<HTMLElement>('.ghost');
  const column = (i: number) => root.querySelectorAll<HTMLElement>('.day-col')[i];
  /** Drags the draft (or its edge) by pixels; a column is 100 px wide, an hour 28 px. */
  async function drag(dx: number, dy: number, edge?: 'top' | 'bottom', g = ghost()!) {
    g.parentElement!.getBoundingClientRect = () => ({ width: 100 }) as DOMRect;
    const at = edge ? g.querySelector(`.edge.${edge}`)! : g;
    at.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0 }));
    window.dispatchEvent(new MouseEvent('pointermove', { clientX: dx, clientY: dy }));
    await settle();
    window.dispatchEvent(new MouseEvent('pointerup', {}));
    await settle();
  }
  const moveFit = (fit: { end_time: string; cut: boolean } | null, after = false) => ({
    show_id: 42,
    name: 'Brunchtime',
    title: 'Brunchtime #31',
    date: '2026-12-13',
    start_time: '12:00',
    end_time: '14:00',
    minutes: 120,
    cover_srcset: null,
    after,
    can_add: false,
    fit: null,
    reruns: [{ ...rerun({ id: 6, date: '2026-12-18' }), fit }],
  });

  it('edits a premiere in the card and warns about its booked post times', async () => {
    booked = [...booked, premiere];
    postStatus[71] = [
      {
        slot: 'pre',
        channel: 'instagram',
        state: 'scheduled',
        scheduled_at: '2026-12-17T08:00:00Z',
        sent_at: null,
        permalink: null,
      },
      {
        slot: 'onair',
        channel: 'instagram',
        state: 'armed',
        scheduled_at: null,
        sent_at: null,
        permalink: null,
      },
      {
        slot: 'post',
        channel: 'instagram',
        state: 'scheduled',
        scheduled_at: '2026-12-19T11:00:00Z',
        sent_at: null,
        permalink: null,
      },
    ];
    await open('/timetable');
    await click('Episode: Brunchtime, Do 18:00–20:00');
    await click('Edit');
    expect(text(card()!.querySelector('h2'))).toBe('Edit episode time');
    expect(ghost()!.parentElement).toBe(column(3));
    // The same start: nothing is unset.
    await set(field('Date'), '2026-12-17');
    await set(card()!.querySelector<HTMLInputElement>('[aria-label="End time"]')!, '21:00');
    expect(card()!.querySelector('.notice')).toBeNull();
    await set(field('Date'), '2026-12-18');
    expect(text(card()!.querySelector('.notice'))).toBe(
      'Moving it unsets 2 booked Instagram times: Pre-announcement Do 17.12. · 09:00, Post-announcement Sa 19.12. · 12:00. The posts stay; book new times on the episode under Instagram.'
    );
    expect(ghost()!.parentElement).toBe(column(4));
    await click('Save', card()!);
    expect(calls).toEqual([
      'PUT /api/shows/71 {"date":"2026-12-18","start_time":"18:00","end_time":"21:00"}',
    ]);
    expect(tags()).toContain('Episode');
  });

  it('refuses a premiere over another show or in the past', async () => {
    booked = [...booked, premiere];
    await open('/timetable');
    await click('Episode: Brunchtime, Do 18:00–20:00');
    await click('Edit');
    await set(field('Date'), '2026-12-20');
    await set(card()!.querySelector<HTMLInputElement>('[aria-label="Start time"]')!, '11:00');
    expect(text(card()!.querySelector('.field-error'))).toBe('This time overlaps WLB.');
    expect(button('Save', card()!).disabled).toBe(true);
    expect(ghost()!.classList).toContain('bad');
    await set(field('Date'), '2026-12-16');
    expect(text(card()!.querySelector('.field-error'))).toBe('This time is over.');
  });

  it('drags a premiere in edit mode only, by days and hours, and its edges', async () => {
    booked = [...booked, premiere];
    await open('/timetable');
    await click('Episode: Brunchtime, Do 18:00–20:00');
    expect(ghost()).toBeNull();
    await click('Edit');
    // The block itself hides while its draft shows.
    expect(
      root.querySelector('[aria-label="Episode: Brunchtime, Do 18:00–20:00"]')!.classList
    ).toContain('moving');
    await drag(100, 28);
    expect(field('Date').value).toBe('2026-12-18');
    expect(field('Time').value).toBe('19:00');
    const times = () => [
      field('Date').value,
      field('Time').value,
      card()!.querySelector<HTMLInputElement>('[aria-label="End time"]')!.value,
    ];
    await drag(0, 56, 'bottom');
    expect(times()).toEqual(['2026-12-18', '19:00', '23:00']);
    await drag(0, -28, 'top');
    expect(times()).toEqual(['2026-12-18', '18:00', '23:00']);
    // Onto WLB: red while held, back where it was on drop.
    await drag(200, -224);
    expect(times()).toEqual(['2026-12-18', '18:00', '23:00']);
    expect(ghost()!.classList).not.toContain('bad');
    expect(calls).toEqual([]);
    // ‹ Back leaves it as it was.
    await click('‹ Back', card()!);
    expect(ghost()).toBeNull();
    expect(tags()).toContain('Episode');
  });

  it('shows Edit only to who may change the item', async () => {
    booked = [...booked, premiere, { ...premiere, id: 72, date: '2026-12-18', mine: false }];
    await open('/timetable');
    await click('Episode: Brunchtime, Do 18:00–20:00');
    expect(button('Edit', card()!)).toBeTruthy();
    await click('Episode: Brunchtime, Fr 18:00–20:00');
    expect(button('Edit', card()!).disabled).toBe(true);
    expect(text(card()!.querySelector('.why'))).toBe('Only its hosts and admins can change it.');
    expect(button('Go to episode', card()!)).toBeTruthy();
    app!.unmount();
    await open('/timetable', false, 'admin');
    await click('Episode: Brunchtime, Fr 18:00–20:00');
    expect(button('Edit', card()!).disabled).toBe(false);
  });

  it('lets admins edit only the reruns of episodes they host', async () => {
    weekReruns = [
      rerun({ id: 6, date: '2026-12-18' }),
      rerun({ id: 7, date: '2026-12-19', mine: true }),
    ];
    await open('/timetable', false, 'admin');
    await click('Replay: Brunchtime, Fr 14:00–16:00');
    expect(button('Edit', card()!).disabled).toBe(true);
    expect(text(card()!.querySelector('.why'))).toBe('Only its hosts can change it.');
    await click('Replay: Brunchtime, Sa 14:00–16:00');
    expect(button('Edit', card()!).disabled).toBe(false);
  });

  it('moves a rerun in the card; its length stays and a premiere cuts it', async () => {
    weekReruns = [rerun({ id: 6, date: '2026-12-18', mine: true })];
    candidates = [moveFit({ end_time: '16:00', cut: false })];
    await open('/timetable');
    await click('Replay: Brunchtime, Fr 14:00–16:00');
    await click('Edit');
    expect(text(card()!.querySelector('h2'))).toBe('Edit replay');
    expect(text(card()!.querySelector('.picked-name'))).toBe('Brunchtime #31 · Replay 1 of 2');
    expect(text(card()!.querySelector('.facts'))).toBe('Length2 h · 14:00–16:00');
    // A rerun only moves: no edges.
    expect(ghost()!.querySelector('.edge')).toBeNull();
    candidates = [moveFit({ end_time: '16:00', cut: true })];
    await set(field('Start'), '15:00');
    expect(text(card()!.querySelector('.notice'))).toBe('Needs 2 h; it gets cut at 16:00.');
    await click('Save', card()!);
    expect(calls).toEqual([
      'PUT /api/shows/42/reruns/6 {"date":"2026-12-18","start_time":"15:00","cut":true}',
    ]);
  });

  it('refuses a rerun at a taken time or before its premiere', async () => {
    weekReruns = [rerun({ id: 6, date: '2026-12-18', mine: true })];
    candidates = [moveFit(null)];
    await open('/timetable');
    await click('Replay: Brunchtime, Fr 14:00–16:00');
    await click('Edit');
    expect(text(card()!.querySelector('.field-error'))).toBe('Another replay or show plays then.');
    expect(button('Save', card()!).disabled).toBe(true);
    candidates = [moveFit(null, true)];
    await set(field('Date'), '2026-12-19');
    expect(text(card()!.querySelector('.field-error'))).toBe(
      'A replay plays only after its episode.'
    );
  });

  it('moves a playlist time with the weekdays and Time; the other days stay', async () => {
    Object.assign(info.slots[0], { days: [1, 3] });
    await open('/timetable');
    root.querySelector<HTMLElement>('[aria-label="Playlist: Dub, Mi 18:00–22:00"]')!.click();
    await settle();
    await click('Edit');
    expect(button('Mo', card()!).getAttribute('aria-pressed')).toBe('true');
    expect(button('Mi', card()!).getAttribute('aria-pressed')).toBe('true');
    // Do joins; taking off Mi, the clicked day, moves the card to the next picked day.
    await click('Do', card()!);
    await click('Mi', card()!);
    await click('Later', card()!);
    expect(ghost()!.parentElement).toBe(column(3));
    // Mo stays: a copy of the new time shows there, the old Mo block hides.
    const copy = root.querySelector('.hour-mark.copy')!;
    expect(copy.parentElement).toBe(column(0));
    expect(text(copy)).toBe('19:00–23:00');
    expect(root.querySelectorAll('.hour-mark.copy')).toHaveLength(1);
    await click('Save', card()!);
    expect(calls.pop()).toBe(
      'PUT /api/playlist-slots/1 {"playlist_id":1,"days":[1,4],"start":"19:00","end":"23:00","every":1,"week":null,"cut":false,"target":"all","variant_ids":[]}'
    );
  });

  it('drags a playlist time and turns it red over another one', async () => {
    await open('/timetable');
    await click('Edit');
    const times = () => [
      card()!.querySelector('.days [aria-pressed="true"]')!.getAttribute('aria-label'),
      boxText('Time'),
      boxText('Length'),
    ];
    await drag(100, 0);
    expect(times()).toEqual(['Do', 'Time 18:00', 'Length 4 h']);
    // Fr 20:00–00:00 is Dub's other time: red, and the drop jumps back.
    await drag(100, 56);
    expect(times()).toEqual(['Do', 'Time 18:00', 'Length 4 h']);
    await drag(0, 56, 'bottom');
    expect(times()).toEqual(['Do', 'Time 18:00', 'Until 00:00']);
  });

  it('drags a new item by its body and edges, and the form follows', async () => {
    freeDo();
    await open('/timetable');
    await click('Standard: House, Do 18:00–00:00');
    await click('Episode', card()!);
    await drag(0, 28, undefined, markOf()!);
    expect(markOf()!.style.top).toBe('533px');
    expect(text(card())).toContain('Free until 00:00');
    expect(button('Book · 19:00–21:00', card()!)).toBeTruthy();
    await drag(0, 28, 'bottom', markOf()!);
    expect(markOf()!.style.height).toBe('82px');
    expect(button('Book · 19:00–22:00', card()!)).toBeTruthy();
    // Do 12:00–18:00 is a playlist time: red, and the drop jumps back.
    markOf()!.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0 }));
    window.dispatchEvent(new MouseEvent('pointermove', { clientY: -56 }));
    await settle();
    expect(markOf()!.classList).toContain('bad');
    window.dispatchEvent(new MouseEvent('pointerup', {}));
    await settle();
    expect(markOf()!.style.top).toBe('533px');
    expect(markOf()!.classList).not.toContain('bad');
    // A rerun is as long as its episode: no edges; a move asks for the new hour.
    await click('‹ Back', card()!);
    expect(markOf()!.style.height).toBe('82px');
    await click('Replay', card()!);
    expect(markOf()!.querySelector('.edge')).toBeNull();
    await drag(0, 28, undefined, markOf()!);
    const asked = vi.mocked(fetch).mock.calls.map(([url]) => String(url));
    expect(asked).toContain('/api/reruns/candidates?date=2026-12-17&start_time=20%3A00');
  });

  it('marks the free hours a drag goes over, and the form keeps them', async () => {
    freeDo();
    await open('/timetable');
    const free = button('Standard: House, Do 18:00–00:00');
    /** Presses 14 px into the free time (18:00) and lets go `dy` px lower. */
    async function sweep(dy: number) {
      free.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0, clientY: 14 }));
      window.dispatchEvent(new MouseEvent('pointermove', { clientY: 14 + dy }));
      await settle();
      const red = markOf()!.classList.contains('bad');
      window.dispatchEvent(new MouseEvent('pointerup', {}));
      // The click at the end of the drag marks no single hour.
      free.click();
      await settle();
      return red;
    }
    expect(await sweep(60)).toBe(false);
    expect(markOf()!.style.top).toBe('505px');
    expect(markOf()!.style.height).toBe('82px');
    await click('Episode', card()!);
    expect(button('Book · 18:00–21:00', card()!)).toBeTruthy();
    await click('‹ Back', card()!);
    await click('Playlist', card()!);
    await click('Dub', card()!);
    expect(button('Add · 18:00–21:00', card()!)).toBeTruthy();
    // Up over Do's playlist time: red, and the drop leaves the pressed hour.
    expect(await sweep(-64)).toBe(true);
    expect(markOf()!.style.top).toBe('505px');
    expect(markOf()!.style.height).toBe('26px');
    expect(text(card()!.querySelector('h2'))).toBe('Plan this hour');
  });

  it('works without playlists on the server', async () => {
    weekReruns = [rerun({})];
    await open('/timetable', false, 'host', false);
    const urls = vi.mocked(fetch).mock.calls.map(([url]) => String(url).split('?')[0]);
    expect(urls).not.toContain('/api/playlists');
    await click('Filter');
    expect([...root.querySelectorAll('label')].map(text)).toEqual([
      'Episodes',
      'Replays',
      'Only mine',
    ]);
    expect(labels().filter((l) => !l!.startsWith('Off air'))).toEqual([
      'Replay: Brunchtime, Di 14:00–16:00',
      'Episode: WLB, So 10:00–12:00',
    ]);
    expect(text(root.querySelector('.legend'))).not.toContain('playlist');
    await click('Off air: nothing plays, Do 00:00–00:00');
    await click('Playlist', card()!);
    expect(side()).toContain('Only people who may change playlists can add one.');
    expect(() => button('Add to the week', root)).toThrow();
  });
});

describe('jingles', () => {
  it('adds a jingle on the Jingles tab and ticks it there', async () => {
    await open('/playlists/1/jingles');
    tracks.jingles.push(track(40, 'New ID', '', { length: 7 }));
    info.jingles.tracks = 6;
    await drop('new-id.mp3');
    expect(calls).toEqual([
      'POST /api/playlists/jingles/tracks',
      'PUT /api/playlists/1 {"jingle_set":{"jingle_minutes":20,"jingle_picks":[8,9,10,40]}}',
    ]);
    expect(root.querySelectorAll('tbody tr')).toHaveLength(6);
  });

  it('adds a jingle to a playlist without a pick list as it is', async () => {
    await open('/playlists/2/jingles');
    await drop('new-id.mp3');
    expect(calls).toEqual(['POST /api/playlists/jingles/tracks']);
  });

  it('names an upload that failed', async () => {
    failing['/api/playlists/jingles/tracks'] = 'Not an audio file.';
    await open('/playlists/1/jingles');
    await drop('cover.jpg');
    expect(text(root.querySelector('.failed'))).toBe('cover.jpg: Not an audio file.');
    await click('Close this message');
    expect(root.querySelector('.failed')).toBeNull();
  });

  it('removes a jingle for every playlist after asking', async () => {
    tracks.jingles[1].can_remove = false;
    await open('/playlists/1/jingles');
    expect(() => button('Remove Moafunk ID 2')).toThrow();
    await click('Remove Moafunk ID 1');
    expect(text(dialog())).toContain(
      'Moafunk ID 1 is deleted for every playlist. This cannot be undone.'
    );
    expect(calls).toEqual([]);
    await click('Remove');
    expect(calls).toEqual(['DELETE /api/playlists/jingles/tracks/8']);
    expect(dialog()).toBeNull();
    expect(root.querySelectorAll('tbody tr')).toHaveLength(4);
  });

  it('orders the jingles with the arrow keys on Playlist settings, without upload', async () => {
    await open('/playlist-settings', false, 'admin');
    const all = root.querySelector('[data-tour="pl-tracks"]')!;
    expect(all.querySelector('.drop')).toBeNull();
    button('Move Moafunk ID 2').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp' }));
    await settle();
    await vi.waitFor(
      () => expect(calls).toEqual(['PUT /api/playlists/jingles/order {"tracks":[9,8,10,11,12]}']),
      2000
    );
    expect(text(all.querySelector('.foot'))).toBe(
      'Drag a jingle to move it. Playlists with Shuffle off play the jingles in this order.'
    );
  });

  it('says per playlist how jingles play, switches and sets them on Playlist settings', async () => {
    info.playlists[1].jingles = false;
    await open('/playlist-settings', false, 'admin');
    expect([...root.querySelectorAll('.lists .list-text')].map(text)).toEqual([
      'DubAfter 20+ minutes · 3 jingles',
      'HouseNo jingles',
    ]);
    await click('Jingles in House');
    const pencil = [...root.querySelectorAll('a')].find(
      (a) => text(a) === 'Jingle settings of Dub'
    )!;
    pencil.click();
    await settle();
    expect(router.currentRoute.value.fullPath).toBe('/playlists/1/jingles');
    await click('Fewer minutes between jingles');
    expect(calls).toEqual([
      'PUT /api/playlists/2 {"jingles":true}',
      'PUT /api/playlists/1 {"jingle_set":{"jingle_minutes":15,"jingle_picks":[8,9,10],"jingle_new":false}}',
    ]);
  });

  it('says when there are none', async () => {
    info.jingles.tracks = 0;
    tracks.jingles = [];
    await open('/playlist-settings', false, 'admin');
    expect(text(root.querySelector('.none'))).toBe(
      'No jingles yetAdd them on a playlist: Jingles tab.'
    );
    app!.unmount();
    await open('/playlists/1/jingles');
    expect(text(root.querySelector('.none-yet'))).toBe(
      'No jingles yetAdd the first one: Add jingles.'
    );
    expect(tabTexts()[2]).toBe('Jingles · No jingles yet · every 20 min');
  });
});

describe('Playlist settings', () => {
  it('saves only a change, and warns when the music restarts', async () => {
    await open('/playlist-settings', false, 'admin');
    expect(button('Save').disabled).toBe(true);
    await click('More: time until the same artist plays again');
    expect(text(root)).toContain('90 min');
    expect(root.querySelector('.warn')).toBeNull();
    await click('Less: fade between tracks');
    await click('Less: fade between tracks');
    expect(text(root)).toContain('Off');
    expect(text(root.querySelector('.warn'))).toBe(
      'Saving restarts the music. Listeners hear the backup track for a few seconds.'
    );
    await type(root.querySelector('select')!, '1', 'change');
    await click('Save');
    expect(calls).toEqual([
      'PUT /api/playlists/settings {"standard":1,"shuffle":true,"jingles":true,"jingle_minutes":20,"fade":0,"same_loudness":true,"artist_minutes":90,"standard_variants":[]}',
    ]);
    expect(button('Save').disabled).toBe(true);
  });

  it('can leave the empty hours off air', async () => {
    await open('/playlist-settings', false, 'admin');
    const select = root.querySelector('select')!;
    expect([...select.options].map(text)).toEqual(['Dub', 'House', 'Nothing: off air']);
    select.selectedIndex = 2;
    select.dispatchEvent(new Event('change'));
    await settle();
    expect(text(root)).toContain('The station is off air then.');
    await click('Save');
    expect(calls[0]).toMatch(/^PUT \/api\/playlists\/settings \{"standard":null,/);
  });

  it('shows the minutes of new playlists only with Jingles on', async () => {
    await open('/playlist-settings', false, 'admin');
    expect(() => button('More: minutes between jingles')).not.toThrow();
    await click('Jingles in new playlists');
    expect(() => button('More: minutes between jingles')).toThrow();
  });

  it('is in the Configuration menu of admins only where playlists are set up', async () => {
    await open('/playlist-settings', true, 'admin');
    const items = () => [...root.querySelectorAll('a')].map(text);
    expect(items()).toContain('Playlist settings');
    useAuthStore().user = { id: 1, username: 'anton', role: 'admin', playlists: false };
    await settle();
    expect(items()).not.toContain('Playlist settings');
  });
});

describe('variants and links', () => {
  it('shows one tab per variant and only its tracks there', async () => {
    withVariants();
    await open('/playlists/1');
    const tabs = [...root.querySelectorAll('[role="tab"]')].map(text);
    expect(tabs).toEqual(['All tracks · 29', 'Late night · 9', 'Warm-up · 7', 'Peak time · 6']);
    expect(tabTexts()[0]).toBe('Tracks · 29 · 2 h 25 min · 3 variants · Shuffle');
    expect(rowsText()).toEqual(['Night Bus', 'Slow Tide', 'Warm Air']);
    expect(text(root.querySelector('.link-text'))).toBe(
      'Linked from House · Warm-up4 tracks. Read only. Follows the source: new tracks there show up here.'
    );
    await click('Peak time · 6');
    expect(button('Peak time · 6').getAttribute('aria-selected')).toBe('true');
    expect(text(root.querySelector('.none'))).toBe(
      'No tracks in Peak time yetPick tracks from All tracks.'
    );
    await click('Late night · 9');
    expect(text(root.querySelector('.variant-text'))).toBe(
      'Late night · 9 of 29 tracksA part of Dub. Its tracks stay in All tracks.'
    );
    expect(rowsText()).toEqual(['Night Bus', 'Warm Air']);
    expect(text(root.querySelector('.foot'))).toBe(
      'The minus takes a track out of this variant only. It stays in All tracks.'
    );
    await click('Take Night Bus out of Late night');
    expect(calls).toEqual(['PUT /api/playlist-variants/11/tracks {"track_ids":[30]}']);
    expect(rowsText()).toEqual(['Warm Air']);
  });

  it('picks the tracks of a variant over all tracks', async () => {
    withVariants();
    await open('/playlists/1');
    await click('Warm-up · 7');
    await click('Pick tracks');
    const boxes = [...root.querySelectorAll<HTMLInputElement>('tbody input[type="checkbox"]')];
    expect(boxes.map((b) => b.checked)).toEqual([true, false, false]);
    boxes[2].click();
    await settle();
    await click('Done');
    expect(calls).toEqual(['PUT /api/playlist-variants/12/tracks {"track_ids":[1,30]}']);
  });

  it('makes a variant with a new name only', async () => {
    withVariants();
    await open('/playlists/1');
    await click('New variant');
    const name = root.querySelector<HTMLInputElement>('.line-form input')!;
    await type(name, ' late NIGHT');
    expect(text(root.querySelector('.line-form .field-error'))).toBe('This name is taken.');
    expect(button('Create').disabled).toBe(true);
    await type(name, 'Deep · Dark');
    expect(text(root.querySelector('.line-form .field-error'))).toBe('The name cannot have “·”.');
    await type(name, 'Deep ');
    expect(text(root.querySelector('.line-form .hint'))).toBe(
      'It starts empty. Then tick the tracks it plays.'
    );
    await click('Create');
    expect(calls).toEqual(['POST /api/playlists/1/variants {"name":"Deep"}']);
  });

  it('says which playlists lose a track through a link, and removes it there too', async () => {
    withVariants();
    await open('/playlists/1');
    await click('Remove Night Bus');
    expect([...dialog()!.querySelectorAll('p')].map(text)).toEqual([
      'Night Bus leaves Dub and its variants Late night and Warm-up. The file stays in the track library.',
      'Groove links Dub. Night Bus leaves Groove too.',
    ]);
    await click('Remove');
    expect(calls).toEqual(['DELETE /api/playlists/1/tracks/1?force=true']);
    expect(dialog()).toBeNull();
  });

  it('names the playlists the server knows, then removes the track there too', async () => {
    withVariants();
    unused();
    conflicts['DELETE /api/playlists/1/tracks/2'] = { error: 'In use.', playlists: ['Techno'] };
    await open('/playlists/1');
    await click('Remove Slow Tide');
    expect(text(dialog())).not.toContain('too.');
    await click('Remove');
    expect(text(dialog())).toContain('Slow Tide leaves Techno too.');
    await click('Remove');
    expect(calls).toEqual([
      'DELETE /api/playlists/1/tracks/2',
      'DELETE /api/playlists/1/tracks/2?force=true',
    ]);
    expect(dialog()).toBeNull();
  });

  it('does not delete a variant the week plan, a link or the empty hours use', async () => {
    withVariants();
    await open('/playlists/1');
    await click('Late night · 9');
    await click('Delete Late night');
    expect(text(dialog()!.querySelector('p'))).toBe(
      "Late night can't be deleted. It plays Fr 20:00–00:00, is in the random pool of Do 12:00–16:00, and Groove links it. Change those first."
    );
    await click('OK');
    expect(calls).toEqual([]);
    app!.unmount();

    unused();
    conflicts['DELETE /api/playlist-variants/12'] = {
      error: 'Standard use this variant. It stays.',
      used_by: ['Standard'],
      uses: [{ kind: 'standard', name: 'Standard' }],
    };
    await open('/playlists/1');
    await click('Warm-up · 7');
    await click('Delete Warm-up');
    expect(text(dialog())).toContain('The tracks stay in Dub.');
    await click('Delete');
    expect(text(dialog())).toContain(
      "Warm-up can't be deleted. It plays in the empty hours. Change those first."
    );
    await click('OK');
    await click('Peak time · 6');
    await click('Delete Peak time');
    await click('Delete');
    expect(calls).toEqual(['DELETE /api/playlist-variants/12', 'DELETE /api/playlist-variants/13']);
    expect(dialog()).toBeNull();
  });

  it('does not delete a playlist another one links', async () => {
    withVariants();
    await open('/playlists/1');
    expect(text(root)).toContain('Groove links Dub · Late night. Changes here show up there.');
    await click('Edit');
    await click('Delete playlist');
    expect(text(dialog())).toContain(
      "Dub can't be deleted. Groove links Dub · Late night. Remove that link first."
    );
    expect(() => button('Delete')).toThrow();
    await click('OK');
    app!.unmount();

    info.playlists.pop();
    conflicts['DELETE /api/playlists/1'] = {
      error: 'In use.',
      used_by: ['Techno'],
      uses: [{ kind: 'link', name: 'Techno' }],
    };
    await open('/playlists/1');
    await click('Edit');
    await click('Delete playlist');
    await click('Delete');
    expect(text(dialog())).toContain(
      "Dub can't be deleted. Techno links it. Remove that link first."
    );
    expect(router.currentRoute.value.path).toBe('/playlists/1');
  });

  it('warns before the delete when the empty hours play the variant', async () => {
    withVariants();
    unused();
    info.standard_variants = [13];
    await open('/playlists/1');
    await click('Peak time · 6');
    await click('Delete Peak time');
    expect(text(dialog()!.querySelector('p'))).toBe(
      "Peak time can't be deleted. It plays in the empty hours. Change those first."
    );
    expect(() => button('Delete')).toThrow();
  });

  it('names the week plan entries the server knows', async () => {
    withVariants();
    unused();
    conflicts['DELETE /api/playlist-variants/13'] = {
      error: 'In use.',
      used_by: ['Week plan Sa 10:00–12:00', 'Week plan So 08:00–10:00', 'Techno'],
      uses: [
        { kind: 'time', name: 'Week plan Sa 10:00–12:00' },
        { kind: 'random', name: 'Week plan So 08:00–10:00' },
        { kind: 'link', name: 'Techno' },
      ],
    };
    await open('/playlists/1');
    await click('Peak time · 6');
    await click('Delete Peak time');
    await click('Delete');
    expect(text(dialog()!.querySelector('p'))).toBe(
      "Peak time can't be deleted. It plays Sa 10:00–12:00, is in the random pool of So 08:00–10:00, and Techno links it. Change those first."
    );
  });

  it('says a standard playlist the server keeps', async () => {
    unused();
    conflicts['DELETE /api/playlists/1'] = {
      error: 'An admin must make another playlist the standard first',
      used_by: ['Standard'],
      uses: [{ kind: 'standard', name: 'Standard' }],
    };
    await open('/playlists/1');
    await click('Edit');
    await click('Delete playlist');
    await click('Delete');
    expect(text(dialog())).toContain(
      "Dub can't be deleted. It is the standard playlist. An admin must make another playlist the standard first."
    );
  });

  it('shows the times with what they play, and the rest of the station quiet', async () => {
    withVariants();
    withJazz();
    // Do: a random time whose pick is Late night; Sa: one without its pick yet.
    info.slots.push({ ...info.slots[2], id: 12, days: [6], picks: {} });
    await open('/playlists/1/when');
    const blocks = (sel: string) =>
      [...root.querySelectorAll(`.grid .block${sel}`)].map((b) => b.getAttribute('aria-label'));
    expect(blocks('.plan:not(.other)')).toEqual([
      'Mi 18:00–19:00 All tracks',
      'Mi 21:00–22:00 All tracks',
      'Do 12:00–16:00 Late night',
      'Fr 20:00–00:00 Late night + Peak time',
      'Sa 12:00–16:00 Random: Late night or Warm-up',
    ]);
    expect(blocks('.other')).toEqual([JAZZ, 'Episode: UNHEARD, Mi 19:00–21:00']);
    expect(text(root.querySelector('.legend'))).toBe(
      'DubOther playlistsEpisodeReplayEmpty hours: standard playlist'
    );
  });
});

describe('Add tracks', () => {
  it('ticks an upload into the variant of the tab', async () => {
    withVariants();
    await open('/playlists/1');
    await click('Late night · 9');
    await click('Add tracks');
    tracks[1].push(track(40, 'Static Rain', 'Artist R', { length: 404 }));
    expect(text(dialog()!.querySelector('h2'))).toBe('Add tracks to Dub · Late night');
    expect(button('Late night').getAttribute('aria-pressed')).toBe('true');
    await drop('rain.mp3');
    expect(calls).toEqual([
      'POST /api/playlists/1/tracks',
      'PUT /api/playlist-variants/11/tracks {"track_ids":[1,30,40]}',
    ]);
    expect(text(dialog()!.querySelector('.uploads li'))).toBe(
      '✓rain.mp3Added · 6:44 · Static Rain · Artist R'
    );
  });

  it('does not upload a file the library has: it adds that track', async () => {
    withVariants();
    await open('/playlists/1');
    await click('Late night · 9');
    await click('Add tracks');
    bySha[SHA_OF_X] = libraryTrack(5, 'Old Demo', []);
    await drop('demo.mp3');
    expect(calls).toEqual([
      'POST /api/playlists/1/library-tracks {"track_ids":[5]}',
      'PUT /api/playlist-variants/11/tracks {"track_ids":[1,30,5]}',
    ]);
    expect(text(dialog()!.querySelector('.uploads li'))).toBe(
      '=demo.mp3Already in the track library. Added from there, not uploaded again.'
    );
  });

  it('does not upload a file the playlist has: it only ticks it into the variant', async () => {
    withVariants();
    await open('/playlists/1');
    await click('Late night · 9');
    await click('Add tracks');
    bySha[SHA_OF_X] = libraryTrack(2, 'Slow Tide', ['Dub']);
    await drop('tide.mp3');
    expect(calls).toEqual(['PUT /api/playlist-variants/11/tracks {"track_ids":[1,30,2]}']);
    expect(text(dialog()!.querySelector('.uploads li'))).toBe(
      '=tide.mp3Already in Dub. Ticked into Late night, nothing uploaded.'
    );
  });

  it('adds from the library and links another playlist', async () => {
    withVariants();
    await open('/playlists/1');
    await click('Add tracks');
    await click('From library');
    await type(dialog()!.querySelector('input')!, 'old');
    await vi.waitFor(() => expect(dialog()!.querySelectorAll('.found li')).toHaveLength(1), 2000);
    expect(text(dialog()!.querySelector('.found li'))).toBe(
      'Old Demo · Artist A · 5:36Not used yetAdd'
    );
    await click('Add Old Demo');
    expect(calls).toEqual(['POST /api/playlists/1/library-tracks {"track_ids":[5]}']);
    await click('Link');
    const rows = [...dialog()!.querySelectorAll('.links li')].map(text);
    expect(rows).toContainEqual(
      expect.stringContaining('GrooveGroove links Dub. That would loop.')
    );
    await click('Link House');
    expect(calls.pop()).toBe(
      'POST /api/playlists/1/links {"source_playlist_id":2,"source_variant_id":null}'
    );
  });
});

describe('week plan with variants', () => {
  it('names a time by what it plays, and a random time by its pick', async () => {
    withVariants();
    await open('/timetable');
    // One Playlist item: no Whole playlist, variant or random labels.
    const legend = text(root.querySelector('.legend'));
    expect(legend).toContain('Playlist');
    expect(legend).not.toContain('Whole playlist');
    expect(legend).not.toContain('Random variant');
    expect(root.querySelectorAll('.week .block.random, .week .block.variants')).toHaveLength(0);
    await click('Playlist: Dub · Late night, Do 12:00–16:00');
    const plays = [...root.querySelectorAll('.side .facts > div')].find(
      (d) => text(d.querySelector('dt')) === 'Plays'
    );
    expect(text(plays?.querySelector('dd'))).toBe('Random: Late night · 9 tracks · 45 min');
    expect(text(root.querySelector('.side [aria-live]'))).not.toContain('picked 7 days ahead');
  });

  it('books a random variant in the free time of a show', async () => {
    withVariants();
    booked = [
      { id: 71, date: '2026-12-17', start_time: '19:00', end_time: '21:00', name: 'UNHEARD' },
    ];
    await open('/playlists/1/when');
    await click('Episode: UNHEARD, Do 19:00–21:00');
    await choose('One random variant');
    await click('Late night · 9', dialog()!);
    expect(button('Book').disabled).toBe(true);
    await click('Warm-up · 7', dialog()!);
    await click('Book');
    expect(calls.pop()).toMatch(/"target":"random","variant_ids":\[11,12\]/);
  });
});

describe('Track library', () => {
  const rows = () =>
    [...root.querySelectorAll('tbody tr')].map((r) => text(r.querySelector('.name')));

  it('deletes a track still in playlists only after naming them', async () => {
    await open('/track-library', false, 'admin');
    expect(text(root.querySelector('.count'))).toBe('3 tracks · 1 not used');
    expect(text(root.querySelector('tbody tr'))).toBe(
      'Night BusArtist A · Dub · Late night, GrooveArtist ADub · Late night, Groove16.12.2026145:36'
    );
    expect(rows()).toEqual(['Night Bus', 'Slow Tide', 'Old Demo']);
    await click('Delete Night Bus');
    expect(text(dialog()!.querySelector('p'))).toBe(
      "It is still in these playlists: Dub · Late night, Groove. It leaves all of them and their variants, and stops playing there. This can't be undone."
    );
    await click('Keep it');
    expect(calls).toEqual([]);
    await click('Delete Night Bus');
    await click('Delete everywhere');
    expect(calls).toEqual(['DELETE /api/library/tracks/1?force=true']);
  });

  it('warns when a track came into a playlist meanwhile', async () => {
    conflicts['DELETE /api/library/tracks/5'] = { error: 'In use.', playlists: ['Dub'] };
    await open('/track-library', false, 'admin');
    await click('Delete Old Demo');
    expect(text(dialog()!.querySelector('p'))).toBe("This can't be undone.");
    await click('Delete');
    expect(text(dialog()!.querySelector('p'))).toContain('It is still in these playlists: Dub.');
    await click('Delete everywhere');
    expect(calls).toEqual([
      'DELETE /api/library/tracks/5',
      'DELETE /api/library/tracks/5?force=true',
    ]);
    expect(dialog()).toBeNull();
  });

  it('filters the tracks no playlist uses and deletes them all', async () => {
    await open('/track-library', false, 'admin');
    expect(() => button('Delete all 1')).toThrow();
    await click('Not used');
    expect(rows()).toEqual(['Old Demo']);
    await click('Delete all 1');
    await click('Delete all');
    expect(calls).toEqual(['DELETE /api/library/tracks/5']);
  });

  it('searches title and artist', async () => {
    await open('/track-library', false, 'admin');
    await type(root.querySelector('input')!, 'tide');
    await vi.waitFor(() => expect(rows()).toEqual(['Slow Tide']), 2000);
  });

  it('is in the Configuration menu of admins only where playlists are set up', async () => {
    await open('/track-library', true, 'admin');
    const items = () => [...root.querySelectorAll('a')].map(text);
    expect(items()).toContain('Track library');
    useAuthStore().user = { id: 1, username: 'anton', role: 'admin', playlists: false };
    await settle();
    expect(items()).not.toContain('Track library');
  });
});

describe('playlist tabs', () => {
  const cells = (name: string) => [...root.querySelectorAll(`tbody td.${name}`)].map(text);

  it('has three tabs with their facts', async () => {
    await open('/playlists/1');
    expect(tabTexts()).toEqual([
      'Tracks · 25 · 2 h 05 min · Shuffle',
      'When it plays · 2× a week · 8 h · On air until 22:00 · All tracks',
      'Jingles · 3 of 5 · every 20 min',
    ]);
    root.querySelectorAll<HTMLElement>('.pl-tabs a')[1].click();
    await settle();
    expect(router.currentRoute.value.name).toBe('playlist-when');
    expect(root.querySelector('[data-tour="pl-week"]')).not.toBeNull();
    expect(root.querySelector('[data-tour="pl-tracks"]')).toBeNull();
    root.querySelectorAll<HTMLElement>('.pl-tabs a')[2].click();
    await settle();
    expect(router.currentRoute.value.name).toBe('playlist-jingles');
    expect(root.querySelector('[data-tour="pl-jingles-all"]')).not.toBeNull();
    expect(root.querySelector('[data-tour="pl-week"]')).toBeNull();
  });

  it('says what plays next, and what is empty, off or not planned', async () => {
    info.now = null;
    Object.assign(info.playlists[0], { shuffle: false, jingles: false });
    Object.assign(info.playlists[1], { tracks: 0, seconds: 0 });
    await open('/playlists/1');
    expect(tabTexts()).toEqual([
      'Tracks · 25 · 2 h 05 min · In order',
      'When it plays · 2× a week · 8 h · Next Fr 20:00–00:00 · All tracks',
      'Jingles · Off',
    ]);
    app!.unmount();
    // The standard playlist.
    await open('/playlists/2');
    expect(tabTexts().slice(0, 2)).toEqual([
      'Tracks · No tracks yet',
      'When it plays · When nothing is planned',
    ]);
    app!.unmount();
    // Only in another week.
    info.slots = [{ ...info.slots[0], every: 0, week: '2026-12-28' }];
    await open('/playlists/1');
    expect(tabTexts()[1]).toBe(
      'When it plays · Not this week · Next Mi 30 Dec, 18:00–22:00 · All tracks'
    );
    app!.unmount();
    info.slots = [];
    await open('/playlists/1');
    expect(tabTexts()[1]).toBe('When it plays · Not planned');
  });

  it('sorts by plays, searches, hides columns and says when each track played', async () => {
    tracks[1] = [
      track(1, 'Night Bus', 'Artist A', {
        plays: 3,
        added_at: '2026-12-14 09:00:00',
        last_played_at: '2026-12-16T07:12:00Z',
        last_playlist: { id: 3, name: 'Groove' },
        also_in: [{ id: 3, name: 'Groove' }],
      }),
      track(2, 'Slow Tide', 'Artist B', {
        plays: 9,
        added_at: '2026-12-14 09:00:00',
        last_played_at: '2026-11-20T20:00:00Z',
        last_playlist: { id: 1, name: 'Dub' },
      }),
      track(3, 'Klar', 'Artist C', {
        plays: 0,
        added_at: '2026-12-15 10:00:00',
        last_played_at: null,
        last_playlist: null,
      }),
    ];
    await open('/playlists/1');
    expect(rowsText()).toEqual(['Slow Tide', 'Night Bus', 'Klar']);
    expect(cells('played')).toEqual([
      '3 weeks agoin Dub',
      'Today, 08:12in Groove',
      'Neveradded yesterday, 11:00',
    ]);
    expect(cells('also')).toEqual(['—', 'Groove', '—']);
    expect(cells('added')).toEqual(['jens14 Dec', 'jens14 Dec', 'jens15 Dec']);
    expect(text(root.querySelector('.plays-line'))).toBe('9× · last Fr 20 Nov');
    expect(text(root.querySelector('.counts'))).toBe(
      '3 tracks · 1 never played · 1 not played for 3 weeks'
    );

    await click('Title');
    expect(rowsText()).toEqual(['Klar', 'Night Bus', 'Slow Tide']);
    await type(root.querySelector<HTMLInputElement>('input[type="search"]')!, 'tide');
    expect(rowsText()).toEqual(['Slow Tide']);
    expect(text(root.querySelector('.counts'))).toBe('1 of 3 tracks · 1 not played for 3 weeks');
    await type(root.querySelector<HTMLInputElement>('input[type="search"]')!, '');

    await click('Columns');
    const box = (name: string) =>
      [...root.querySelectorAll('.columns label')]
        .find((l) => text(l) === name)!
        .querySelector('input')!;
    expect(box('Title').disabled).toBe(true);
    box('Artist').click();
    await settle();
    expect([...root.querySelectorAll('thead th')].map(text)).not.toContain('Artist');
    expect(localStorage.getItem('playlist-columns')).toBe('["artist"]');
    app!.unmount();
    await open('/playlists/1');
    expect([...root.querySelectorAll('thead th')].map(text)).not.toContain('Artist');
  });
});

describe('When it plays', () => {
  const side = () => root.querySelector<HTMLElement>('.side')!;
  const idle =
    'Plan DubClick a free hour to plan Dub there. Click a Dub time to change it.Add time';

  it('plans a free hour, changes its own time and removes it, all in the card', async () => {
    await open('/playlists/1/when');
    expect(text(side())).toBe(idle);
    await click('Standard: House, Do 00:00–00:00');
    expect(dialog()).toBeNull();
    // Another date, then a rhythm: as on the Timetable.
    await click('Later', side());
    await click('1 week', side());
    await click('Add · 01:00–03:00', side());
    expect(calls).toEqual([
      'POST /api/playlist-slots {"playlist_id":1,"days":[4],"start":"01:00","end":"03:00","every":1,"week":null,"cut":false,"target":"all","variant_ids":[]}',
    ]);
    expect(text(side())).toBe(idle);
    await click('Fr 20:00–00:00 All tracks');
    expect(text(side().querySelector('h2'))).toBe('Edit playlist time');
    expect(() => button('‹ Back')).toThrow();
    await click('Remove', side());
    expect(calls.pop()).toBe('DELETE /api/playlist-slots/2');
    expect(text(side())).toBe(idle);
  });

  it('starts Add time at the next free full hour', async () => {
    await open('/playlists/1/when');
    // Mi 18:00–22:00 is Dub, so the evening starts free at 22:00.
    await click('Add time');
    expect(() => button('Add · 22:00–00:00', side())).not.toThrow();
    await click('Cancel');
    expect(text(side())).toBe(idle);
    // A week that is over: this week again. A full one: the next week.
    await click('Previous week');
    await click('Add time');
    expect(() => button('Add · 22:00–00:00', side())).not.toThrow();
    expect(text(root.querySelector('.week h2'))).toBe('14.12.–20.12.');
    await click('Cancel');
    info.slots = [
      {
        ...info.slots[0],
        days: [1, 2, 3, 4, 5, 6, 7],
        start: '00:00',
        end: '00:00',
        every: 0,
        week: '2026-12-14',
      },
    ];
    app!.unmount();
    await open('/playlists/1/when');
    await click('Add time');
    expect(text(root.querySelector('.week h2'))).toBe('21.12.–27.12.');
    expect(() => button('Add · 00:00–02:00', side())).not.toThrow();
  });

  it('says why a time cannot be changed and that a replay goes first', async () => {
    info.slots.push({ ...info.slots[0], id: 12, days: [1], start: '10:00', end: '12:00' });
    weekReruns = [
      {
        id: 5,
        date: '2026-12-18',
        start_time: '14:00',
        end_time: '17:00',
        name: 'Night Bus Radio',
        state: 'planned',
      } as WeekRerun,
    ];
    await open('/playlists/1/when');
    await click('Mo 10:00–12:00 All tracks');
    expect(text(side())).toContain('Played. It can no longer be changed.');
    await click('Replay: Night Bus Radio, Fr 14:00–17:00');
    expect(text(side())).toContain('A replay goes first. Dub plays around it.');
    expect(dialog()).toBeNull();
  });

  it('hides the rest of the station with Filter, never its own times', async () => {
    withVariants();
    withJazz();
    await open('/playlists/1/when');
    await click('Filter');
    const boxes = [...root.querySelectorAll('.filters label')].map(text);
    expect(boxes).toEqual(['Episodes', 'Replays', 'Other playlists']);
    await check('Other playlists');
    expect(() => button(JAZZ)).toThrow();
    expect(() => button('Do 12:00–16:00 Late night')).not.toThrow();
    // The Timetable keeps its own switches.
    expect(localStorage.getItem('schedule_filters')).toBeNull();
    app!.unmount();
    await open('/playlists/1/when');
    expect(() => button(JAZZ)).toThrow();
  });

  it('shares a time with a playlist that plays every week', async () => {
    withJazz();
    await open('/playlists/1/when');
    await click(JAZZ);
    expect(text(dialog()!.querySelector('h2'))).toBe('Taken by Jazz');
    expect(text(dialog())).toContain('Playlist Jazz · Mo 12:00–15:00 · every week');
    expect(text(dialog())).toContain('No free Monday 12:00–15:00 in the next 8 weeks.');
    const weeks = () => [...dialog()!.querySelectorAll('.weeks li')].map(text);
    expect(weeks()).toEqual([
      'Mo 21 DecJazz',
      'Mo 28 DecDub',
      'Mo 4 JanJazz',
      'Mo 11 JanDub',
      'Mo 18 JanJazz',
      'Mo 25 JanDub',
    ]);
    await click('Every 4 weeks');
    expect(weeks().map((w) => (w.endsWith('Jazz') ? 'Jazz' : 'Dub'))).toEqual([
      'Jazz',
      'Dub',
      'Dub',
      'Dub',
      'Jazz',
      'Dub',
    ]);
    await click('Share time');
    expect(calls).toEqual([
      'POST /api/playlist-slots/9/share {"day":1,"every":4,"playlist_id":1,"cut":false,"target":"all","variant_ids":[]}',
    ]);
    expect(dialog()).toBeNull();
  });

  it('books the next free date when the other time has a rhythm', async () => {
    withJazz();
    info.slots[info.slots.length - 1] = {
      ...info.slots[info.slots.length - 1],
      every: 2,
      week: '2026-12-14',
    };
    await open('/playlists/1/when');
    await click(JAZZ);
    // Only Book the next free time: no Share.
    expect(dialog()!.querySelector('input[name="way"]')).toBeNull();
    expect(text(dialog())).toContain('Mo 21 Dec, 12:00–15:00 is free.');
    await click('Book');
    expect(calls.pop()).toBe(
      'POST /api/playlist-slots {"playlist_id":1,"days":[1],"start":"12:00","end":"15:00","every":0,"week":"2026-12-21","cut":false,"target":"all","variant_ids":[]}'
    );
    await click(JAZZ);
    const later = [...dialog()!.querySelectorAll('label')].find(
      (l) => text(l) === 'Also book the later free weeks'
    )!;
    later.querySelector('input')!.click();
    await settle();
    await click('Book');
    expect(calls.pop()).toMatch(/"every":1,"week":null/);
  });

  it('offers only the next free time for a show', async () => {
    withJazz();
    // Do: Dub does not play then.
    booked = [{ ...booked[0], date: '2026-12-17' }];
    await open('/playlists/1/when');
    await click('Episode: UNHEARD, Do 19:00–21:00');
    expect(text(dialog()!.querySelector('h2'))).toBe('Taken by the show UNHEARD');
    expect(text(dialog())).toContain('Show UNHEARD · booked for Do 17 Dec · 19:00–21:00');
    expect(text(dialog())).toContain('Do 24 Dec, 19:00–21:00 is free.');
    expect(text(dialog())).toContain(
      'A show keeps its time: its hosts book it. So there is no rhythm option here.'
    );
    expect(text(dialog())).toContain('Every week. A booked show still cuts in.');
    expect(() => button('Every 2 weeks')).toThrow();
    expect(dialog()!.querySelector('a')!.getAttribute('href')).toBe('/shows/71');
  });

  it('offers no date the playlist plays already', async () => {
    withJazz();
    await open('/playlists/1/when');
    // UNHEARD cuts into Dub's Mi 18:00–22:00; Dub has the other Wednesdays.
    await click('Episode: UNHEARD, Mi 19:00–21:00');
    expect(text(dialog())).toContain('No free Wednesday 19:00–21:00 in the next 8 weeks.');
    expect(button('Book').disabled || button('Book').getAttribute('aria-disabled') === 'true').toBe(
      true
    );
  });
});
