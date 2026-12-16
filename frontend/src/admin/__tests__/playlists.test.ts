import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App } from 'vue';
import { createPinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router';
import NavBar from '@shared/components/NavBar.vue';
import type { PlaylistsInfo, PlaylistTrack, TrackItem } from '../api';
import { useFlash } from '../composables/useFlash';
import { expectFlow } from '../flow/expectFlow';
import PlaylistJinglesPage from '../pages/PlaylistJinglesPage.vue';
import PlaylistPage from '../pages/PlaylistPage.vue';
import PlaylistsPage from '../pages/PlaylistsPage.vue';
import PlaylistWeekPage from '../pages/PlaylistWeekPage.vue';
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
const track = (id: number, title: string, artist: string, extra: Partial<TrackItem> = {}) => ({
  id,
  song_id: String.fromCharCode(96 + id),
  title,
  artist,
  length: 336,
  added_by: 'jens',
  can_remove: true,
  ...extra,
});

/** What the fake server has. A change is kept in `calls`, as "PUT /api/… {json}". */
let info: PlaylistsInfo;
let tracks: Record<string, TrackItem[]>;
let calls: string[];
/** Paths that answer with this error. */
let failing: Record<string, string>;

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
    week: null,
    cut: false,
  });
  const list = { shuffle: true, jingles: true, can_delete: true };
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
        standard: false,
        ...list,
      },
      {
        id: 2,
        name: 'House',
        created_by: 'anton',
        tracks: 42,
        seconds: 11400,
        standard: true,
        ...list,
      },
    ],
    slots: [slot(1, [3], '18:00', '22:00'), slot(2, [5], '20:00', '00:00')],
    jingles: { every: 4, shuffle: true, tracks: 5, seconds: 56 },
  };
  tracks = {
    1: [track(1, 'Night Bus', 'Artist A'), track(2, 'Slow Tide', 'Artist B')],
    jingles: [track(8, 'Moafunk ID 1', ''), track(9, 'Moafunk ID 2', '')],
  };
  calls = [];
  failing = {};
  useFlash().clear();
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
          [method, path, typeof init?.body === 'string' ? init.body : ''].join(' ').trim()
        );
      if (failing[path]) return Response.json({ error: failing[path] }, { status: 400 });
      if (method === 'POST' && path.endsWith('/tracks')) return Response.json({ added: true });
      if (method === 'POST' && path === '/api/playlists')
        return Response.json({ id: 7 }, { status: 201 });
      if (method !== 'GET') return new Response(null, { status: 204 });
      if (path === '/api/playlists') return Response.json(info);
      if (path === '/api/booked-times')
        return Response.json({
          times: [
            { id: 70, date: '2026-12-20', start_time: '10:00', end_time: '12:00', name: 'WLB' },
          ],
        });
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

async function open(path: string, nav = false) {
  router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/playlists', name: 'playlists', component: PlaylistsPage },
      { path: '/playlists/week', name: 'playlist-week', component: PlaylistWeekPage },
      { path: '/playlists/jingles', name: 'playlist-jingles', component: PlaylistJinglesPage },
      { path: '/playlists/:id(\\d+)', name: 'playlist', component: PlaylistPage },
      { path: '/:rest(.*)', component: { render: () => h('div') } },
    ],
  });
  const pinia = createPinia();
  app = createApp({
    render: () =>
      h('div', [nav ? h(NavBar) : null, h(RouterView, { key: router.currentRoute.value.path })]),
  });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = { id: 1, username: 'lena', role: 'host', playlists: true };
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
async function drop(...names: string[]) {
  const event = new Event('drop') as Event & { dataTransfer: unknown };
  event.dataTransfer = { files: names.map((n) => new File(['x'], n)) };
  root.querySelector('.drop')!.dispatchEvent(event);
  await settle();
}

