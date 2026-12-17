import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App } from 'vue';
import { createPinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router';
import NavBar from '@shared/components/NavBar.vue';
import type { PlaylistSettings, PlaylistsInfo, PlaylistTrack, TrackItem } from '../api';
import { useFlash } from '../composables/useFlash';
import { expectFlow } from '../flow/expectFlow';
import PlaylistJinglesPage from '../pages/PlaylistJinglesPage.vue';
import PlaylistPage from '../pages/PlaylistPage.vue';
import PlaylistSettingsPage from '../pages/PlaylistSettingsPage.vue';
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
  const list = { shuffle: true, jingles: true, jingle_minutes: 20, can_delete: true };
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
        standard: false,
        ...list,
      },
      {
        id: 2,
        name: 'House',
        created_by: 'anton',
        tracks: 42,
        seconds: 11400,
        jingle_picks: null,
        standard: true,
        ...list,
      },
    ],
    slots: [slot(1, [3], '18:00', '22:00'), slot(2, [5], '20:00', '00:00')],
    jingles: { tracks: 5, seconds: 56 },
  };
  settings = {
    standard: 2,
    shuffle: true,
    jingles: true,
    jingle_minutes: 20,
    fade: 2,
    same_loudness: true,
    artist_minutes: 60,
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
      if (path === '/api/playlists/settings') return Response.json(settings);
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

async function open(path: string, nav = false, role: 'host' | 'admin' = 'host') {
  router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/playlists', name: 'playlists', component: PlaylistsPage },
      { path: '/playlists/week', name: 'playlist-week', component: PlaylistWeekPage },
      { path: '/playlists/jingles', name: 'playlist-jingles', component: PlaylistJinglesPage },
      { path: '/playlists/:id(\\d+)', name: 'playlist', component: PlaylistPage },
      {
        path: '/playlist-settings',
        name: 'admin-playlist-settings',
        component: PlaylistSettingsPage,
      },
      { path: '/:rest(.*)', component: { render: () => h('div') } },
    ],
  });
  const pinia = createPinia();
  app = createApp({
    render: () =>
      h('div', [nav ? h(NavBar) : null, h(RouterView, { key: router.currentRoute.value.path })]),
  });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = {
    id: 1,
    username: role === 'host' ? 'lena' : 'anton',
    role,
    playlists: true,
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

  it('shows Playlist settings, and the admin menu', async () => {
    await open('/playlist-settings', true, 'admin');
    await expectFlow('admin-playlist-settings', root);
  });

  it('shows the jingles of one playlist', async () => {
    await open('/playlists/1');
    await click('Change');
    const popup = dialog()!;
    await expectFlow('playlist-jingle-set', popup);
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

  it('shows Shuffle and Jingles on a card only when they are on', async () => {
    info.playlists[0].shuffle = false;
    info.playlists[1].jingles = false;
    await open('/playlists');
    const labels = [...root.querySelectorAll('.pl-item')].map((c) =>
      text(c.querySelector('.labels'))
    );
    expect(labels).toEqual(['Jingles', 'Shuffle']);
    expect(root.querySelector('.pl-item [role="switch"]')).toBeNull();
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
  });

  it('says off air when nothing is planned and there is no standard', async () => {
    info.now = null;
    info.slots = [];
    info.playlists.forEach((p) => (p.standard = false));
    await open('/playlists');
    expect(strip()).toBe('Off airNothing is planned now.');
  });

  it('asks for the first playlist, then for tracks', async () => {
    info.now = null;
    info.playlists.forEach((p) => (p.tracks = 0));
    await open('/playlists');
    expect(strip()).toBe('Off airAdd tracks to a playlist.');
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

  it('switches shuffle at once and takes it back when the server says no', async () => {
    await open('/playlists/1');
    const how = () => text(root.querySelector('.pl-how'));
    expect(how()).toBe(
      'ShuffleOnTracks and jingles are mixed. Each track plays once before it starts again.' +
        'JinglesOnAfter 20+ minutes · 3 jingles. Change'
    );
    info.playlists[0].shuffle = false;
    await click('Shuffle');
    expect(calls).toEqual(['PUT /api/playlists/1 {"shuffle":false}']);
    expect(how()).toContain('Tracks and jingles play from top to bottom. Drag a track to move it.');
    failing['/api/playlists/1'] = 'The playlists are down.';
    await click('Jingles');
    expect(button('Jingles').getAttribute('aria-checked')).toBe('true');
    expect(useFlash().messages.value.map((m) => m.message)).toEqual(['The playlists are down.']);
  });

  it('says how it plays without jingles', async () => {
    info.playlists[0].jingles = false;
    info.playlists[0].shuffle = false;
    await open('/playlists/1');
    expect(text(root.querySelector('.pl-how'))).toBe(
      'ShuffleOffTracks play from top to bottom. Drag a track to move it.' +
        'JinglesOffNo jingles while this playlist plays.'
    );
    expect(() => button('Change')).toThrow();
  });

  it('sets the minutes and picks the jingles of this playlist', async () => {
    await open('/playlists/1');
    await click('Change');
    expect(text(dialog())).toContain('3 of 5 picked');
    await click('More minutes between jingles');
    for (const name of ['Moafunk ID 1', 'Moafunk ID 2', 'You hear Moafunk Radio']) {
      const box = [...dialog()!.querySelectorAll('label')].find((l) => text(l) === name);
      box!.querySelector('input')!.click();
      await settle();
    }
    expect(text(dialog())).toContain('Pick a jingle');
    expect(button('Save').disabled).toBe(true);
    dialog()!.querySelector<HTMLInputElement>('input[type="radio"]')!.click();
    await settle();
    expect(dialog()!.querySelector('.picks')).toBeNull();
    await click('Save');
    expect(calls).toEqual([
      'PUT /api/playlists/1 {"jingle_set":{"jingle_minutes":25,"jingle_picks":null}}',
    ]);
    expect(dialog()).toBeNull();
  });

  it('plays a track only here, with Played in the table', async () => {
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
      'Track',
      'Added by',
      'Played',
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

  it('shows the empty hours as off air without a standard', async () => {
    info.playlists.forEach((p) => (p.standard = false));
    await open('/playlists/week');
    expect(text(root.querySelector('.legend'))).toContain('Empty hours: off air');
    await click('Off air: nothing plays, Mo 00:00–00:00');
    expect(side()).toContain('Off airNothing plays');
    expect(side()).toContain('Nothing is planned, so the station is off air.');
  });

  it('has no Empty hours: admins pick the standard on Playlist settings', async () => {
    await open('/playlists/week');
    expect(root.querySelector('.side select')).toBeNull();
    expect([...root.querySelectorAll('h2')].map(text)).not.toContain('Empty hours');
  });
});

describe('jingles', () => {
  it('orders the jingles with the arrow keys', async () => {
    await open('/playlists/jingles');
    button('Move Moafunk ID 2').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp' }));
    await settle();
    await vi.waitFor(
      () => expect(calls).toEqual(['PUT /api/playlists/jingles/order {"tracks":[9,8,10,11,12]}']),
      2000
    );
    expect(text(root.querySelector('.foot'))).toBe(
      'Drag a jingle to move it. Playlists with Shuffle off play the jingles in this order.'
    );
  });

  it('says per playlist how jingles play, switches and sets them', async () => {
    info.playlists[1].jingles = false;
    await open('/playlists/jingles');
    expect([...root.querySelectorAll('.lists .text')].map(text)).toEqual([
      'DubAfter 20+ minutes3 jingles',
      'HouseNo jingles',
    ]);
    await click('Jingles in House');
    await click('Jingle settings of Dub');
    await click('Fewer minutes between jingles');
    await click('Save');
    expect(calls).toEqual([
      'PUT /api/playlists/2 {"jingles":true}',
      'PUT /api/playlists/1 {"jingle_set":{"jingle_minutes":15,"jingle_picks":[8,9,10]}}',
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
      'PUT /api/playlists/settings {"standard":1,"shuffle":true,"jingles":true,"jingle_minutes":20,"fade":0,"same_loudness":true,"artist_minutes":90}',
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