describe('flow screens', () => {
  it('shows Playlists, and the nav item', async () => {
    await open('/playlists', true);
    await expectFlow('playlists', root);
  });

  it('shows one playlist', async () => {
    await open('/playlists/1', true);
    await expectFlow('playlist', root);
  });

  it('shows the week plan', async () => {
    await open('/playlists/week', true);
    await expectFlow('playlist-week', root);
  });

  it('shows the jingles', async () => {
    await open('/playlists/jingles', true);
    await expectFlow('playlist-jingles', root);
  });

  it('shows the popups', async () => {
    let popup: HTMLElement;
    await open('/playlists');
    await click('New playlist');
    popup = dialog()!;
    await expectFlow('playlist-new', popup);
    app!.unmount();

    await open('/playlists/1');
    await click('Remove Night Bus');
    popup = dialog()!;
    await expectFlow('playlist-remove-track', popup);
    await click('Cancel');
    await click('Edit');
    popup = dialog()!;
    await expectFlow('playlist-edit', popup);
    await click('Delete playlist');
    expect(text(dialog())).toContain(
      'Its 25 tracks and its 2 times in the week plan are deleted. This cannot be undone. House plays at those times.'
    );
    popup = dialog()!;
    await expectFlow('playlist-delete', popup);
    await click('Cancel');
    await click('Add time');
    popup = dialog()!;
    await expectFlow('playlist-slot', popup);
  });
});

describe('today bar', () => {
  it('marks a part without room for a name as short', async () => {
    info.slots = [{ ...info.slots[0], days: [1, 2, 3, 4, 5, 6, 7], start: '23:58', end: '00:00' }];
    await open('/playlists');
    const parts = [...root.querySelectorAll('.today .part')];
    expect(parts.map((p) => p.classList.contains('short'))).toEqual([false, true]);
  });
});

describe('nav', () => {
  it('has Playlists only where the server has them', async () => {
    await open('/playlists', true);
    const links = () => [...root.querySelectorAll('.nav-links a')].map(text);
    expect(links()).toEqual(['Dashboard', 'Shows', 'Playlists']);
    useAuthStore().user = { id: 1, username: 'lena', role: 'host', playlists: false };
    await settle();
    expect(links()).toEqual(['Dashboard', 'Shows']);
  });
});

describe('Playlists', () => {
  const strip = () => text(root.querySelector('.now-strip .now'));

  it('says what plays, what comes next and how today looks', async () => {
    await open('/playlists');
    expect(strip()).toBe(
      'Playing nowfrom DubNight Bus – Artist A2:145:36' +
        'Next trackSlow Tide – Artist BAfter DubHouse · from 22:00Next showWork Life Balance · So 10:00Skip track'
    );
    expect(text(root.querySelector('.today'))).toContain('Today · Mi 16.12. · now 20:24');
    expect([...root.querySelectorAll('.part')].map((p) => p.getAttribute('title'))).toEqual([
      'House 00:00–18:00',
      'Dub 18:00–22:00',
      'House 22:00–00:00',
    ]);
    expect([...root.querySelectorAll('.marks span')].map(text)).toEqual(['00', '18', '22', '24']);
  });

  it('switches shuffle at once and takes it back when the server says no', async () => {
    await open('/playlists');
    await click('Shuffle in Dub');
    expect(calls).toEqual(['PUT /api/playlists/1 {"shuffle":false}']);
    failing['/api/playlists/2'] = 'The playlists are down.';
    await click('Jingles in House');
    expect(button('Jingles in House').getAttribute('aria-checked')).toBe('true');
    expect(useFlash().messages.value.map((m) => m.message)).toEqual(['The playlists are down.']);
  });

  it('skips a track and waits for the next one', async () => {
    await open('/playlists');
    await click('Skip track');
    expect(calls).toEqual(['POST /api/playlists/skip']);
    expect(button('Skip track').disabled).toBe(true);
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

  it.each([
    [
      'a live show',
      { live: { name: 'BRUNCHTIME' }, now: null },
      'On air now BRUNCHTIME A show is live, so no playlist plays. After the show: Dub.',
    ],
    [
      'a jingle',
      { now: { ...PLAYING, jingle: 'Moafunk ID 1' } },
      'Jingle Moafunk ID 1 Dub goes on after it. Next track: Slow Tide – Artist B',
    ],
    [
      'playlists that are down',
      { state: 'down' as const, now: null },
      'Playlists down The backup track plays Live shows still work. You can still see the playlists, but not change them.',
    ],
  ])('shows %s without Skip track', async (_, change, expected) => {
    Object.assign(info, change);
    await open('/playlists');
    const main = root.querySelector('.now-strip .main')!;
    expect([...main.children].map(text).join(' ')).toBe(expected);
    expect(root.querySelector('.now-strip button')).toBeNull();
    const down = info.state === 'down';
    expect(button('New playlist').disabled).toBe(down);
    expect(button('Shuffle in Dub').disabled).toBe(down);
  });

  it('asks for the first playlist, then for tracks', async () => {
    info.now = null;
    info.playlists.forEach((p) => (p.tracks = 0));
    await open('/playlists');
    expect(strip()).toBe(
      'Nothing plays yet Listeners hear the backup track. Add tracks to a playlist.'
    );
    app!.unmount();
    info.playlists = [];
    info.slots = [];
    await open('/playlists');
    expect(text(root)).toContain('No playlist yet');
    expect(root.querySelector('.now-strip')).toBeNull();
    expect(button('New playlist').disabled).toBe(false);
  });
});

describe('one playlist', () => {
  it('marks the track that plays', async () => {
    await open('/playlists/1');
    expect(text(root.querySelector('.pl-top'))).toContain('Playing now · until 22:00');
    expect(text(root.querySelector('tr.now'))).toContain('Night Bus');
  });

  it('uploads files one after another and names the one that failed', async () => {
    await open('/playlists/1');
    failing['/api/playlists/1/tracks'] = 'notes.mp3 has no music we can play. It was not added.';
    await drop('notes.mp3');
    expect(text(root.querySelector('.failed'))).toBe(
      'notes.mp3 has no music we can play. It was not added.'
    );
    failing = {};
    calls = [];
    info.playlists[0].tracks = 27;
    tracks[1].push(track(3, 'One', ''), track(4, 'Two', ''));
    await drop('one.mp3', 'two.mp3');
    expect(calls).toEqual(['POST /api/playlists/1/tracks', 'POST /api/playlists/1/tracks']);
    expect(root.querySelector('.upload')).toBeNull();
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

  it('moves the standard here, the standard itself stays on', async () => {
    await open('/playlists/1');
    expect(text(root)).toContain('Off. House plays when nothing is planned.');
    button('Standard playlist').click();
    info.playlists[0].standard = true;
    info.playlists[1].standard = false;
    await settle();
    expect(calls).toEqual(['PUT /api/playlists/1 {"standard":true}']);
    expect(text(root)).toContain(
      'Also plays when nothing is planned. House is no longer the standard.'
    );
    expect(button('Standard playlist').disabled).toBe(true);
  });

  it('does not delete the standard while there are others', async () => {
    await open('/playlists/2');
    await click('Edit');
    expect(button('Delete playlist').disabled).toBe(true);
    expect(text(dialog())).toContain('Make another playlist the standard first.');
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

describe('week plan', () => {
  const side = () => text(root.querySelector('.side [aria-live]'));

  it('starts with what plays now and shows the block you click', async () => {
    await open('/playlists/week');
    expect(side()).toContain('Planned playlistDubPlaysMi · 18:00–22:00RepeatsEvery week');
    await click('Standard: House, Mo 00:00–00:00');
    expect(side()).toContain('Plays because nothing is planned.');
    await click('Show: WLB, So 10:00–12:00');
    expect(side()).toContain('Booked showWLBPlaysSo · 10:00–12:00');
    await click('Open episode');
    expect(router.currentRoute.value.path).toBe('/shows/70');
  });

  it('starts another week with nothing picked', async () => {
    await open('/playlists/week');
    await click('Next week');
    expect(text(root.querySelector('.week h2'))).toBe('21.12.–27.12.');
    expect(side()).toContain('Pick a block to see it here.');
  });

  it('plans an empty time for only this week, but never two playlists at once', async () => {
    await open('/playlists/week');
    await click('Standard: House, Mi 22:00–00:00');
    await click('Plan this time');
    const [from, to] = dialog()!.querySelectorAll<HTMLInputElement>('input[type="time"]');
    expect([from.value, to.value]).toEqual(['22:00', '00:00']);
    expect(button('Mi').getAttribute('aria-pressed')).toBe('true');
    await type(from, '21:00');
    expect(text(dialog())).toContain(
      'Mi 18:00–22:00 is taken by Dub. Only one playlist can play at a time.'
    );
    expect(button('Add').disabled).toBe(true);
    await type(from, '22:00');
    await type(dialog()!.querySelector('select')!, '2', 'change');
    const once = dialog()!.querySelectorAll<HTMLInputElement>('input[type="radio"]')[1];
    once.checked = true;
    once.dispatchEvent(new Event('change'));
    await settle();
    await click('Add');
    expect(calls).toEqual([
      'POST /api/playlist-slots {"playlist_id":2,"days":[3],"start":"22:00","end":"00:00","cut":false,"week":"2026-12-14"}',
    ]);
    expect(dialog()).toBeNull();
  });

  it('marks the days when Add is clicked without one', async () => {
    await open('/playlists/week');
    await click('Standard: House, Mi 22:00–00:00');
    await click('Plan this time');
    await click('Mi');
    await click('Add');
    expect(text(dialog()!.querySelector('.field-error'))).toBe('Pick a day');
    expect(calls).toEqual([]);
    await click('Fr');
    expect(dialog()!.querySelector('.field-error')).toBeNull();
  });

  it('changes and removes a time', async () => {
    await open('/playlists/week');
    await click('Edit');
    expect(text(dialog()!.querySelector('h2'))).toBe('Edit time');
    await click('Do');
    await click('Save');
    expect(calls.pop()).toBe(
      'PUT /api/playlist-slots/1 {"playlist_id":1,"days":[3,4],"start":"18:00","end":"22:00","cut":false,"week":null}'
    );
    await click('Remove');
    expect(calls).toEqual(['DELETE /api/playlist-slots/1']);
  });

  it('picks the standard playlist', async () => {
    await open('/playlists/week');
    await type(root.querySelector('.side select')!, '1', 'change');
    expect(calls).toEqual(['PUT /api/playlists/1 {"standard":true}']);
  });
});

describe('jingles', () => {
  it('sets how many tracks play between two jingles, 1 to 10', async () => {
    info.jingles.every = 9;
    await open('/playlists/jingles');
    button('More tracks').click();
    await nextTick();
    expect(button('More tracks').disabled).toBe(true);
    expect(root.querySelectorAll('.order i')).toHaveLength(20);
    await settle();
    expect(calls).toEqual(['PUT /api/playlists/jingles {"every":10}']);
  });

  it('switches shuffle and the jingles of one playlist', async () => {
    await open('/playlists/jingles');
    await click('Shuffle');
    await click('Jingles in House');
    expect(calls).toEqual([
      'PUT /api/playlists/jingles {"shuffle":false}',
      'PUT /api/playlists/2 {"jingles":false}',
    ]);
  });

  it('says when there are none', async () => {
    info.jingles.tracks = 0;
    tracks.jingles = [];
    await open('/playlists/jingles');
    expect(text(root.querySelector('.none'))).toBe(
      'No jingles yetAdd some, then they play between the tracks.'
    );
  });
});
