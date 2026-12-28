import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App } from 'vue';
import { createPinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router';
import { useAuthStore } from '../stores/auth';
import { useTourStore } from '../stores/tour';
import { TOURS } from '../tour/tours';
import { hostPage } from '../hostPage';
import { currentReplaceTarget } from '../replaceFile';
import type { EpisodeReruns, Rerun, SeriesHost, ShowDetail, User } from '../api';
import { newEdit, type RecordingEdit, type Snippet } from '../components/recording-editor/edit';
import { expectFlow } from '../flow/expectFlow';
import { config } from '@/config';
import {
  cropButton,
  cropClosed,
  cropDialog,
  cropper,
  loadCropImage,
  resetCropper,
  stubImages,
} from './cropFakes';

// jsdom does not implement font loading used by the composables barrel.
vi.hoisted(() => {
  vi.stubGlobal(
    'FontFace',
    class {
      load() {
        return Promise.resolve(this);
      }
    }
  );
  Object.defineProperty(document, 'fonts', { value: { add() {} }, configurable: true });
});

// Today's show page has its own tests.
vi.mock('../pages/ShowDetailPage.vue', () => ({
  __esModule: true,
  default: { render: () => h('div', "Today's show page") },
}));
// Like the real player: no file name, and 0:00 until its first Play.
vi.mock('../components/AudioPlayer.vue', () => ({
  __esModule: true,
  default: {
    props: ['src'],
    render(this: { src: string }) {
      return h('div', { class: 'audio-player', 'data-src': this.src }, 'Waveform 0:00 / 0:00');
    },
  },
}));

// The Studio and the live panel have their own tests (studio*.test.ts). Here
// they are stand-ins that show where the page puts them; `live.showId` is the
// episode this browser tab streams. `live.ready` is the Studio's Go Live state
// (soundcheck passed, input on, air time); its goLive streams episode 42.
// `live.backOnAir`: the Studio is the Back on air card, without a button row.
const live = vi.hoisted(() => ({
  showId: null as number | null,
  ready: null as import('vue').Ref<boolean> | null,
  backOnAir: null as import('vue').Ref<boolean> | null,
}));
vi.mock('../composables', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../composables')>()),
  liveStreamShowId: () => live.showId,
}));
vi.mock('../pages/flow/FlowLive.vue', async () => {
  const { defineComponent, h, ref } = await import('vue');
  live.ready = ref(false);
  live.backOnAir = ref(false);
  return {
    __esModule: true,
    default: defineComponent({
      props: { embedded: Boolean },
      emits: ['live'],
      setup(props, { emit, expose, slots }) {
        expose({
          checks: [
            { id: 'music', name: 'Music', state: 'ok', detail: 'Good · peak −9 dB' },
            { id: 'mic', name: 'Mic', state: 'running', detail: 'Now talk into the mic.' },
            { id: 'server', name: 'Server', state: 'pending', detail: 'Not checked yet' },
            { id: 'return', name: 'Return feed', state: 'pending', detail: 'Not checked yet' },
          ],
          canGoLive: live.ready,
          goingLive: false,
          goLiveError: null,
          goLive: async () => {
            live.showId = 42;
            emit('live');
          },
          backOnAir: live.backOnAir,
        });
        return () =>
          h('div', { class: 'studio-stub' }, [
            props.embedded ? 'Studio · embedded' : 'Studio',
            live.backOnAir!.value ? null : slots.next?.(),
          ]);
      },
    }),
  };
});
vi.mock('../pages/flow/StudioOnAir.vue', async () => {
  const { defineComponent, h } = await import('vue');
  const { useLiveSession } = await import('../liveSession');
  return {
    __esModule: true,
    default: defineComponent({
      props: { embedded: Boolean, shown: { type: Boolean, default: true } },
      setup(props) {
        // End Episode ends the live session; the page watches that (episode 42).
        const end = () => (useLiveSession().ended.value = { showId: 42 });
        return () =>
          h('div', { class: 'onair-stub', 'data-shown': String(props.shown) }, [
            props.embedded ? 'Live panel · embedded' : 'Live panel',
            h('button', { type: 'button', onClick: end }, 'End Episode'),
          ]);
      },
    }),
  };
});

// jsdom cannot decode audio; the upload goes on without peaks.
vi.mock('../../pages/waveformExtractor', () => ({
  extractWaveformPeaksJson: async () => undefined,
}));

vi.mock('cropperjs', () => import('./cropFakes'));

import HostEpisodePage from '../pages/HostEpisodePage.vue';
import HostAnnouncePage from '../pages/HostAnnouncePage.vue';
import type {
  Announcement,
  AnnouncementMeta,
  AnnouncementSlot,
  AnnouncementTime,
  TelegramOnAir,
} from '../api';

const FUTURE = '2099-01-04';
const PAST = '2020-01-05';

function episode(overrides: Partial<ShowDetail> = {}): ShowDetail {
  return {
    id: 42,
    title: 'Brunchtime #31',
    date: FUTURE,
    start_time: '12:00',
    end_time: '14:00',
    status: 'scheduled',
    show_type: 'external',
    created_at: '2026-10-01T10:00:00Z',
    artists: [],
    available_artists: [],
    artists_left: 4,
    host_user_id: 1,
    host_username: 'lena',
    created_by: 1,
    host_has_logged_in: true,
    stream_mode: 'live',
    series_slug: 'brunchtime',
    series_name: 'Brunchtime',
    series_instagram_handles: ['brunchtime', 'lena.brunch'],
    episode_status: 'upcoming',
    on_air: false,
    ...overrides,
  };
}

const BRUNCHTIME_SERIES = {
  id: 3,
  slug: 'brunchtime',
  name: 'Brunchtime',
  cover_url: null,
  rhythm: { repeat_rule: 'weekly', weekday: 7, start_time: '12:00', end_time: '14:00' },
  rhythm_line: 'Sundays · 12:00–14:00',
  instagram_handles: ['brunchtime'],
};

function announcement(slot: AnnouncementSlot, overrides: Partial<Announcement> = {}): Announcement {
  return {
    id: { pre: 1, onair: 2, post: 3 }[slot],
    show_id: 42,
    slot,
    channel: 'instagram',
    state: slot === 'onair' ? 'armed' : 'scheduled',
    scheduled_at: null,
    requested_at: null,
    headline: 'Sunday brunch',
    caption: 'Brunchtime is back this Sunday.',
    image_source: 'cover',
    image_key: null,
    layout: 'band',
    collaborator: slot !== 'onair',
    extra_collaborators: [],
    user_tags: [],
    sent_at: null,
    permalink: null,
    error: null,
    send_now: false,
    updated_at: '2026-10-20T10:00:00Z',
    ...overrides,
  };
}

/** Fr 23.10. · 18:00 Berlin (summer time). */
const FR_2310_1800 = '2026-10-23T16:00:00Z';

let app: App | undefined;
let root: HTMLDivElement;
let current: ShowDetail;
/** The signed-in user of `mount`. */
let viewerId = 1;
/** What the backend says the viewer may do (#1047): here the assigned host or the creator. */
function asViewer(s: ShowDetail): ShowDetail {
  const mine = s.host_user_id === viewerId || s.created_by === viewerId;
  return { can_edit: mine, can_manage: mine, ...s };
}
let announcements: Announcement[];
let times: AnnouncementTime[];
let saveError: Response | undefined;
/** Answers a rerun change (PUT) instead of the mock. */
let rerunError: Response | undefined;
let requests: { url: string; method: string; body: unknown }[];
let uploaded: FormData | undefined;
let soundcloud: Response;
let meta: AnnouncementMeta;
const ON = { soundcloud: true, instagram: true };
/** GET/PUT/DELETE /api/shows/42/telegram/onair (#1056); null: none yet. */
let telegramOnAir: TelegramOnAir | null;
function tgMessage(over: Partial<TelegramOnAir> = {}): TelegramOnAir {
  return {
    id: 1,
    show_id: 42,
    state: 'scheduled',
    text: 'We are live!',
    image_source: 'cover',
    image_key: null,
    silent: false,
    pin: true,
    sent_at: null,
    permalink: null,
    error: null,
    ...over,
  };
}
let photoUpload: Response | undefined;
/** Holds GET /api/series/brunchtime until it resolves. */
let seriesGate: Promise<void> | undefined;
/** GET /api/stream/status; null: not mocked (the page cannot tell who is on air). */
let streamStatus: { active: boolean; user?: string } | null;
/** The edit of the picked recording file (GET /api/shows/42/recording/edit). */
let recordingEdit: RecordingEdit | null;
let recordingSource: { url: string; duration: number | null } | null;
/** Its snippets for the post (PUT /api/shows/42/recording/snippets saves them). */
let recordingSnippets: Snippet[];
/** GET /api/calendar: ask to save the episode after Book (PUT /api/calendar/ask sets it). */
let askAfterBooking: boolean;
/** GET /api/shows/42/reruns. */
let reruns: EpisodeReruns;
/** A planned rerun of 2 hours; 00:00 is a night rerun time. */
const rerun = (id: number, date: string, start: string, extra: Partial<Rerun> = {}): Rerun => {
  const end = `${String((Number(start.slice(0, 2)) + 2) % 24).padStart(2, '0')}${start.slice(2)}`;
  return {
    id,
    number: id,
    starts_at: `${date}T${start}:00Z`,
    ends_at: `${date}T${end}:00Z`,
    date,
    start_time: start,
    end_time: end,
    state: 'planned',
    kind: start < '06:00' ? 'night' : 'day',
    set_by_host: false,
    reason: null,
    ...extra,
  };
};
/** GET /api/instagram-handles: whom the Social media card's Instagram field offers. */
const KNOWN_HANDLES = [
  { handle: 'jonas.dj', username: 'jonas' },
  { handle: 'lena.brunch', username: 'lena' },
  { handle: 'brunchtime', show: 'Brunchtime' },
];
const ACCOUNTS = [
  { id: 2, username: 'jonas' },
  { id: 4, username: 'kai' },
  { id: 1, username: 'lena' },
  { id: 3, username: 'mira' },
];

beforeEach(() => {
  current = episode();
  askAfterBooking = true;
  reruns = { can_edit: true, can_add: true, reruns: [], free: [] };
  announcements = [];
  recordingEdit = null;
  recordingSource = null;
  recordingSnippets = [];
  times = [];
  saveError = undefined;
  rerunError = undefined;
  requests = [];
  uploaded = undefined;
  meta = { paused: false, needs_approval: false, services: ON };
  telegramOnAir = null;
  photoUpload = undefined;
  seriesGate = undefined;
  streamStatus = null;
  soundcloud = Response.json({
    success: true,
    track_id: '555',
    track_url: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
  });
  root = document.createElement('div');
  document.body.appendChild(root);
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      const method = options?.method ?? 'GET';
      const body = typeof options?.body === 'string' ? JSON.parse(options.body) : undefined;
      requests.push({ url, method, body });
      if (url === '/api/shows/42' && method === 'GET') return Response.json(asViewer(current));
      if (url.startsWith('/api/shows/42/reruns')) {
        if (rerunError && method === 'PUT') return rerunError;
        const rid = Number(url.split('/')[5]);
        if (method === 'DELETE')
          reruns.reruns = reruns.reruns.map((r) => (r.id === rid ? { ...r, state: 'removed' } : r));
        if (method === 'PUT')
          reruns.reruns = reruns.reruns.map((r) =>
            r.id === rid ? { ...r, ...(body as object), set_by_host: true } : r
          );
        return Response.json(reruns);
      }
      if (url === '/api/shows/42' && method === 'PUT') {
        current = { ...current, ...(body as Partial<ShowDetail>) };
        return Response.json(current);
      }
      if (url === '/api/shows/42/booking')
        return Response.json({ success: true, series_slug: 'brunchtime' });
      if (url === '/api/instagram-handles') return Response.json(KNOWN_HANDLES);
      if (url === '/api/series/brunchtime/instagram' && method === 'PUT') {
        if (saveError) return saveError;
        const list = (body as { handles: string[] }).handles;
        current = { ...current, series_instagram_handles: list };
        return Response.json(list);
      }
      if (url === '/api/series/brunchtime') {
        await seriesGate;
        return Response.json({ ...BRUNCHTIME_SERIES, episodes: [] });
      }
      if (url === '/api/series/brunchtime/slots')
        return Response.json({
          slots: [{ date: '2099-01-11', start_time: '12:00', end_time: '14:00' }],
        });
      if (url === '/api/my-show')
        return Response.json({ assigned: true, shows: [{ ...current, artists: [] }] });
      if (url === '/api/shows/42/upload-recording' && method === 'POST') {
        uploaded = options?.body as FormData;
        const name = (uploaded.get('file') as File).name;
        current = { ...current, recording_filename: name, recording_url: `https://r2/${name}` };
        return Response.json({ success: true, key: `recordings/${name}` });
      }
      if (url === '/api/shows/42/soundcloud/upload' && method === 'POST') return soundcloud;
      if (url === '/api/shows/42/soundcloud/privacy' && method === 'POST') {
        const isPublic = (body as { public: boolean }).public;
        current = { ...current, soundcloud_public: isPublic };
        return Response.json({ success: true, track_id: '555', track_url: current.soundcloud_url });
      }
      if (url === '/api/shows/42/recording/edit')
        return Response.json({
          source: recordingSource,
          edit: recordingEdit,
          snippets: recordingSnippets,
          status: 'none',
          error: null,
          edited_url: null,
          rendered_at: null,
        });
      if (url === '/api/shows/42/recording/snippets' && method === 'PUT') {
        recordingSnippets = (body as { snippets: Snippet[] }).snippets;
        return Response.json({ source: recordingSource, edit: null, snippets: recordingSnippets });
      }
      if (url === '/api/shows/42/recording/peaks')
        return Response.json({ duration: 7120, per_second: 1, peaks: [0.4, 0.6] });
      if (url === '/api/shows/42/announcements') return Response.json(announcements);
      // Every host: where each slot is, without text, image or error.
      if (url === '/api/shows/42/announcements/status')
        return Response.json(
          announcements
            .filter((a) => a.state !== 'draft')
            .map((a) => ({
              slot: a.slot,
              channel: a.channel,
              state: a.state,
              scheduled_at: a.scheduled_at,
              sent_at: a.sent_at,
              permalink: a.state === 'sent' ? a.permalink : null,
              image_version: a.state === 'sent' ? a.updated_at : null,
            }))
        );
      if (url === '/api/shows/42/announcements/meta') return Response.json(meta);
      if (url === '/api/shows/42/telegram/onair') {
        if (method === 'PUT') telegramOnAir = tgMessage({ text: (body as { text: string }).text });
        else if (method === 'DELETE' && telegramOnAir)
          telegramOnAir = { ...telegramOnAir, state: 'cancelled' };
        return Response.json(telegramOnAir);
      }
      if (url === '/api/shows/42/announcements/uploads' && method === 'POST') {
        uploaded = options?.body as FormData;
        return photoUpload ?? Response.json({ image_key: 'shows/42/announcements/uploads/a.jpg' });
      }
      if (url.startsWith('/api/shows/42/announcements/slots?'))
        return Response.json({ slots: times });
      // Book a time: a time without a post is a draft; a set-up post keeps its state.
      const booked = url.match(/^\/api\/shows\/42\/announcements\/(pre|post)\/time$/)?.[1] as
        | AnnouncementSlot
        | undefined;
      if (booked && method === 'PUT') {
        if (saveError) return saveError;
        const at = (body as { scheduled_at: string }).scheduled_at;
        const old = announcements.find((a) => a.slot === booked && a.state !== 'cancelled');
        const saved =
          old && old.state !== 'draft'
            ? {
                ...old,
                state: old.state === 'waiting_soundcloud' ? ('scheduled' as const) : old.state,
                scheduled_at: at,
                requested_at: null,
              }
            : announcement(booked, { state: 'draft', headline: '', scheduled_at: at });
        announcements = [...announcements.filter((a) => a.slot !== booked), saved];
        return Response.json(saved);
      }
      const slot = url.match(/^\/api\/shows\/42\/announcements\/(pre|onair|post)$/)?.[1] as
        | AnnouncementSlot
        | undefined;
      if (slot && method === 'PUT') {
        if (saveError) return saveError;
        const saved = announcement(slot, body as Partial<Announcement>);
        announcements = [...announcements.filter((a) => a.slot !== slot), saved];
        return Response.json(saved);
      }
      if (slot && method === 'DELETE') {
        announcements = announcements.map((a) =>
          a.slot === slot ? { ...a, state: 'cancelled' } : a
        );
        return Response.json(announcements.find((a) => a.slot === slot));
      }
      if (url === '/api/shows/42/soundcloud/track') return new Response('', { status: 404 });
      if (url === '/api/stream/status' && streamStatus) return Response.json(streamStatus);
      if (url === '/api/hosts?admins=true') return Response.json(ACCOUNTS);
      if (url === '/api/calendar' || url === '/api/calendar/ask') {
        if (method === 'PUT') askAfterBooking = (body as { ask: boolean }).ask;
        return Response.json({
          feed_url: 'https://admin.example/api/calendar/feed/tok.ics',
          ask_after_booking: askAfterBooking,
        });
      }
      const hostOf = url.match(/^\/api\/shows\/42\/hosts(?:\/(\d+))?$/);
      if (hostOf) {
        let hosts: SeriesHost[] = current.hosts ?? [];
        if (method === 'POST') {
          const id = (body as { user_id: number }).user_id;
          const name = ACCOUNTS.find((a) => a.id === id)!.username;
          hosts = [...hosts, { user_id: id, username: name, role: 'episode' }];
        } else if (method === 'DELETE') {
          hosts = hosts.filter((h) => h.user_id !== Number(hostOf[1]));
        }
        current = { ...current, hosts };
        return Response.json(hosts);
      }
      throw new Error(`Unexpected API request: ${method} ${url}`);
    })
  );
});

afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
  live.showId = null;
  if (live.ready) live.ready.value = false;
  if (live.backOnAir) live.backOnAir.value = false;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function mount(
  role: User['role'] = 'host',
  userId = 1,
  state?: Record<string, number>,
  path = '/shows/42'
): Promise<Router> {
  const stub = (text: string) => ({ render: () => h('div', text) });
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/timetable', component: stub('Timetable screen') },
      { path: '/shows', component: stub('My Shows') },
      { path: '/shows/:slug/book', component: stub('Upload Your Set') },
      {
        path: '/shows/:id(\\d+)',
        component: hostPage(
          async () => HostEpisodePage,
          async () => (await import('../pages/ShowDetailPage.vue')).default
        ),
      },
      { path: '/shows/:id(\\d+)/announce/:slot(pre|post)', component: HostAnnouncePage },
      { path: '/shows/:id(\\d+)/edit-recording', component: stub('Edit recording page') },
      { path: '/shows/:slug', component: stub('Show page') },
      { path: '/stream/live', component: stub('Studio') },
      { path: '/stream/on-air', component: stub('On Air') },
      { path: '/dashboard', component: stub('Dashboard') },
      { path: '/profile', component: stub('Profile') },
    ],
  });
  const pinia = createPinia();
  app = createApp({ render: () => h(RouterView) });
  app.use(pinia).use(router);
  const username = { 1: 'lena', 2: 'jonas', 3: 'mira', 7: 'jonas' }[userId] ?? 'lena';
  useAuthStore(pinia).user = { id: userId, username, role };
  viewerId = userId;
  await router.push(state ? { path, state } : path);
  await router.isReady();
  app.mount(root);
  await settle();
  return router;
}

async function settle() {
  for (let i = 0; i < 6; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
}

const text = () => root.textContent ?? '';
/** Form fields outside the Social media card (it has the Instagram search). */
const detailsInputs = (selector: string) =>
  [...root.querySelectorAll(selector)].filter((e) => !e.closest('.promotion'));

/** A button by its aria-label (icon buttons have no text). */
const aria = (label: string) =>
  root.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);

/** Privacy on the open SoundCloud row: Edit, pick, Save. */
async function setPrivacy(choice: 'Public' | 'Private') {
  const inCard = (label: string) =>
    [...root.querySelectorAll<HTMLButtonElement>('.recording button')].find(
      (b) => b.textContent?.trim() === label
    )!;
  inCard('Edit').click();
  await nextTick();
  inCard(choice).click();
  await nextTick();
  inCard('Save').click();
}

function button(label: string): HTMLButtonElement {
  const found = [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === label);
  if (!found) throw new Error(`No button "${label}" in: ${text()}`);
  return found;
}

/** The post widget popup (teleported to <body>), or null. */
const dialog = () => document.body.querySelector<HTMLElement>('[role="dialog"]');

function dialogButton(label: string): HTMLButtonElement {
  const found = [...(dialog()?.querySelectorAll('button') ?? [])].find(
    (b) => b.textContent?.trim() === label
  );
  if (!found) throw new Error(`No button "${label}" in the popup: ${dialog()?.textContent}`);
  return found;
}

/** A status card of the episode page, by its title. */
function card(title: string): HTMLElement {
  const found = [...root.querySelectorAll<HTMLElement>('.ep-card')].find(
    (c) => c.querySelector('h2')?.textContent?.trim() === title
  );
  if (!found) throw new Error(`No card "${title}" in: ${text()}`);
  return found;
}

/** The titles of the cards with the yellow frame. */
const currentCards = () =>
  [...root.querySelectorAll('.ep-card.current h2')].map((h) => h.textContent?.trim());

/** The yellow (primary) buttons on the page. */
const yellow = () =>
  [...root.querySelectorAll('button.variant-primary')].map((b) => b.textContent?.trim());

const cardStatus = (title: string) => card(title).querySelector('.ep-status')?.textContent?.trim();

/** The tabs in order: the three steps of the bar, then the Instagram box in
 * the heading (flow rev 73). While Instagram is open the bar is gone (rev 74). */
const tabEls = () =>
  [...root.querySelectorAll<HTMLButtonElement>('.ep-step')].sort((a, b) =>
    a.id.localeCompare(b.id)
  );
/** Each tab: name, state (now, done, next) and whether it is selected (Instagram: open). */
const tabs = () =>
  tabEls().map((t) => ({
    name: t.querySelector('.tn')?.textContent?.trim(),
    state: ['done', 'now', 'next'].find((c) => t.classList.contains(c)),
    selected: (t.getAttribute('aria-selected') ?? t.getAttribute('aria-expanded')) === 'true',
  }));
/** Tab `i` (0–2 the steps, 3 the Instagram box). */
const tab = (i: number) => {
  const found = tabEls().find((t) => t.id.endsWith(`-tab-${i}`));
  if (!found) throw new Error(`No tab ${i}: is Instagram open?`);
  return found;
};
/** What the icons of tab `i` say: each item and its status. */
const badges = (i: number) =>
  [...tab(i).querySelectorAll('[role="img"]')].map((e) => e.getAttribute('aria-label'));
/** The On air tab's clock and its line below. */
const tabClock = () => ({
  clock: tab(1).querySelector('.n')?.textContent?.replace(' · ', '').trim(),
  sub: tab(1).querySelector('.s')?.textContent?.replace(' · ', '').trim(),
});
/** On air, the On air tab's progress bar instead of its clock (flow rev 116). */
const tabProgress = () => ({
  label: tab(1).querySelector('.pbar')?.getAttribute('aria-label'),
  fill: tab(1).querySelector<HTMLElement>('.pbar i')?.style.width,
  ends: tab(1).querySelector('.ends')?.textContent,
  clock: tab(1).querySelector('.n'),
});

/** Not hidden by v-show (the tab panel shows one card at a time). */
function isShown(el: Element | null): boolean {
  for (let e = el; e; e = e.parentElement) {
    if (e instanceof HTMLElement && e.style.display === 'none') return false;
  }
  return !!el;
}
/** The titles of the cards the main tab panel shows. */
const shownCards = () =>
  [...root.querySelectorAll('.ep-card')]
    .filter(isShown)
    .map((c) => c.querySelector('h2')?.textContent?.trim());
const shown = (selector: string) => isShown(root.querySelector(selector));
/** The read-only live panel (Show time when this tab does not send) and its text. */
const panel = () => root.querySelector('.on-air')?.textContent ?? '';
/** The read-only Studio card (Soundcheck when the Studio cannot open here). */
const studioView = () => root.querySelector('[aria-label="Studio, read-only"]');
/** The rows of another host's episode page: On air, SoundCloud, Instagram. */
const went = () =>
  [...root.querySelectorAll('.went > div')].map((d) => [
    d.querySelector('dt')?.textContent,
    d.querySelector('dd')?.textContent,
  ]);

/** Each card's frame (current, done or next) and its step, in page order. */
const frames = () =>
  [...root.querySelectorAll<HTMLElement>('.ep-card')].map((c) => ({
    title: c.querySelector('h2')?.textContent?.trim(),
    frame: ['current', 'done', 'next'].find((x) => c.classList.contains(x)),
    step: c.querySelector('.ep-card-phase')?.textContent?.trim(),
  }));

function editButton(): HTMLButtonElement {
  const found = [...root.querySelectorAll('button')].find((b) =>
    b.textContent?.trim().startsWith('Edit')
  );
  if (!found) throw new Error(`No Edit button in: ${text()}`);
  return found;
}

/** The status pill on the heading's date line. */
const headPill = () => root.querySelector('.ep-head .pill')?.textContent?.trim();

async function openEdit() {
  button('Edit').click();
  await settle();
}

const LEFT_OUT = [
  'Announcements',
  'Create guest link',
  'SoundCloud',
  'Instagram',
  'Social Media',
  'Pre-recorded ▾',
];

describe('Episode', () => {
  it('shows the heading box, the four step tabs and the current step in the main card', async () => {
    await mount();
    expect(root.querySelector('.when')?.textContent).toBe('So 04.01. · 12:00–14:00');
    expect(root.querySelector('h1')?.textContent).toBe('Brunchtime #31');
    for (const part of ['< Brunchtime', 'Upcoming', 'Live', 'Host: lena']) {
      expect(text()).toContain(part);
    }
    // Radio first (flow rev 69): before the show Soundcheck is current and open;
    // Instagram is the last tab and no step.
    expect(tabs()).toEqual([
      { name: '1 · Soundcheck', state: 'now', selected: true },
      { name: '2 · On air', state: 'next', selected: false },
      { name: '3 · Recording', state: 'next', selected: false },
      { name: 'Instagram', state: 'next', selected: false },
    ]);
    // Flow rev 73: the bar holds the three steps; Instagram is a box in the
    // heading. Rev 74: the box opens and closes the Instagram view.
    expect(root.querySelectorAll('.ep-tabs [role="tab"]')).toHaveLength(3);
    const igBox = root.querySelector('.ep-head .ep-ig');
    expect(igBox?.getAttribute('role')).toBeNull();
    expect(igBox?.getAttribute('aria-expanded')).toBe('false');
    expect(root.querySelector('.segs')).toBeNull();
    // Flow rev 74: the Studio opens at once, also days before the start.
    expect(shownCards()).toEqual([]);
    await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
    expect(root.querySelector('.ep-open-studio')).toBeNull();
    expect(text()).not.toContain('Test your audio in the Studio');
    // Flow rev 84: Continue sits in the Studio card's button row.
    expect(root.querySelector('.studio-stub')?.textContent).toContain('Continue to On air');
    expect(root.querySelector('.ep-continue')).toBeNull();
    // One icon per item, its status in the badge.
    expect(badges(3)).toEqual([
      'Pre-announcement: Not set up',
      'On-air story: Not set up',
      'Post-announcement: Not set up',
    ]);
    // The Soundcheck step shows each check of the open Studio.
    expect(badges(0)).toEqual([
      'Music: Good · peak −9 dB',
      'Mic: Now talk into the mic.',
      'Server: Not checked yet',
      'Return feed: Not checked yet',
    ]);
    expect(badges(2)).toEqual(['Recording: not started', 'SoundCloud: no track yet']);
    // The cards keep their step frames; Soundcheck and On air are the
    // Studio and the live panel. Instagram has no step.
    expect(frames()).toEqual([
      { title: 'Instagram', frame: 'next', step: undefined },
      { title: 'Recording', frame: 'next', step: 'Step 3' },
    ]);
    // A tab shows its card in the main card.
    tab(2).click();
    await settle();
    expect(shownCards()).toEqual(['Recording']);
    expect(tabs().map((t) => t.selected)).toEqual([false, false, true, false]);
    // Read-only details: no form until Edit.
    expect(detailsInputs('input[type="text"], textarea, select')).toEqual([]);
    expect(text()).not.toContain('Delete episode');
    // On air is the live panel without values; Go Live waits for air time.
    expect(panel()).toContain('Not on air · --:--:--');
    expect(button('Go Live').disabled).toBe(true);
    // The Studio opens here, so there is no read-only Studio card.
    expect(studioView()).toBeNull();
    for (const part of LEFT_OUT.filter((p) => p !== 'SoundCloud' && p !== 'Instagram')) {
      expect(text()).not.toContain(part);
    }
    expect(root.querySelector('a')?.getAttribute('href')).toBe('/shows/brunchtime');
    // Back on Soundcheck the Studio is still there.
    tab(0).click();
    await settle();
    expect(shown('.studio-stub')).toBe(true);
  });

  it("shows the episode's own cover in the heading, else the Show's", async () => {
    const cover = () => root.querySelector('.ep-cover img')?.getAttribute('src');
    current = episode({ cover_url: '/covers/42.png', series_cover_url: '/covers/show.png' });
    await mount();
    // A copy of an old Show cover or the default logo.
    expect(cover()).toBe('/covers/show.png');
    app?.unmount();
    root.remove();
    current = { ...current, own_cover: true };
    await mount();
    expect(cover()).toBe('/covers/42.png');
  });

  it('opens Instagram without the bar; Done or the box closes it again', async () => {
    await mount();
    tab(2).click();
    await settle();
    // Instagram open: the bar hides and the main card shows only Instagram.
    tab(3).click();
    await settle();
    expect(root.querySelector('.ep-tabs')).toBeNull();
    expect(shownCards()).toEqual(['Instagram']);
    expect(tab(3).getAttribute('aria-expanded')).toBe('true');
    expect(root.querySelector('.ep-main')?.getAttribute('role')).toBe('region');
    expect(text()).not.toContain('Continue to On air');
    // Done closes it: the bar is back, on the step from before.
    button('Done').click();
    await settle();
    expect(tabs().map((t) => t.selected)).toEqual([false, false, true, false]);
    expect(shownCards()).toEqual(['Recording']);
    expect(text()).not.toContain('Done');
    // A second click on the box closes it too.
    tab(3).click();
    await settle();
    expect(root.querySelector('.ep-tabs')).toBeNull();
    tab(3).click();
    await settle();
    expect(tabs()[2].selected).toBe(true);
    expect(root.querySelector('.ep-main')?.getAttribute('role')).toBe('tabpanel');
  });

  it('has a ? on each step: it opens that step, then starts the step’s own help tour', async () => {
    // jsdom lays nothing out: a part counts as shown unless v-show hides it.
    vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function (this: Element) {
      return (isShown(this) ? [new DOMRect(0, 0, 10, 10)] : []) as unknown as DOMRectList;
    });
    await mount();
    const help = [...root.querySelectorAll<HTMLButtonElement>('.ep-tabs .step-help')];
    expect(help.map((b) => b.getAttribute('aria-label'))).toEqual([
      'Help for Soundcheck',
      'Help for On air',
      'Help for Recording',
    ]);
    // Recording is not open: its ? opens it first.
    help[2].click();
    await settle();
    expect(tabs().map((t) => t.selected)).toEqual([false, false, true, false]);
    const tour = useTourStore();
    await vi.waitFor(() => expect(tour.page).toBe('Recording'));
    expect(tour.steps.map((s) => s.title).slice(0, 2)).toEqual(['What this step is for', 'File']);
  });

  it('opens the Studio in the Soundcheck tab, with this episode selected, from 30 min before the start', async () => {
    const { useHostFlow } = await import('../composables');
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      // 11:45 in Berlin on the show day: 15 min before the 12:00 start.
      vi.setSystemTime(new Date(`${FUTURE}T10:45:00Z`));
      const router = await mount();
      expect(tabs()[0]).toEqual({ name: '1 · Soundcheck', state: 'now', selected: true });
      await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
      expect(root.querySelector('.studio-stub')?.textContent).toContain('Studio · embedded');
      // The Studio takes the Soundcheck card's place; the page stays on the episode.
      expect(shownCards()).toEqual([]);
      expect(useHostFlow().showId.value).toBe(42);
      expect(router.currentRoute.value.fullPath).toBe('/shows/42');
      // Continue is in the card, grey until the soundcheck passes, then yellow.
      const cont = () => button('Continue to On air');
      expect(root.querySelector('.studio-stub')?.contains(cont())).toBe(true);
      expect(cont().classList.contains('variant-secondary')).toBe(true);
      useHostFlow().setLiveTestPassed(true);
      await settle();
      expect(cont().classList.contains('variant-primary')).toBe(true);
      // Back on air has no button row: Continue goes back under the tab.
      live.backOnAir!.value = true;
      await settle();
      expect(root.querySelector('.ep-continue')?.contains(cont())).toBe(true);
      useHostFlow().setLiveTestPassed(false);
      live.backOnAir!.value = false;
      await settle();
      // The tab shows each check of the open Studio.
      expect(badges(0)).toEqual([
        'Music: Good · peak −9 dB',
        'Mic: Now talk into the mic.',
        'Server: Not checked yet',
        'Return feed: Not checked yet',
      ]);
      // Another tab hides the Studio but keeps it, with its checks and input.
      tab(3).click();
      await settle();
      expect(shown('.studio-stub')).toBe(false);
      expect(root.querySelector('.studio-stub')).not.toBeNull();
      expect(shownCards()).toEqual(['Instagram']);
    } finally {
      vi.useRealTimers();
      useHostFlow().reset();
    }
  });

  it('shows the live panel in the Show time tab after Go Live, and Recording after End Episode', async () => {
    const { useHostFlow } = await import('../composables');
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      // 12:01 in Berlin: the start passed, so Show time is current; without a
      // soundcheck in this tab it warns and leads to the Soundcheck tab.
      vi.setSystemTime(new Date(`${FUTURE}T11:01:00Z`));
      await mount();
      expect(tabs()[1]).toMatchObject({ state: 'now', selected: true });
      expect(shown('.on-air')).toBe(true);
      expect(root.querySelector('.studio-stub')).toBeNull();
      button('Go to Soundcheck').click();
      await settle();
      expect(tabs()[0].selected).toBe(true);
      await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
      // The soundcheck passed: Show time has Go Live, blinking until clicked.
      useHostFlow().setLiveTestPassed(true);
      live.ready!.value = true;
      tab(1).click();
      await settle();
      expect(panel()).not.toContain('No soundcheck');
      expect(button('Go Live').classList.contains('blink')).toBe(true);
      expect(yellow()).toContain('Go Live');
      // Go Live: this browser tab streams the episode now.
      button('Go Live').click();
      await settle();
      expect(shown('.onair-stub')).toBe(true);
      expect(root.querySelector('.onair-stub')?.textContent).toContain('Live panel · embedded');
      expect(tabs()[1].selected).toBe(true);
      expect(root.querySelector('.studio-stub')).toBeNull();
      expect(tabProgress()).toEqual({
        label: 'On air · show progress 1 percent, 12:00 to 14:00',
        fill: '1%',
        ends: '12:00 – 14:00',
        clock: null,
      });
      expect(badges(2)[0]).toBe('Recording: on air');
      // Another tab hides the live panel but keeps it running; the on-air bar shows.
      expect(root.querySelector('.onair-stub')?.getAttribute('data-shown')).toBe('true');
      tab(3).click();
      await settle();
      expect(shown('.onair-stub')).toBe(false);
      expect(root.querySelector('.onair-stub')).not.toBeNull();
      expect(root.querySelector('.onair-stub')?.getAttribute('data-shown')).toBe('false');
      // Closing Instagram goes back to On air.
      tab(3).click();
      await settle();
      expect(tabs()[1].selected).toBe(true);
      // End Episode: On air stays open until the server has stopped the stream.
      current = { ...current, on_air: true };
      live.showId = null;
      button('End Episode').click();
      await settle();
      expect(tabs()[1].selected).toBe(true);
      expect(button('End Episode').classList.contains('loading')).toBe(true);
      current = { ...current, on_air: false };
      await vi.waitFor(() => expect(tabs()[2].selected).toBe(true), { timeout: 3000 });
      expect(shownCards()).toEqual(['Recording']);
    } finally {
      vi.useRealTimers();
      useHostFlow().reset();
    }
  });

  it('says "tested" only for a soundcheck passed in this tab', async () => {
    const { useHostFlow } = await import('../composables');
    const flow = useHostFlow();
    await flow.fetchMyShow();
    flow.selectShow(flow.shows.value.find((s) => s.id === 42)!);
    flow.setLiveTestPassed(true);
    // This tab is live with another episode, so the Studio (with its own checks) is not open.
    live.showId = 7;
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(`${FUTURE}T11:01:00Z`));
    try {
      await mount();
      expect(root.querySelector('.studio-stub')).toBeNull();
      expect(badges(0)).toEqual([
        'Music: Passed',
        'Mic: Passed',
        'Server: Passed',
        'Return feed: Passed',
      ]);
    } finally {
      vi.useRealTimers();
      flow.reset();
    }
  });

  it('goes live after the start with the soundcheck passed for another episode', async () => {
    const { useHostFlow } = await import('../composables');
    const flow = useHostFlow();
    // The Studio passed for episode 41; then the host books 42 for now.
    await flow.fetchMyShow();
    flow.selectShow({ ...flow.shows.value[0], id: 41, artists: [] });
    flow.setLiveTestPassed(true);
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(`${FUTURE}T11:01:00Z`));
    try {
      await mount();
      // On air opens; the Soundcheck tab was never clicked.
      expect(tabs()[1].selected).toBe(true);
      await vi.waitFor(() => expect(root.querySelector('.studio-stub')).not.toBeNull());
      expect(shown('.studio-stub')).toBe(false);
      expect(flow.showId.value).toBe(42);
      live.ready!.value = true;
      await settle();
      expect(panel()).not.toContain('No soundcheck');
      expect(button('Go Live').disabled).toBe(false);
    } finally {
      vi.useRealTimers();
      flow.reset();
    }
  });

  it('says in Show time which problem the soundcheck found, not that there was none', async () => {
    const { useHostFlow, studioSoundcheckResult } = await import('../composables');
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(`${FUTURE}T11:01:00Z`));
    studioSoundcheckResult.problem.value = 'The music is too quiet.';
    try {
      await mount();
      expect(panel()).not.toContain('No soundcheck');
      expect(panel()).toContain('The music is too quiet.');
      expect(panel()).not.toContain('Confirm anyway');
      // The server got the audio: the Studio has Confirm anyway.
      studioSoundcheckResult.canOverride.value = true;
      await settle();
      expect(panel()).toContain(
        'The music is too quiet. Or press “Confirm anyway” in the Soundcheck tab.'
      );
      expect(panel()).toContain('Go to Soundcheck');
    } finally {
      vi.useRealTimers();
      studioSoundcheckResult.problem.value = null;
      studioSoundcheckResult.canOverride.value = false;
      useHostFlow().reset();
    }
  });

  it('while on air without audio from this tab, leads from Show time to the Studio to go back on air', async () => {
    const { useHostFlow } = await import('../composables');
    current = episode({ on_air: true });
    try {
      await mount();
      // Flow rev 141: no "until", the time is on the same line.
      expect(headPill()).toBe('On air');
      expect(text()).not.toContain('Upcoming');
      expect(tabs()[1]).toMatchObject({ state: 'now', selected: true });
      expect(shown('.on-air')).toBe(true);
      expect(root.querySelector('.onair-badge')?.textContent).toBe('On air');
      expect(cardStatus('Recording')).toBe('Rec');
      // No soundcheck Studio in Show time: Back to On Air opens it in the Soundcheck tab.
      expect(shownCards()).toEqual([]);
      expect(root.querySelector('.studio-stub')).toBeNull();
      button('Back to On Air').click();
      await settle();
      expect(tabs()[0].selected).toBe(true);
      await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
      expect(root.querySelector('.onair-stub')).toBeNull();
    } finally {
      useHostFlow().reset();
    }
  });

  it('keeps the Studio out of Show time when the start passed and nobody is live', async () => {
    const { useHostFlow } = await import('../composables');
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      // 12:10 in Berlin on the show day (winter time).
      vi.setSystemTime(new Date(`${FUTURE}T11:10:00Z`));
      await mount();
      expect(tabs()[1]).toMatchObject({ state: 'now', selected: true });
      expect(root.querySelector('.onair-badge')?.textContent).toBe('Not on air');
      expect(headPill()).toBe('Show time');
      expect(tabClock()).toEqual({ clock: '00:10:00', sub: 'not on air yet' });
      expect(shown('.on-air')).toBe(true);
      // No soundcheck in Show time: a warning and a way to the Soundcheck tab.
      expect(panel()).toContain('No soundcheck in this browser yet. Do it before you go live.');
      expect(root.querySelector('.on-air .end button')?.textContent?.trim()).toBe(
        'Go to Soundcheck'
      );
      expect(root.querySelector('.studio-stub')).toBeNull();
      // The Soundcheck tab holds the Studio, also after the start.
      tab(0).click();
      await settle();
      await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
      expect(shownCards()).toEqual([]);
    } finally {
      vi.useRealTimers();
      useHostFlow().reset();
    }
  });

  it('warns in Show time before the start only while the Studio is open and no soundcheck passed', async () => {
    const { useHostFlow } = await import('../composables');
    vi.useFakeTimers({ toFake: ['Date'] });
    const warning = 'No soundcheck in this browser yet. Do it before you go live.';
    try {
      // 11:20 in Berlin: the Studio opens at 11:30.
      vi.setSystemTime(new Date(`${FUTURE}T10:20:00Z`));
      await mount();
      expect(panel()).not.toContain(warning);
      app?.unmount();
      root.remove();
      // 11:45: open; the soundcheck is not done in this tab.
      vi.setSystemTime(new Date(`${FUTURE}T10:45:00Z`));
      await mount();
      expect(panel()).toContain(warning);
      expect(panel()).toContain('Go to Soundcheck');
      app?.unmount();
      root.remove();
      // Passed in this tab: no warning; Go Live waits for the start.
      const flow = useHostFlow();
      await flow.fetchMyShow();
      flow.selectShow(flow.shows.value.find((s) => s.id === 42)!);
      flow.setLiveTestPassed(true);
      await mount();
      expect(panel()).not.toContain(warning);
      expect(button('Go Live').disabled).toBe(true);
    } finally {
      vi.useRealTimers();
      useHostFlow().reset();
    }
  });

  it('turns the heading box into a form with Edit and saves the title', async () => {
    await mount();
    await openEdit();
    expect(text()).toContain('Editing episode details');
    const input = root.querySelector('input[type="text"]') as HTMLInputElement;
    expect(input.value).toBe('Brunchtime #31');
    input.value = 'Brunchtime #31 · Guest special';
    input.dispatchEvent(new Event('input'));
    button('Save').click();
    await vi.waitFor(() =>
      expect(requests.find((r) => r.method === 'PUT')?.body).toEqual({
        title: 'Brunchtime #31 · Guest special',
      })
    );
    // Saved: read-only again, with the new title.
    await vi.waitFor(() =>
      expect(root.querySelector('h1')?.textContent).toBe('Brunchtime #31 · Guest special')
    );
    expect(detailsInputs('input[type="text"]')).toEqual([]);
  });

  it('leaves the form with Cancel and saves nothing', async () => {
    await mount();
    await openEdit();
    const input = root.querySelector('input[type="text"]') as HTMLInputElement;
    input.value = 'Something else';
    input.dispatchEvent(new Event('input'));
    button('Cancel').click();
    await settle();
    expect(root.querySelector('h1')?.textContent).toBe('Brunchtime #31');
    expect(requests.some((r) => r.method === 'PUT')).toBe(false);
  });

  it('moves the episode to a free slot and switches its mode with one Save', async () => {
    await mount();
    await openEdit();
    const [dateSelect] = [...root.querySelectorAll('select')] as HTMLSelectElement[];
    await vi.waitFor(() => expect(dateSelect.options).toHaveLength(2));
    expect([...dateSelect.options].map((o) => o.text)).toEqual(['So 04.01.2099', 'So 11.01.2099']);
    dateSelect.value = '2099-01-11';
    dateSelect.dispatchEvent(new Event('change'));
    const pre = root.querySelector('input[value="prerecorded"]') as HTMLInputElement;
    pre.checked = true;
    pre.dispatchEvent(new Event('change'));
    await nextTick();
    button('Save').click();
    await vi.waitFor(() =>
      expect(requests.find((r) => r.method === 'PUT')?.body).toEqual({
        date: '2099-01-11',
        start_time: '12:00',
        end_time: '14:00',
        stream_mode: 'prerecorded',
      })
    );
  });

  it('warns before a new date unsets the booked Instagram times', async () => {
    announcements = [
      announcement('pre', { scheduled_at: FR_2310_1800 }),
      announcement('onair'),
      announcement('post', { state: 'sent', sent_at: FR_2310_1800 }),
    ];
    await mount();
    await openEdit();
    const notice = () => root.querySelector('.ep-edit .notice');
    expect(notice()).toBeNull();
    const [dateSelect] = [...root.querySelectorAll('select')] as HTMLSelectElement[];
    await vi.waitFor(() => expect(dateSelect.options).toHaveLength(2));
    dateSelect.value = '2099-01-11';
    dateSelect.dispatchEvent(new Event('change'));
    await settle();
    expect([...root.querySelectorAll('.ep-edit .notice')].map((n) => n.textContent)).toEqual([
      'Moving it unsets 1 booked Instagram time: Pre-announcement Fr 23.10. · 18:00. The posts stay; book new times on the episode under Instagram.',
      'The post-announcement already went out with the old date.',
    ]);
  });

  it('opens Edit on air read-only, with Delete episode greyed', async () => {
    current = episode({ on_air: true });
    await mount();
    expect(editButton().textContent?.trim()).toBe('Edit');
    expect(editButton().disabled).toBe(false);
    await openEdit();
    expect(text()).toContain('During Show time the details are read-only.');
    expect((root.querySelector('.ep-edit input[type="text"]') as HTMLInputElement).disabled).toBe(
      true
    );
    expect(
      [...root.querySelectorAll('.ep-edit button')].map((b) => b.textContent?.trim())
    ).not.toContain('Save');
    expect(button('Delete episode').disabled).toBe(true);
    expect(text()).toContain('End Episode first.');
  });

  it('deletes an episode in Show time that is not on air', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      // 12:10 in Berlin on the show day (winter time): started, nobody live.
      vi.setSystemTime(new Date(`${FUTURE}T11:10:00Z`));
      const router = await mount();
      await openEdit();
      expect(text()).toContain('During Show time the details are read-only.');
      const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(true);
      button('Delete episode').click();
      await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime'));
      expect(confirm).toHaveBeenCalledWith('Delete this episode? It has no recording.');
      expect(requests.find((r) => r.url.endsWith('/booking'))?.method).toBe('DELETE');
    } finally {
      vi.useRealTimers();
    }
  });

  it('edits a finished episode: title yes, but not mode; Delete episode stays', async () => {
    current = episode({ date: PAST, episode_status: 'finished' });
    await mount();
    expect(editButton().textContent?.trim()).toBe('Edit');
    expect(editButton().disabled).toBe(false);
    await openEdit();
    expect(text()).toContain('Editing episode details');
    expect((root.querySelector('input[value="prerecorded"]') as HTMLInputElement).disabled).toBe(
      true
    );
    expect(button('Delete episode').disabled).toBe(false);
    const input = root.querySelector('input[type="text"]') as HTMLInputElement;
    input.value = 'Brunchtime #31 · Replay';
    input.dispatchEvent(new Event('input'));
    button('Save').click();
    await vi.waitFor(() =>
      expect(requests.find((r) => r.method === 'PUT')?.body).toEqual({
        title: 'Brunchtime #31 · Replay',
      })
    );
  });

  it('asks for the set of a pre-recorded episode that has no file yet', async () => {
    current = episode({ stream_mode: 'prerecorded' });
    const router = await mount();
    expect(cardStatus('Soundcheck')).toBe('No file yet');
    expect(card('Soundcheck').textContent).toContain(
      'Upload your set before air time. Without a file nothing plays.'
    );
    expect(card('On air').textContent).toContain('Plays at 12:00.');
    // Soundcheck is the current step (radio first), so the button is yellow.
    expect(yellow()).toEqual(['Upload your set']);
    button('Upload your set').click();
    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book?mode=prerecorded')
    );
  });

  it('asks once before it deletes the episode, then opens the Show page', async () => {
    const router = await mount();
    await openEdit();
    expect(text()).toContain('Delete episode deletes the whole episode.');
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false);
    button('Delete episode').click();
    await settle();
    expect(requests.some((r) => r.url.endsWith('/booking'))).toBe(false);

    confirm.mockReturnValueOnce(true);
    button('Delete episode').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime'));
    expect(confirm).toHaveBeenCalledTimes(2);
    expect(confirm).toHaveBeenCalledWith('Delete this episode? Its date is free again.');
    expect(requests.find((r) => r.url.endsWith('/booking'))?.method).toBe('DELETE');
  });
});

describe('Episode · phases', () => {
  afterEach(() => {
    vi.useRealTimers();
  });
  /** So 25.10.2026, 12:00–14:00 (winter time, UTC+1). */
  const day = (overrides: Partial<ShowDetail> = {}) =>
    episode({ date: '2026-10-25', ...overrides });
  const at = (berlin: string) => {
    vi.useFakeTimers({ toFake: ['Date'] });
    const [h, m] = berlin.split(':').map(Number);
    vi.setSystemTime(new Date(Date.UTC(2026, 9, 25, h - 1, m)));
  };
  const ready = {
    id: 1,
    version: 'v1',
    status: 'raw' as const,
    duration_ms: 7120000,
    download_url: 'https://r2.example/v1.mp3',
  };

  it('pre-show: moves on to Soundcheck when the Studio opens and counts down to the start', async () => {
    at('11:40');
    current = day();
    await mount();
    expect(tabs().map((t) => t.state)).toEqual(['now', 'next', 'next', 'next']);
    expect(tabs()[0].selected).toBe(true);
    expect(tabClock()).toEqual({ clock: '00:20:00', sub: 'until 12:00' });
    // The Studio is the Soundcheck tab's page; Go Live is not yellow before its step.
    await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
    expect(yellow()).toEqual([]);
  });

  it('opens an episode booked with Start show now on its Soundcheck tab', async () => {
    at('12:00');
    current = day();
    await mount('host', 1, { episodeSoundcheck: 42 });
    expect(tabs()[0].selected).toBe(true);
    await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
    // Without that, the start time opens a later step.
    app?.unmount();
    root.replaceChildren();
    await mount();
    expect(tabs()[0].selected).toBe(false);
  });

  it('keeps Soundcheck current days before the start, whatever the posts', async () => {
    at('11:00');
    current = day({ date: '2026-10-27' });
    announcements = [announcement('pre', { scheduled_at: FR_2310_1800 })];
    await mount();
    expect(tabs().map((t) => t.state)).toEqual(['now', 'next', 'next', 'next']);
    expect(badges(3)).toEqual([
      'Pre-announcement: Scheduled · Fr 23.10. · 18:00',
      'On-air story: Not set up',
      'Post-announcement: Not set up',
    ]);
    // More than a day before the start, the clock says the days.
    expect(tabClock()).toEqual({ clock: 'in 2 days', sub: 'until 12:00' });
    // The Studio opens at once (flow rev 74), so no card is current. Go Live waits.
    expect(currentCards()).toEqual([]);
    await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
    expect(yellow()).toEqual([]);
    expect(button('Go Live').disabled).toBe(true);
  });

  it('keeps the Instagram frame grey once both posts are set up: it is no step', async () => {
    at('11:00');
    current = day({ date: '2026-10-27' });
    announcements = [announcement('pre', { scheduled_at: FR_2310_1800 }), announcement('onair')];
    await mount();
    expect(tabs().map((t) => t.state)).toEqual(['now', 'next', 'next', 'next']);
    expect(badges(3).slice(0, 2)).toEqual([
      'Pre-announcement: Scheduled · Fr 23.10. · 18:00',
      'On-air story: Scheduled',
    ]);
    expect(frames().map((f) => f.frame)).toEqual(['next', 'next']);
  });

  it('on air: shows the show progress in the On air tab, no clock', async () => {
    at('12:42');
    current = day({ on_air: true });
    announcements = [
      announcement('pre', { state: 'sent', sent_at: FR_2310_1800 }),
      announcement('onair', { state: 'sent', sent_at: '2026-10-25T10:00:00Z' }),
    ];
    await mount();
    expect(tabs().map((t) => t.state)).toEqual(['done', 'now', 'next', 'next']);
    // No stream start saved yet: from the slot start, 42 of 120 min.
    expect(tabProgress()).toEqual({
      label: 'On air · show progress 35 percent, 12:00 to 14:00',
      fill: '35%',
      ends: '12:00 – 14:00',
      clock: null,
    });
    expect(badges(3)[0]).toBe('Pre-announcement: Sent · Fr 23.10. · 18:00');
    expect(badges(1)).toEqual(['On air · show progress 35 percent, 12:00 to 14:00']);
    // Frames follow the steps; Instagram is no step and stays gray.
    expect(frames().map((f) => f.frame)).toEqual(['next', 'next']);
    expect(root.querySelector('section.ep-embed.now .on-air')).not.toBeNull();
    // Nothing saved by the host's browser yet: the time by the schedule.
    expect(root.querySelector('.on-air-clock')?.textContent).toBe('00:42:00');
    expect(yellow()).toEqual(['Back to On Air']);
  });

  it('on air: the progress starts when the stream started; one clock, no ends in', async () => {
    at('12:42');
    // The host's browser went live at 12:10 and saved the live panel at 12:41:50.
    const since = Date.UTC(2026, 9, 25, 11, 10);
    current = day({
      on_air: true,
      studio_log: {
        on_air: {
          at: Date.UTC(2026, 9, 25, 11, 41, 50),
          since,
          ended: false,
          input: 'Focusrite USB',
          gain: 1,
          connection: 'stable',
          upload_kbps: 320,
          buffer_s: 0.5,
          rtt_ms: 40,
          history: [320],
          target_kbps: 320,
          quality: 'auto',
        },
      },
    });
    await mount();
    // 32 of 110 min from 12:10 to the slot end.
    expect(tabProgress()).toEqual({
      label: 'On air · show progress 29 percent, 12:10 to 14:00',
      fill: '29%',
      ends: '12:10 – 14:00',
      clock: null,
    });
    // The live panel's clock counts from the same start.
    expect(root.querySelector('.on-air-clock')?.textContent).toBe('00:32:00');
    expect(root.querySelector('.bar')?.textContent).not.toMatch(/ends in|over by/);
    expect(root.querySelector('.bar .progress')).toBeNull();
  });

  it('post-show: opens on Recording, with the aired length in Show time', async () => {
    at('14:20');
    current = day({ episode_status: 'finished', latest_recording: ready });
    await mount();
    expect(text()).not.toContain('Wrap-up');
    expect(tabs().map((t) => t.state)).toEqual(['done', 'done', 'now', 'next']);
    expect(tabs()[2].selected).toBe(true);
    expect(tabClock()).toEqual({ clock: '1:58:40', sub: '12:00–14:00' });
    expect(badges(0)[0]).toBe('Music: No result in this browser');
    expect(badges(2)).toEqual(['Recording: ready', 'SoundCloud: no track yet']);
    expect(shownCards()).toEqual(['Recording']);
    expect(currentCards()).toEqual(['Recording']);
    expect(yellow()).toEqual([]);
    expect(root.querySelector('.onair-badge')?.textContent).toBe('Aired');
    expect(root.querySelector('.on-air-clock')?.textContent).toBe('01:58:40');
    // The waveform is in the File row.
    [...root.querySelectorAll<HTMLButtonElement>('.rec-toggle')]
      .find((b) => b.querySelector('.rec-name')?.textContent?.trim() === 'File')!
      .click();
    await vi.waitFor(() => expect(root.querySelector('button[aria-label="Play"]')).not.toBeNull());
    expect(root.querySelector('.recording a[download]')?.getAttribute('href')).toBe(
      'https://r2.example/v1.mp3'
    );
  });

  it('post-show: shows the public track and the sent post', async () => {
    at('14:20');
    current = day({
      episode_status: 'finished',
      soundcloud_url: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
      soundcloud_public: true,
      latest_recording: ready,
    });
    announcements = [
      announcement('post', {
        state: 'sent',
        sent_at: '2026-10-25T13:10:00Z',
        permalink: 'https://instagram.com/p/post',
      }),
    ];
    await mount();
    expect(badges(2)).toEqual(['Recording: ready', 'SoundCloud: public track']);
    expect(badges(3)[2]).toBe('Post-announcement: Sent · So 25.10. · 14:10');
    expect(cardStatus('Recording')).toBe('Public on SoundCloud');
  });

  it('has no yellow button after the show', async () => {
    at('14:20');
    current = day({ episode_status: 'finished', latest_recording: ready });
    await mount();
    expect(root.querySelectorAll('button.variant-primary')).toHaveLength(0);
  });

  it('pre-recorded: shows the set with Replace file, and "Plays at" in Show time', async () => {
    at('11:40');
    current = day({
      stream_mode: 'prerecorded',
      prerecorded_filename: 'brunchtime-0811.mp3',
      prerecorded_url: 'https://r2.example/brunchtime-0811.mp3',
      prerecorded_duration_secs: 7120,
    });
    await mount();
    expect(cardStatus('Soundcheck')).toBe('Set uploaded');
    expect(card('Soundcheck').querySelector('button')?.textContent?.trim()).toBe('Replace file');
    expect(card('On air').textContent).toContain('Plays at 12:00.');
    expect(text()).not.toContain('Open Studio');
    // A pre-recorded episode has its set instead of the four checks, and no Studio.
    expect(badges(0)).toEqual(['Set: uploaded · brunchtime-0811.mp3']);
    expect(root.querySelector('.studio-stub')).toBeNull();
    expect(shownCards()).toEqual(['Soundcheck']);
  });
});

describe('Episode · phone', () => {
  beforeEach(() => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query === '(max-width: 640px)',
      addEventListener() {},
      removeEventListener() {},
    }));
  });
  it('shows the main card open, with no fold toggle; the tabs switch it', async () => {
    await mount();
    await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
    tab(3).click();
    await nextTick();
    expect(shownCards()).toEqual(['Instagram']);
    expect(root.querySelector('.ep-card h2 button')).toBeNull();
    expect((card('Instagram').querySelector('.ep-card-content') as HTMLElement).style.display).toBe(
      ''
    );
    // The box closes Instagram: back to Soundcheck with the Studio.
    tab(3).click();
    await nextTick();
    await vi.waitFor(() => expect(shown('.studio-stub')).toBe(true));
    expect(shownCards()).toEqual([]);
    expect(tabs()[0].selected).toBe(true);
  });

  it('opens the On air tab while on air', async () => {
    const { useHostFlow } = await import('../composables');
    current = episode({ on_air: true });
    try {
      await mount();
      expect(tabs()[1].selected).toBe(true);
      expect(shown('.on-air')).toBe(true);
      expect(root.querySelector('.studio-stub')).toBeNull();
    } finally {
      useHostFlow().reset();
    }
  });
});

describe('Episode · Recording', () => {
  function pick(name: string) {
    const input = root.querySelector(
      'input[type="file"][aria-label="Own file"]'
    ) as HTMLInputElement;
    Object.defineProperty(input, 'files', {
      value: [new File(['mp3'], name, { type: 'audio/mpeg' })],
      configurable: true,
    });
    input.dispatchEvent(new Event('change'));
  }

  it('uploads a picked file as the episode recording', async () => {
    await mount();
    expect(text()).not.toContain('Upload to SoundCloud');
    pick('brunchtime-2510.mp3');
    await vi.waitFor(() => expect(cardStatus('Recording')).toBe('File uploaded'));
    expect((uploaded?.get('file') as File).name).toBe('brunchtime-2510.mp3');
    // Reloaded, so the button sees the new recording.
    expect(requests.filter((r) => r.url === '/api/shows/42').length).toBe(2);
    expect(button('Upload to SoundCloud').disabled).toBe(false);
  });

  it('says SoundCloud is not available when an admin turned it off', async () => {
    meta = { paused: false, needs_approval: false, services: { ...ON, soundcloud: false } };
    current = episode({
      recording_filename: 'set.mp3',
      recording_url: 'https://r2/set.mp3',
      soundcloud_url: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
    });
    await mount();
    expect(text()).toContain('SoundCloud is temporarily not available.');
    expect(
      [...root.querySelectorAll<HTMLButtonElement>('.recording button')].find(
        (b) => b.textContent?.trim() === 'Edit'
      )!.disabled
    ).toBe(true);
  });

  it('sends the recording to SoundCloud and shows the track link', async () => {
    current = episode({ recording_filename: 'set.mp3', recording_url: 'https://r2/set.mp3' });
    await mount();
    button('Upload to SoundCloud').click();
    await vi.waitFor(() =>
      expect(root.querySelector('a[href^="https://soundcloud.com"]')?.textContent).toBe(
        'Open on SoundCloud'
      )
    );
    expect(root.querySelector('a[href^="https://soundcloud.com"]')?.getAttribute('href')).toBe(
      'https://soundcloud.com/radio-moafunk/brunchtime-31'
    );
    expect(requests.filter((r) => r.url.endsWith('/soundcloud/upload'))).toHaveLength(1);
  });
  it('makes a fresh private track public, which unlocks the post-announcement', async () => {
    current = episode({ recording_filename: 'set.mp3', recording_url: 'https://r2/set.mp3' });
    await mount();
    button('Upload to SoundCloud').click();
    await vi.waitFor(() => expect(text()).toContain('Private on SoundCloud'));
    await setPrivacy('Public');
    await vi.waitFor(() => expect(text()).toContain('Public on SoundCloud'));
    expect(requests.find((r) => r.url.endsWith('/soundcloud/privacy'))?.body).toEqual({
      public: true,
    });
    // Reloaded, so the page sees the public track; the SoundCloud row stays open.
    await vi.waitFor(() =>
      expect(root.querySelector('.sc-priv .on')?.textContent?.trim()).toBe('Public')
    );
  });

  it('lets the host switch a public track back to private', async () => {
    current = episode({
      soundcloud_url: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
      soundcloud_public: true,
    });
    await mount();
    expect(text()).toContain('Public on SoundCloud');
    // No file yet, so no row is open.
    [...root.querySelectorAll<HTMLButtonElement>('.rec-toggle')]
      .find((b) => b.querySelector('.rec-name')?.textContent?.trim() === 'SoundCloud')!
      .click();
    await nextTick();
    await setPrivacy('Private');
    await vi.waitFor(() => expect(text()).toContain('Private on SoundCloud'));
    expect(requests.find((r) => r.url.endsWith('/soundcloud/privacy'))?.body).toEqual({
      public: false,
    });
    expect(root.querySelector('.sc-priv .on')?.textContent?.trim()).toBe('Private');
  });

  it('has no switch before the track is on SoundCloud', async () => {
    current = episode({ recording_filename: 'set.mp3' });
    await mount();
    expect(root.querySelector('.sc-priv')).toBeNull();
  });

  it('shows the SoundCloud error, and asks an admin to reconnect when not authorized', async () => {
    current = episode({ recording_filename: 'set.mp3' });
    soundcloud = Response.json({ success: false, error: 'SoundCloud API error (500): down' });
    await mount();
    button('Upload to SoundCloud').click();
    await vi.waitFor(() =>
      expect(root.querySelector('[role="alert"]')?.textContent).toBe(
        'SoundCloud API error (500): down'
      )
    );

    soundcloud = Response.json(
      { error: 'SoundCloud not authorized. Visit /api/soundcloud/auth to connect your account.' },
      { status: 400 }
    );
    button('Upload to SoundCloud').click();
    await vi.waitFor(() =>
      expect(root.querySelector('[role="alert"]')?.textContent).toBe(
        'SoundCloud is not connected. An admin must connect the account again.'
      )
    );
    expect(root.querySelector('a[href^="https://soundcloud.com"]')).toBeNull();
  });
});

describe('Episode · Pre-recorded', () => {
  const prerecorded = (overrides: Partial<ShowDetail> = {}) =>
    episode({
      stream_mode: 'prerecorded',
      prerecorded_filename: 'brunchtime-0811.mp3',
      prerecorded_url: 'https://r2.example/brunchtime-0811.mp3',
      prerecorded_duration_secs: 7120,
      prerecorded_confirmed_at: '2026-11-01T10:00:00Z',
      ...overrides,
    });

  it('shows the set in the Soundcheck card', async () => {
    current = prerecorded();
    await mount();
    for (const part of [
      '< Brunchtime',
      'Pre-recorded',
      'Nothing to do. The set plays at air time.',
      'brunchtime-0811.mp3 · 1:58:40',
      'Replace file',
      'Plays at 12:00.',
    ]) {
      expect(text()).toContain(part);
    }
    const leftOut = LEFT_OUT.filter((p) => p !== 'SoundCloud' && p !== 'Instagram');
    for (const part of [...leftOut, 'Delete episode', 'Open Studio']) {
      expect(text()).not.toContain(part);
    }
    expect(cardStatus('Soundcheck')).toBe('Set uploaded');
    expect(cardStatus('Recording')).toBe('Set ready');
  });

  it('opens on the Recording card after the show', async () => {
    current = prerecorded({ date: PAST, episode_status: 'finished' });
    await mount();
    expect(text()).not.toContain('Wrap-up');
    expect(shownCards()).toEqual(['Recording']);
    expect(currentCards()).toEqual(['Recording']);
    expect(text()).not.toContain('Replace file');
    expect(cardStatus('On air')).toBe('Aired');
    expect(card('On air').querySelector('.big b')?.textContent).toBe('1:58:40');
    expect(yellow()).toEqual([]);
  });
  it('names the booked set and its length next to the player', async () => {
    current = prerecorded();
    await mount();
    expect(root.querySelector('.set-file')?.textContent).toBe('brunchtime-0811.mp3 · 1:58:40');
    expect(root.querySelector('.audio-player')?.getAttribute('data-src')).toBe(
      'https://r2.example/brunchtime-0811.mp3'
    );
  });

  it.each([
    ['no length', { prerecorded_duration_secs: null }, 'brunchtime-0811.mp3', true],
    ['no file link', { prerecorded_url: undefined }, 'brunchtime-0811.mp3 · 1:58:40', false],
  ])('names the set with %s', async (_name, overrides, line, player) => {
    current = prerecorded(overrides);
    await mount();
    expect(root.querySelector('.set-file')?.textContent).toBe(line);
    expect(!!root.querySelector('.audio-player')).toBe(player);
  });

  it('opens Upload Your Set to replace the file of this episode', async () => {
    current = prerecorded();
    const router = await mount();
    button('Replace file').click();
    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book?mode=prerecorded')
    );
    expect(currentReplaceTarget(router)).toEqual({
      id: 42,
      date: FUTURE,
      start_time: '12:00',
      end_time: '14:00',
    });
  });
});

describe('Recording card after the show (no Wrap-up page)', () => {
  it('shows an ended episode as Finished in the Recording card', async () => {
    current = episode({
      date: PAST,
      episode_status: 'finished',
      latest_recording: {
        id: 1,
        version: 'v1',
        status: 'raw',
        duration_ms: 7120000,
        download_url: 'https://r2.example/v1.mp3',
      },
    });
    await mount();
    expect(text()).not.toContain('Wrap-up');
    expect(text()).toContain('Finished');
    expect(text()).not.toContain('Publish episode');
    expect(shownCards()).toEqual(['Recording']);
    const leftOut = LEFT_OUT.filter((p) => p !== 'SoundCloud' && p !== 'Instagram');
    for (const part of leftOut) expect(text()).not.toContain(part);
  });

  it('waits while the recording converts', async () => {
    current = episode({
      date: PAST,
      episode_status: 'finished',
      latest_recording: { id: 1, version: 'v1', status: 'raw' },
    });
    await mount();
    expect(card('Recording').textContent).toContain('Processing the recording');
  });

  it.each([
    [
      'a failed recording',
      { id: 1, version: 'v1', status: 'failed' as const, error_message: 'Shorter than 1 minute' },
      'No usable recording · Shorter than 1 minute',
    ],
    ['no recording long after the end', undefined, 'No usable recording · Nothing was recorded.'],
  ])('names %s', async (_name, latest_recording, line) => {
    current = episode({ date: PAST, episode_status: 'finished', latest_recording });
    await mount();
    expect(card('Recording').textContent).toContain(line);
  });

  it('keeps On air open after End Episode until the stream stopped, then opens Recording on File', async () => {
    // Ended before its scheduled end; the server still stops the stream.
    current = episode({ on_air: true });
    await mount('host', 1, { episodeEnded: 42 });
    expect(text()).not.toContain('Wrap-up');
    expect(tabs()[1].selected).toBe(true);
    expect(button('End Episode').disabled).toBe(true);
    expect(button('End Episode').classList.contains('loading')).toBe(true);
    expect(text()).not.toContain('Back to On Air');
    // A row the host opened before does not hide File once the stream stopped.
    root.querySelector<HTMLButtonElement>('button[aria-controls="rec-42-soundcloud"]')!.click();
    await settle();
    // The next look (1 s later): off air.
    current = episode({
      episode_status: 'finished',
      live_ended_at: new Date(Date.now() - 1000).toISOString(),
    });
    await vi.waitFor(() => expect(tabs()[2].selected).toBe(true), { timeout: 3000 });
    await settle();
    expect(shownCards()).toEqual(['Recording']);
    const file = root.querySelector('button[aria-controls="rec-42-file"]');
    expect(file?.getAttribute('aria-expanded')).toBe('true');
    expect(card('Recording').textContent).toContain('Processing the recording');
  });

  it.each([
    [
      'an older failed version',
      { id: 1, version: 'v1', status: 'failed' as const, error_message: 'recovered' },
    ],
    [
      'an older saved version',
      { id: 1, version: 'v1', status: 'raw' as const, download_url: 'https://r2.example/v1.mp3' },
    ],
  ])(
    'keeps On air open after End Episode while on air, also with %s',
    async (_name, latest_recording) => {
      // A restart mid-show leaves an older version.
      current = episode({ on_air: true, latest_recording });
      await mount('host', 1, { episodeEnded: 42 });
      expect(tabs()[1].selected).toBe(true);
    }
  );

  it('counts the recording wait from an early End Episode', async () => {
    // Ended 20 min ago, long before its scheduled end; no recording was saved.
    current = episode({
      episode_status: 'finished',
      live_ended_at: new Date(Date.now() - 20 * 60 * 1000).toISOString(),
    });
    await mount('host', 1, { episodeEnded: 42 });
    expect(text()).toContain('No usable recording · Nothing was recorded.');
  });

  it('still waits right after an early End Episode', async () => {
    current = episode({
      episode_status: 'finished',
      live_ended_at: new Date(Date.now() - 60 * 1000).toISOString(),
    });
    await mount('host', 1, { episodeEnded: 42 });
    expect(card('Recording').textContent).toContain('Processing the recording');
  });

  it('says when "Record this show" was off', async () => {
    current = episode({ episode_status: 'finished', live_recorded: false });
    await mount('host', 1, { episodeEnded: 42 });
    expect(text()).toContain('No usable recording · Record this show was off.');
  });

  it('opens a finished episode on its Recording card, where the track can go public', async () => {
    current = episode({
      date: PAST,
      episode_status: 'finished',
      soundcloud_url: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
      soundcloud_public: false,
      // A live episode with a recording.
      latest_recording: {
        id: 1,
        version: 'v1',
        status: 'raw',
        duration_ms: 7120000,
        download_url: 'https://r2.example/v1.mp3',
      },
    });
    await mount();
    expect(text()).not.toContain('Episode published');
    expect(text()).not.toContain('Wrap-up');
    // Recording ready, the track still private: 1 of 3 steps done.
    expect(tabs().map((t) => t.state)).toEqual(['done', 'done', 'now', 'next']);
    expect(tabs().map((t) => t.selected)).toEqual([false, false, true, false]);
    expect(shownCards()).toEqual(['Recording']);
    await setPrivacy('Public');
    await vi.waitFor(() => expect(text()).toContain('Public on SoundCloud'));
  });
});

describe('Episode · Social media card', () => {
  const tile = (name: string) =>
    [...root.querySelectorAll<HTMLElement>('.promotion .tile')].find(
      (t) => t.querySelector('b')?.textContent === name
    );
  const squash = (s: string | null | undefined) => (s ?? '').replace(/\s+/g, ' ').trim();
  const status = (name: string) => squash(tile(name)?.querySelector('.tile-status')?.textContent);
  /** The GOES OUT box as the flow reads it: "Goes out | <time>". */
  const box = (name: string) => {
    const b = tile(name)?.querySelector('.box');
    if (!b) return '';
    return `${squash(b.querySelector('dt')?.textContent)} | ${squash(b.querySelector('dd')?.textContent)}`;
  };
  const notes = (name: string) =>
    [...tile(name)!.querySelectorAll('.tile-note')].map((n) => squash(n.textContent));
  const actions = (name: string) =>
    [...tile(name)!.querySelectorAll('.tile-action button')].map((b) => squash(b.textContent));
  const tileButton = (name: string, label: string) => {
    const found = [...tile(name)!.querySelectorAll('button')].find(
      (b) => squash(b.textContent) === label
    );
    if (!found) throw new Error(`No button "${label}" in ${name}: ${tile(name)?.textContent}`);
    return found;
  };
  const picture = (name: string) => tile(name)?.querySelector('img')?.getAttribute('src');

  afterEach(() => {
    vi.useRealTimers();
  });

  /** Today is Di 20.10.; the episode is So 25.10., 12:00. */
  function soon() {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-20T10:00:00Z'));
    current = episode({ date: '2026-10-25' });
  }

  it('starts with every slot not set up: Set up, and no time yet for feed posts', async () => {
    await mount();
    for (const name of ['Pre-announcement', 'On-air story', 'Post-announcement']) {
      expect(status(name)).toBe('Not set up');
      expect(picture(name)).toBeUndefined();
      expect(actions(name)).toEqual(['Set up']);
    }
    // The tile only shows the time: it is booked in the composer (flow rev 69).
    expect(box('Pre-announcement')).toBe('Goes out | No time yet');
    expect(box('On-air story')).toContain('when you go live');
    expect(box('Post-announcement')).toBe('Goes out | No time yet');
    expect(root.querySelector('.promotion button.box')).toBeNull();
    // The tiles say it all: no summary in the card head.
    expect(cardStatus('Instagram')).toBeUndefined();
    expect(text()).toContain('Posts go out on @moafunk_radio.');
  });

  it('shows a scheduled pre-announcement with its picture and time, and edits it in the popup', async () => {
    soon();
    announcements = [announcement('pre', { scheduled_at: FR_2310_1800 })];
    times = [{ scheduled_at: FR_2310_1800, free: true, default: true }];
    const router = await mount();
    expect(status('Pre-announcement')).toBe('Scheduled');
    expect(box('Pre-announcement')).toBe('Goes out | Fr 23.10. · 18:00 · in 3 days');
    expect(picture('Pre-announcement')).toBe(
      '/api/shows/42/announcements/pre/image.jpg?v=2026-10-20T10%3A00%3A00Z&size=thumb'
    );
    expect(box('On-air story')).toContain('So 25.10. · 12:00 · when you go live');

    tileButton('Pre-announcement', 'Edit').click();
    await vi.waitFor(() => expect(dialog()?.textContent).toContain('Schedule story'));
    expect(dialog()?.querySelector('h2')?.textContent).toBe('Pre-announcement');
    expect(router.currentRoute.value.fullPath).toBe('/shows/42');
    dialogButton('Schedule story').click();
    await vi.waitFor(() => expect(dialog()).toBeNull());
    expect(requests.filter((r) => r.method === 'PUT').map((r) => r.url)).toEqual([
      '/api/shows/42/announcements/pre',
    ]);
  });

  it('shows a time booked before the post is set up', async () => {
    soon();
    announcements = [
      announcement('pre', { state: 'draft', headline: '', scheduled_at: FR_2310_1800 }),
    ];
    await mount();
    expect(status('Pre-announcement')).toBe('Booked · post not ready');
    expect(box('Pre-announcement')).toBe('Goes out | Fr 23.10. · 18:00 · in 3 days');
    expect(notes('Pre-announcement')).toEqual(['Not ready by then? The time is unset.']);
    expect(actions('Pre-announcement')).toEqual(['Set up']);
  });

  it('names a booked time that was unset, and books a new one', async () => {
    announcements = [
      announcement('pre', {
        state: 'draft',
        headline: '',
        scheduled_at: null,
        requested_at: FR_2310_1800,
      }),
    ];
    await mount();
    expect(status('Pre-announcement')).toBe('Not set up');
    expect(box('Pre-announcement')).toBe('Goes out | No time yet');
    expect(notes('Pre-announcement')).toEqual([
      'Your time Fr 23.10. · 18:00 was unset. Book a new one.',
    ]);
  });

  it('shows a post-announcement that is set up but has no time', async () => {
    announcements = [announcement('post', { state: 'waiting_soundcloud' })];
    await mount();
    expect(status('Post-announcement')).toBe('Ready · no time booked');
    expect(box('Post-announcement')).toBe('Goes out | No time yet');
    expect(actions('Post-announcement')).toEqual(['Edit']);
  });

  it('warns that a booked post-announcement needs a public track', async () => {
    soon();
    announcements = [announcement('post', { scheduled_at: '2026-10-28T17:00:00Z' })];
    await mount();
    expect(status('Post-announcement')).toBe('Scheduled');
    expect(notes('Post-announcement')).toEqual([
      'Needs a public track by then, or the time is unset.',
    ]);
  });

  it('closes a pre-announcement that was not sent once the show starts', async () => {
    current = episode({ on_air: true });
    announcements = [announcement('onair')];
    await mount();
    expect(status('Pre-announcement')).toBe('Not sent');
    expect(box('Pre-announcement')).toContain('Closed');
    expect(box('Pre-announcement')).toContain('at your show start');
    expect(notes('Pre-announcement')).toEqual(['Only before the show. It can no longer go out.']);
    expect(actions('Pre-announcement')).toEqual([]);
    expect(tile('Pre-announcement')?.classList.contains('dim')).toBe(true);
    // The story can't be changed any more either.
    expect(tileButton('On-air story', 'Edit').disabled).toBe(true);
    // The post-announcement stays open.
    expect(actions('Post-announcement')).toEqual(['Set up']);
  });

  it('closes the popup on Cancel without saving', async () => {
    await mount();
    tileButton('Pre-announcement', 'Set up').click();
    await vi.waitFor(() => expect(dialog()?.textContent).toContain('Schedule story'));
    dialogButton('Cancel').click();
    await vi.waitFor(() => expect(dialog()).toBeNull());
    expect(requests.some((r) => r.method === 'PUT')).toBe(false);
  });

  it('sets up the on-air story in the popup: no text, no people, at go-live', async () => {
    await mount();
    tileButton('On-air story', 'Set up').click();
    await vi.waitFor(() => expect(dialog()?.textContent).toContain('Schedule story'));
    const popup = dialog()!;
    expect(popup.querySelector('h2')?.textContent).toBe('On-air story');
    expect(popup.textContent).not.toContain('Caption');
    expect(popup.textContent).not.toContain('Collaborators');
    expect(popup.textContent).toContain('Goes out when you go live.');
    expect(requests.some((r) => r.url.includes('/slots?'))).toBe(false);

    dialogButton('Schedule story').click();
    await vi.waitFor(() => expect(dialog()).toBeNull());
    expect(requests.find((r) => r.method === 'PUT')).toEqual({
      url: '/api/shows/42/announcements/onair',
      method: 'PUT',
      body: {
        headline: '',
        caption: '',
        image_source: 'cover',
        layout: 'band',
        collaborator: false,
      },
    });
    await vi.waitFor(() => expect(status('On-air story')).toBe('Scheduled'));
    expect(actions('On-air story')).toEqual(['Edit']);
  });

  describe('Telegram message (#1056)', () => {
    const tgStatus = () =>
      squash(tile('On-air story')?.querySelectorAll('.tile-status')[1]?.textContent);
    const bubble = () => tile('On-air story')!.querySelector('.bubble')!;
    const tgField = () => dialog()!.querySelector<HTMLTextAreaElement>('.group.tg textarea')!;
    async function typeTg(text: string) {
      tgField().value = text;
      tgField().dispatchEvent(new Event('input'));
      await settle();
    }

    it('sits next to the story as a blue bubble with its own row', async () => {
      meta = { ...meta, telegram: true };
      await mount();
      expect(tile('On-air story')!.querySelectorAll('.tile-lines b')[1]?.textContent).toBe(
        'Telegram message'
      );
      expect(tgStatus()).toBe('Not set up');
      expect(bubble().classList.contains('todo')).toBe(true);
      expect(tile('On-air story')!.querySelector('.frame')?.classList.contains('todo')).toBe(true);
      // Only the on-air tile has a bubble.
      expect(root.querySelectorAll('.promotion .bubble')).toHaveLength(1);
    });

    it('is set up with the story and sent as text only', async () => {
      meta = { ...meta, telegram: true };
      await mount();
      tileButton('On-air story', 'Set up').click();
      await vi.waitFor(() => expect(dialog()?.textContent).toContain('Telegram message'));
      expect(dialog()!.querySelector('.group.ig h2')?.textContent?.trim()).toBe('Instagram story');
      await typeTg('  Live now with Juno Park  ');
      dialogButton('Schedule story').click();
      await vi.waitFor(() => expect(dialog()).toBeNull());
      expect(requests.filter((r) => r.method === 'PUT').map((r) => [r.url, r.body])).toEqual([
        ['/api/shows/42/announcements/onair', expect.objectContaining({ image_source: 'cover' })],
        ['/api/shows/42/telegram/onair', { text: 'Live now with Juno Park' }],
      ]);
      await vi.waitFor(() => expect(tgStatus()).toBe('Scheduled'));
      expect(bubble().textContent).toBe('Live now with Juno Park');
      expect(bubble().classList.contains('set')).toBe(true);
    });

    it('cancels a set-up message when its text is cleared', async () => {
      meta = { ...meta, telegram: true };
      telegramOnAir = tgMessage();
      await mount();
      // Set up on Telegram only: the tile already reads Edit.
      expect(actions('On-air story')).toEqual(['Edit']);
      tileButton('On-air story', 'Edit').click();
      await vi.waitFor(() => expect(tgField()?.value).toBe('We are live!'));
      await typeTg('');
      dialogButton('Schedule story').click();
      await vi.waitFor(() => expect(dialog()).toBeNull());
      expect(requests.filter((r) => r.method === 'DELETE').map((r) => r.url)).toEqual([
        '/api/shows/42/telegram/onair',
      ]);
      await vi.waitFor(() => expect(tgStatus()).toBe('Not set up'));
    });

    it('is off while Telegram is not available: no request, story still saves', async () => {
      await mount();
      expect(bubble().classList.contains('todo')).toBe(false);
      tileButton('On-air story', 'Set up').click();
      await vi.waitFor(() => expect(dialog()?.textContent).toContain('Telegram message'));
      expect(tgField().closest('fieldset')?.disabled).toBe(true);
      expect(dialog()!.textContent).toContain('Telegram is temporarily not available.');
      dialogButton('Schedule story').click();
      await vi.waitFor(() => expect(dialog()).toBeNull());
      expect(requests.some((r) => r.url.includes('/telegram/') && r.method !== 'GET')).toBe(false);
    });

    it('still saves the message while Instagram is off', async () => {
      meta = { ...meta, services: { ...ON, instagram: false }, telegram: true };
      await mount();
      tileButton('On-air story', 'Set up').click();
      await vi.waitFor(() => expect(dialog()?.textContent).toContain('Telegram message'));
      expect(dialogButton('Schedule story').disabled).toBe(true);
      await typeTg('Live now');
      dialogButton('Schedule story').click();
      await vi.waitFor(() => expect(dialog()).toBeNull());
      expect(requests.filter((r) => r.method === 'PUT').map((r) => r.url)).toEqual([
        '/api/shows/42/telegram/onair',
      ]);
    });

    it('names a failed message on the tile', async () => {
      telegramOnAir = tgMessage({ state: 'failed', error: 'Telegram refused it: chat not found' });
      await mount();
      expect(tgStatus()).toBe('Failed');
      expect(notes('On-air story')).toEqual(['Telegram refused it: chat not found']);
    });
  });

  it('shows a sent post with its link, picture and time, and no buttons', async () => {
    announcements = [
      announcement('pre', {
        state: 'sent',
        scheduled_at: FR_2310_1800,
        sent_at: FR_2310_1800,
        permalink: 'https://instagram.com/p/abc',
      }),
    ];
    await mount();
    expect(status('Pre-announcement')).toBe('Sent');
    expect(box('Pre-announcement')).toContain('Went out');
    expect(box('Pre-announcement')).toContain('Fr 23.10. · 18:00');
    const link = tile('Pre-announcement')?.querySelector('a') as HTMLAnchorElement;
    expect(link.getAttribute('href')).toBe('https://instagram.com/p/abc');
    // The pre-announcement is a story (flow rev 109).
    expect(link.textContent).toBe('View story');
    expect(actions('Pre-announcement')).toEqual([]);
    expect(picture('Pre-announcement')).toContain('/api/shows/42/announcements/pre/image.jpg?');
  });

  it('shows the frame when a picture does not load', async () => {
    announcements = [announcement('pre', { scheduled_at: FR_2310_1800 })];
    await mount();
    tile('Pre-announcement')!.querySelector('img')!.dispatchEvent(new Event('error'));
    await nextTick();
    expect(picture('Pre-announcement')).toBeUndefined();
    expect(tile('Pre-announcement')?.querySelector('.frame')).toBeTruthy();
  });

  it('links the sent on-air story', async () => {
    current = episode({ on_air: true });
    announcements = [
      announcement('onair', {
        state: 'sent',
        sent_at: FR_2310_1800,
        permalink: 'https://instagram.com/stories/x',
      }),
    ];
    await mount();
    const link = tile('On-air story')?.querySelector('a');
    expect(link?.textContent).toBe('View story');
    expect(link?.getAttribute('href')).toBe('https://instagram.com/stories/x');
  });

  it('shows why a post failed; it is fixed in the popup, not by a new time', async () => {
    announcements = [announcement('pre', { state: 'failed', error: 'Token expired' })];
    await mount();
    expect(status('Pre-announcement')).toBe('Failed');
    expect(notes('Pre-announcement')).toEqual(['Token expired']);
    expect(actions('Pre-announcement')).toEqual(['Edit']);
    expect(tile('Pre-announcement')?.querySelector('.box')).toBeNull();
  });

  it('sets up the post-announcement after the show', async () => {
    current = episode({ date: PAST, episode_status: 'finished' });
    await mount();
    tab(3).click();
    await settle();
    expect(actions('Pre-announcement')).toEqual([]);
    tileButton('Post-announcement', 'Set up').click();
    await vi.waitFor(() =>
      expect(dialog()?.querySelector('h2')?.textContent).toBe('Post-announcement')
    );
  });

  it('says when an admin has paused all posting', async () => {
    meta = { paused: true, needs_approval: false, services: ON };
    await mount();
    expect(root.querySelector('.promotion .notice')?.textContent).toBe(
      'Posting is paused by the station.'
    );
  });

  it('says Instagram is not available and blocks set-up when an admin turned it off', async () => {
    meta = {
      paused: false,
      needs_approval: false,
      services: { ...ON, instagram: false },
    };
    await mount();
    expect(root.querySelector('.promotion .notice')?.textContent).toBe(
      'Instagram is temporarily not available.'
    );
    for (const name of ['Pre-announcement', 'On-air story', 'Post-announcement']) {
      expect(tileButton(name, 'Set up').disabled).toBe(true);
    }
  });

  it("keeps the Show's Instagram handles under the tiles; × and “Use” save at once", async () => {
    await mount();
    tab(3).click();
    await settle();
    const field = () => root.querySelector('.promotion .instagram-field')!;
    const chips = () =>
      [...field().querySelectorAll('.chip-name')].map((c) => c.textContent?.trim());
    const saves = () =>
      requests.filter((r) => r.url === '/api/series/brunchtime/instagram').map((r) => r.body);
    expect(chips()).toEqual(['@brunchtime', '@lena.brunch']);
    expect(root.querySelector('.promotion .people')?.textContent).toContain(
      'Invited as collaborators on the post-announcement.'
    );

    (field().querySelector('[aria-label="Remove @lena.brunch"]') as HTMLButtonElement).click();
    await settle();
    expect(saves()).toEqual([{ handles: ['brunchtime'] }]);
    expect(chips()).toEqual(['@brunchtime']);

    // A handle nobody has yet: the last row is "Use @…".
    const input = field().querySelector('[role="combobox"]') as HTMLInputElement;
    input.focus();
    input.value = 'Guest.Star';
    input.dispatchEvent(new Event('input'));
    await nextTick();
    expect([...field().querySelectorAll('[role="option"]')].map((o) => o.textContent)).toEqual([
      'Use @guest.star',
    ]);
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await settle();
    expect(saves()).toEqual([
      { handles: ['brunchtime'] },
      { handles: ['brunchtime', 'guest.star'] },
    ]);
    expect(chips()).toEqual(['@brunchtime', '@guest.star']);
  });

  it('keeps the Instagram handles and says why when saving them fails', async () => {
    await mount();
    saveError = Response.json({ error: 'Instagram is down' }, { status: 500 });
    const field = root.querySelector('.promotion .instagram-field')!;
    (field.querySelector('[aria-label="Remove @lena.brunch"]') as HTMLButtonElement).click();
    await settle();
    expect(root.querySelector('.promotion .people [role="alert"]')?.textContent).toBe(
      'Instagram is down'
    );
    expect([...field.querySelectorAll('.chip-name')].map((c) => c.textContent?.trim())).toEqual([
      '@brunchtime',
      '@lena.brunch',
    ]);
  });

  it('shows an episode co-host the Instagram handles as text, without search', async () => {
    current = episode({ can_edit: true, can_manage: false });
    await mount();
    const people = root.querySelector('.promotion .people')!;
    expect(people.querySelector('.instagram-field')).toBeNull();
    expect(people.querySelector('.field')?.textContent).toBe('Instagram@brunchtime, @lena.brunch');
  });

  it('has no Instagram handles on an episode without a Show', async () => {
    current = episode({ series_slug: null, series_name: null });
    await mount();
    expect(root.querySelector('.promotion .people')).toBeNull();
  });

  it('has no paused note while posting runs', async () => {
    await mount();
    expect(text()).not.toContain('Posting is paused by the station.');
  });

  it('says from which time a moved post was moved', async () => {
    announcements = [
      announcement('pre', {
        scheduled_at: FR_2310_1800,
        requested_at: '2026-10-23T10:00:00Z',
      }),
    ];
    await mount();
    expect(box('Pre-announcement')).toContain('Fr 23.10. · 18:00');
    expect(notes('Pre-announcement')).toEqual([
      'Moved from 12:00: the station already posts that day.',
    ]);
  });

  it('names the day when a post moved to another day', async () => {
    announcements = [
      announcement('pre', {
        scheduled_at: '2026-10-24T10:00:00Z',
        requested_at: FR_2310_1800,
      }),
    ];
    await mount();
    expect(notes('Pre-announcement')).toEqual([
      'Moved from Fr 23.10. · 18:00: the station already posts that day.',
    ]);
  });

  it('has no moved note when the post kept its time', async () => {
    announcements = [
      announcement('pre', {
        scheduled_at: FR_2310_1800,
        requested_at: '2026-10-23T16:00:00.000Z',
      }),
    ];
    await mount();
    expect(text()).not.toContain('Moved from');
  });
});
describe('Pre-announcement composer', () => {
  const field = (name: string) =>
    [...root.querySelectorAll('label')]
      .find((l) => l.querySelector('.label')?.textContent === name)
      ?.querySelector('input, textarea') as HTMLInputElement;
  const type = (name: string, value: string) => {
    field(name).value = value;
    field(name).dispatchEvent(new Event('input'));
  };
  const radio = (text: string) =>
    [...root.querySelectorAll('label')]
      .find((l) => l.textContent?.trim().startsWith(text))
      ?.querySelector('input') as HTMLInputElement;
  const whenRow = () => root.querySelector('.goes-out')?.textContent?.replace(/\s+/g, ' ').trim();
  /** Open Book a time from the When row. */
  async function bookTime() {
    (root.querySelector('.goes-out') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(dialog()?.textContent).toContain('Book this time'));
  }

  beforeEach(() => {
    current = episode({ description: 'Guest mix with Juno Park.' });
    times = [
      { scheduled_at: '2026-10-23T10:00:00Z', free: false, reason: 'Taken by another show' },
      { scheduled_at: FR_2310_1800, free: true, default: true },
    ];
  });

  async function open(slot = 'pre', action = slot === 'post' ? 'Schedule post' : 'Schedule story') {
    const router = await mount('host', 1, undefined, `/shows/42/announce/${slot}`);
    await vi.waitFor(() => expect(text()).toContain(action));
    return router;
  }

  it('schedules the pre story at the default time: a headline, no caption, no people', async () => {
    const router = await open();
    expect(field('Caption')).toBeUndefined();
    expect(text()).not.toContain('Collaborators');
    expect(whenRow()).toContain('Goes out | Fr 23.10. · 18:00');
    expect(radio('Upload a photo').disabled).toBe(false);
    expect(text()).toContain('After it is posted, the story cannot be changed.');
    expect(text()).toContain('Uses 1 of 3 announcements for this episode.');
    expect(text()).not.toContain('Snippets');
    await vi.waitFor(() =>
      expect(root.querySelector('img.preview')?.getAttribute('alt')).toBe(
        'Preview · 9:16 story by moafunk_radio'
      )
    );
    expect(root.querySelector('img.preview')?.classList.contains('story')).toBe(true);

    type('Headline on the image', 'Sunday brunch');
    await nextTick();
    button('Schedule story').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
    expect(requests.find((r) => r.method === 'PUT')).toEqual({
      url: '/api/shows/42/announcements/pre',
      method: 'PUT',
      body: {
        headline: 'Sunday brunch',
        caption: '',
        image_source: 'cover',
        layout: 'band',
        collaborator: false,
        scheduled_at: FR_2310_1800,
      },
    });
  });

  it('drafts the caption of the post-announcement from the episode', async () => {
    const router = await open('post');
    expect(field('Caption').value).toBe('Guest mix with Juno Park.');
    expect(text()).toContain('After it is posted, the caption cannot be changed.');

    type('Headline on the image', 'Listen back');
    await nextTick();
    button('Schedule post').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
    expect(requests.find((r) => r.method === 'PUT')).toEqual({
      url: '/api/shows/42/announcements/post',
      method: 'PUT',
      body: {
        headline: 'Listen back',
        caption: 'Guest mix with Juno Park.',
        image_source: 'cover',
        layout: 'band',
        // A new post starts with the Show's handles as collaborators.
        collaborator: false,
        extra_collaborators: ['brunchtime'],
        user_tags: [],
      },
    });
  });

  it('edits the snippets of the post in slot order and saves each change', async () => {
    recordingSource = { url: 'https://r2/recordings/42/final.mp3', duration: 3600 };
    recordingSnippets = [
      { slot: 2, start: 1800, length: 20 },
      { slot: 1, start: 2712, length: 30 },
    ];
    await open('post');
    await vi.waitFor(() => expect(root.querySelectorAll('.sn-row')).toHaveLength(3));
    expect([...root.querySelectorAll<HTMLInputElement>('.sn-time')].map((i) => i.value)).toEqual([
      '0:45:12.0',
      '0:30:00.0',
      '',
    ]);
    expect(text()).toContain(
      'They go into the post as video slides after the image, with a moving waveform.'
    );
    const slides = () =>
      [...root.querySelectorAll('.slides li')].map((li) =>
        li.textContent?.replace(/\s+/g, ' ').trim()
      );
    expect(slides()).toEqual(['Slide 2 · Snippet 1 · 30 s', 'Slide 3 · Snippet 2 · 20 s']);

    aria('Remove snippet 2')!.click();
    await nextTick();
    expect(slides()).toEqual(['Slide 2 · Snippet 1 · 30 s']);
    await vi.waitFor(() =>
      expect(requests.find((r) => r.url === '/api/shows/42/recording/snippets')).toEqual({
        url: '/api/shows/42/recording/snippets',
        method: 'PUT',
        body: { snippets: [{ slot: 1, start: 2712, length: 30 }] },
      })
    );
    await vi.waitFor(() => expect(text()).toContain('Saved.'));
  });

  it('plays one snippet at a time, as it goes into the post', async () => {
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
    vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
    recordingSource = { url: 'https://r2/recordings/42/final.mp3', duration: 3600 };
    recordingSnippets = [
      { slot: 1, start: 2712, length: 30 },
      { slot: 2, start: 1800, length: 20 },
    ];
    await open('post');
    await vi.waitFor(() => expect(aria('Play snippet 1')).toBeTruthy());
    aria('Play snippet 1')!.click();
    await vi.waitFor(() => expect(aria('Stop snippet 1')).toBeTruthy());
    expect(play).toHaveBeenCalledTimes(1);
    expect(play.mock.instances[0]).toMatchObject({
      src: recordingSource.url,
      currentTime: 2712,
    });

    aria('Play snippet 2')!.click();
    await vi.waitFor(() => expect(aria('Stop snippet 2')).toBeTruthy());
    expect(aria('Play snippet 1')).toBeTruthy();
    expect(play.mock.instances[1]).toMatchObject({ currentTime: 1800 });
  });

  it('says the post is one image when no snippets are placed', async () => {
    await open('post');
    await vi.waitFor(() => expect(text()).toContain('No snippets placed. The post is one image.'));
    expect(text()).toContain('Snippets can be placed once the recording is ready.');
    expect(root.querySelector('.slides')).toBeNull();
  });

  it('shows the free times by day in Book a time, the suggested one dashed', async () => {
    await open();
    expect(root.querySelector('.when-line')?.textContent).toBe('Goes out Fr 23.10. · 18:00.');
    await bookTime();
    const days = [...dialog()!.querySelectorAll('.bt-day')].map((d) => ({
      day: d.querySelector('legend')?.textContent?.trim(),
      times: [...d.querySelectorAll('label')].map((l) => l.className.replace('bt-time', '').trim()),
    }));
    expect(days).toEqual([{ day: 'Fr 23.10.', times: ['taken', 'on suggested'] }]);
    expect(dialog()?.textContent).not.toContain('Post now');
  });

  it('picks another time in Book a time', async () => {
    times = [
      { scheduled_at: FR_2310_1800, free: true, default: true },
      { scheduled_at: '2026-10-24T10:00:00Z', free: true },
    ];
    const router = await open();
    await bookTime();
    const sat = [...dialog()!.querySelectorAll('label')].find((l) =>
      l.textContent?.trim().startsWith('Sa 24.10. · 12:00')
    )!;
    sat.querySelector('input')!.click();
    await nextTick();
    dialogButton('Book this time').click();
    await vi.waitFor(() => expect(dialog()).toBeNull());
    expect(whenRow()).toContain('Sa 24.10. · 12:00');
    type('Headline on the image', 'Sunday brunch');
    await nextTick();
    button('Schedule story').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
    expect(requests.find((r) => r.method === 'PUT')?.body).toMatchObject({
      scheduled_at: '2026-10-24T10:00:00Z',
    });
  });

  it('starts with the Show handles, invites more and tags people, up to the limits', async () => {
    const router = await open('post');
    const add = async (name: string, value: string, label: string) => {
      type(name, value);
      await nextTick();
      button(label).click();
      await nextTick();
    };
    const chips = () => [...root.querySelectorAll('.chips li')].map((li) => li.textContent?.trim());
    // The Show's @brunchtime is in already: two more fit.
    expect(chips()).toEqual(['@brunchtime']);
    await add('Collaborators', '@Juno.Park', 'Invite');
    await add('Collaborators', 'juno.park', 'Invite');
    await add('Collaborators', 'dj_two', 'Invite');
    expect(chips()).toEqual(['@brunchtime', '@juno.park', '@dj_two']);
    expect(field('Collaborators').disabled).toBe(true);
    await add('Tag people', 'not a handle', 'Tag');
    expect(text()).toContain('Use up to 30 letters, numbers, dots or underscores.');
    await add('Tag people', '@label', 'Tag');
    expect(chips()).toEqual(['@brunchtime', '@juno.park', '@dj_two', '@label']);

    (root.querySelector('[aria-label="Remove @dj_two"]') as HTMLButtonElement).click();
    await nextTick();
    expect(chips()).toEqual(['@brunchtime', '@juno.park', '@label']);
    expect(field('Collaborators').disabled).toBe(false);

    type('Headline on the image', 'Sunday brunch');
    await nextTick();
    button('Schedule post').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
    expect(requests.find((r) => r.method === 'PUT')?.body).toMatchObject({
      collaborator: false,
      extra_collaborators: ['brunchtime', 'juno.park'],
      user_tags: ['label'],
    });
  });

  it('opens a set-up slot with its people; the old Show check moves into Collaborators', async () => {
    announcements = [
      announcement('post', {
        scheduled_at: FR_2310_1800,
        extra_collaborators: ['juno.park'],
        user_tags: ['label'],
      }),
    ];
    await open('post');
    expect([...root.querySelectorAll('.chips li')].map((li) => li.textContent?.trim())).toEqual([
      '@brunchtime',
      '@juno.park',
      '@label',
    ]);
    expect(
      (root.querySelector('img.preview') as HTMLImageElement | null)?.getAttribute('alt') ??
        'Preview · 4:5 post by moafunk_radio and brunchtime and juno.park'
    ).toBe('Preview · 4:5 post by moafunk_radio and brunchtime and juno.park');
  });

  it('keeps the fields locked until its data is loaded, so nothing typed is lost', async () => {
    let release!: () => void;
    seriesGate = new Promise((resolve) => (release = resolve));
    await mount('host', 1, undefined, '/shows/42/announce/post');
    await vi.waitFor(() => expect(text()).toContain('Schedule post'));
    // The day groups of the time picker are locked through their parent.
    const fieldsets = [...root.querySelectorAll<HTMLFieldSetElement>('fieldset.group')];
    expect(fieldsets.length).toBeGreaterThan(0);
    expect(fieldsets.every((f) => f.disabled)).toBe(true);
    expect(button('Schedule post').disabled).toBe(true);

    release();
    await settle();
    expect(fieldsets.some((f) => f.disabled)).toBe(false);
    expect(field('Caption').value).toBe('Guest mix with Juno Park.');
  });

  it('refuses a headline over 18 and a caption over 600 characters', async () => {
    await open('post');
    type('Headline on the image', 'A headline too long');
    await nextTick();
    expect(text()).toContain('Headline: max 18 characters.');
    expect(button('Schedule post').disabled).toBe(true);

    type('Headline on the image', 'Sunday brunch');
    type('Caption', 'x'.repeat(601));
    await nextTick();
    expect(text()).toContain('Caption: max 600 characters.');
    expect(button('Schedule post').disabled).toBe(true);

    type('Caption', 'x'.repeat(600));
    await nextTick();
    expect(button('Schedule post').disabled).toBe(false);
  });

  it('shows why a time is taken when the backend refuses it', async () => {
    saveError = Response.json({ error: 'The station already posts that day.' }, { status: 409 });
    const router = await open();
    type('Headline on the image', 'Sunday brunch');
    await nextTick();
    button('Schedule story').click();
    await vi.waitFor(() =>
      expect(root.querySelector('[role="alert"]')?.textContent).toBe(
        'The station already posts that day.'
      )
    );
    expect(router.currentRoute.value.fullPath).toBe('/shows/42/announce/pre');
  });

  it('opens a set-up slot with its own values', async () => {
    announcements = [
      announcement('pre', { headline: 'Brunch!', caption: 'Mine', scheduled_at: FR_2310_1800 }),
      announcement('onair'),
    ];
    await open();
    expect(field('Headline on the image').value).toBe('Brunch!');
    // A caption saved before the pre slot became a story is not shown.
    expect(field('Caption')).toBeUndefined();
    expect(text()).toContain('Uses 2 of 3 announcements for this episode.');
  });

  it('saves the post-announcement without a time until the host books one', async () => {
    await open('post');
    expect(text()).toContain('Post-announcement');
    expect(text()).toContain('No time booked yet: it waits until you book one.');
    expect(button('Book a time')).toBeTruthy();
    type('Headline on the image', 'Listen back');
    await nextTick();
    button('Schedule post').click();
    await vi.waitFor(() => expect(requests.find((r) => r.method === 'PUT')).toBeDefined());
    const put = requests.find((r) => r.method === 'PUT')!;
    expect(put.url).toBe('/api/shows/42/announcements/post');
    expect(put.body).not.toHaveProperty('scheduled_at');
  });

  it('posts now without a time when Post now is chosen on staging', async () => {
    meta = { ...meta, post_now: true };
    const router = await open();
    expect(text()).not.toContain('Post now sends it within a minute');
    await bookTime();
    expect(dialog()?.textContent).toContain('Staging only');
    dialogButton('Post now').click();
    await vi.waitFor(() => expect(dialog()).toBeNull());
    expect(whenRow()).toBe('Goes out | Now');
    expect(text()).toContain('Post now sends it within a minute');
    type('Headline on the image', 'Sunday brunch');
    await nextTick();
    button('Schedule story').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
    const put = requests.find((r) => r.method === 'PUT')!;
    expect(put.url).toBe('/api/shows/42/announcements/pre');
    expect(put.body).toMatchObject({ headline: 'Sunday brunch', send_now: true });
    expect(put.body).not.toHaveProperty('scheduled_at');
  });

  it('offers Post now on staging when no time is free', async () => {
    meta = { ...meta, post_now: true };
    times = [];
    await open();
    (root.querySelector('.goes-out') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(dialog()?.textContent).toContain('No free time left.'));
    expect(dialogButton('Post now')).toBeTruthy();
  });

  it('opens a sent-now row with Post now selected; approval is no button word', async () => {
    meta = { paused: false, needs_approval: true, services: ON };
    announcements = [
      announcement('pre', { state: 'pending_approval', send_now: true, headline: 'Now!' }),
    ];
    await open('pre');
    expect(whenRow()).toBe('Goes out | Now');
    expect(text()).not.toContain('Send for approval');
    button('Schedule story').click();
    await vi.waitFor(() => expect(requests.find((r) => r.method === 'PUT')).toBeDefined());
    expect(requests.find((r) => r.method === 'PUT')!.body).toMatchObject({ send_now: true });
  });

  it('has no Post now in the post slot, also on staging', async () => {
    meta = { ...meta, post_now: true };
    await open('post');
    button('Book a time').click();
    await vi.waitFor(() => expect(dialog()?.textContent).toContain('Book this time'));
    expect(dialog()?.textContent).not.toContain('Post now');
    expect(dialog()?.textContent).toContain('It goes out only if your SoundCloud track is public');
  });

  it('cancels a set-up post after one confirm (the tile has no Cancel)', async () => {
    announcements = [announcement('pre', { scheduled_at: FR_2310_1800 })];
    const router = await open();
    vi.spyOn(window, 'confirm').mockReturnValueOnce(true);
    button('Cancel pre-announcement').click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
    expect(requests.find((r) => r.method === 'DELETE')?.url).toBe(
      '/api/shows/42/announcements/pre'
    );
  });

  it('says when posting is paused and when an admin checks the post first', async () => {
    meta = { paused: true, needs_approval: true, services: ON };
    await open('pre');
    expect(text()).toContain('Posting is paused by the station.');
    expect(text()).toContain('An admin checks this post first.');
    expect(button('Schedule story')).toBeTruthy();
  });

  it('blocks scheduling while an admin has Instagram turned off', async () => {
    meta = { paused: false, needs_approval: false, services: { ...ON, instagram: false } };
    await open();
    expect(text()).toContain('Instagram is temporarily not available.');
    expect(button('Schedule story').disabled).toBe(true);
  });

  it('has no paused or approval note by default', async () => {
    await open();
    expect(text()).not.toContain('Posting is paused by the station.');
    expect(text()).not.toContain('An admin checks this post first.');
  });

  describe('photo upload', () => {
    const photo = () => root.querySelector('input[type="file"]') as HTMLInputElement;
    const pick = async (file: File) => {
      Object.defineProperty(photo(), 'files', { value: [file], configurable: true });
      photo().dispatchEvent(new Event('change'));
      await settle();
    };
    const jpeg = (size = 1000, type = 'image/jpeg', name = 'brunch.jpg') =>
      new File([new Uint8Array(size)], name, { type });

    beforeEach(() => {
      resetCropper();
      // jsdom has no object URLs: name them after the file.
      URL.createObjectURL = (blob: Blob) => `blob:${(blob as File).name}`;
      URL.revokeObjectURL = () => {};
      // brunch.jpg already has the 9:16 shape of the story; wide.jpg needs a crop.
      stubImages({ 'blob:brunch.jpg': [900, 1600], 'blob:wide.jpg': [1600, 900] });
    });

    async function choose() {
      await open();
      radio('Upload a photo').click();
      await nextTick();
      expect(photo().accept).toBe('image/jpeg,image/png');
    }

    it('uploads a picked photo and schedules the post with its key', async () => {
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'], shouldAdvanceTime: true });
      const router = await open();
      radio('Upload a photo').click();
      await nextTick();
      expect(button('Schedule story').disabled).toBe(true);
      await pick(jpeg());
      expect((uploaded?.get('file') as File).name).toBe('brunch.jpg');
      expect(text()).toContain('Photo uploaded.');
      type('Headline on the image', 'Sunday brunch');
      await nextTick();
      vi.advanceTimersByTime(500);
      await nextTick();
      const src = (root.querySelector('img.preview') as HTMLImageElement).getAttribute('src')!;
      const query = new URLSearchParams(src.split('?')[1]);
      expect(query.get('image_source')).toBe('upload');
      expect(query.get('image_key')).toBe('shows/42/announcements/uploads/a.jpg');
      vi.useRealTimers();

      button('Schedule story').click();
      await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/42'));
      expect(requests.find((r) => r.method === 'PUT')?.body).toMatchObject({
        image_source: 'upload',
        image_key: 'shows/42/announcements/uploads/a.jpg',
      });
    });

    it('crops a photo of another shape to the 9:16 story first', async () => {
      await choose();
      await pick(jpeg(1000, 'image/jpeg', 'wide.jpg'));
      expect(cropDialog()?.querySelector('.modal-title')?.textContent).toBe('Crop photo');
      expect(cropDialog()?.textContent).toContain('Drag and zoom to pick the part to show.');
      expect(requests.some((r) => r.url.endsWith('/uploads'))).toBe(false);

      loadCropImage();
      expect(cropper.options[0]).toMatchObject({ aspectRatio: 9 / 16 });
      cropButton('Use crop').click();
      await vi.waitFor(() => expect(text()).toContain('Photo uploaded.'));
      const sent = uploaded?.get('file') as File;
      expect(sent.name).toBe('wide.jpg');
      expect(sent.size).toBe('cropped'.length);
    });

    it('uploads nothing when the crop is cancelled', async () => {
      await choose();
      await pick(jpeg(1000, 'image/jpeg', 'wide.jpg'));
      loadCropImage();
      cropButton('Cancel').click();
      await cropClosed();
      await settle();
      expect(requests.some((r) => r.url.endsWith('/uploads'))).toBe(false);
      expect(photo().value).toBe('');
    });

    it('refuses a file that is not a JPEG or PNG', async () => {
      await choose();
      await pick(jpeg(1000, 'image/gif'));
      expect(text()).toContain('Use a JPEG or PNG photo.');
      expect(requests.some((r) => r.url.endsWith('/uploads'))).toBe(false);
    });

    it('refuses a photo over 10 MB', async () => {
      await choose();
      await pick(jpeg(10 * 1024 * 1024 + 1));
      expect(text()).toContain('The photo is too big. Max 10 MB.');
      expect(requests.some((r) => r.url.endsWith('/uploads'))).toBe(false);
    });

    it('shows why the upload failed', async () => {
      photoUpload = Response.json({ error: 'Not an image' }, { status: 400 });
      await choose();
      await pick(jpeg());
      expect(text()).toContain('Not an image');
      expect(button('Schedule story').disabled).toBe(true);
    });
  });
});

describe('who sees what', () => {
  it("keeps today's page for guests", async () => {
    await mount('guest', 9);
    await vi.waitFor(() => expect(text()).toContain("Today's show page"));
  });

  it("shows another host's upcoming episode as a page to look at: no step bar, no cards", async () => {
    current = episode({ episode_status_label: 'Upcoming' });
    announcements = [
      announcement('pre', {
        state: 'sent',
        scheduled_at: FR_2310_1800,
        sent_at: FR_2310_1800,
        permalink: 'https://instagram.com/p/abc',
        caption: 'Secret caption',
      }),
      announcement('onair'),
    ];
    const router = await mount('host', 7);
    await vi.waitFor(() => expect(root.querySelector('h1')?.textContent).toBe('Brunchtime #31'));
    expect(root.querySelector('.when')?.textContent).toBe('So 04.01. · 12:00–14:00');
    for (const part of [
      'Upcoming',
      'Read only · only its hosts can edit',
      'Not on air yet · the recording plays here after the show.',
    ]) {
      expect(text()).toContain(part);
    }
    // The host's name opens their profile, read-only (#1117).
    const host = root.querySelector<HTMLAnchorElement>('.host-link');
    expect(host?.textContent).toBe('Hostlena');
    expect(host?.getAttribute('href')).toBe('/profile/lena');
    expect(text()).not.toContain("Today's show page");
    // Flow rev 110: no step bar, no Instagram box, no Studio, no live panel, no cards.
    expect(tabs()).toHaveLength(0);
    expect(root.querySelector('.ep-main')).toBeNull();
    expect(root.querySelector('.ep-ig')).toBeNull();
    expect(studioView()).toBeNull();
    expect(root.querySelector('.on-air')).toBeNull();
    // Flow rev 141: no controls; Add to calendar is in the hosts' edit mode.
    expect(root.querySelectorAll('button, input, select, textarea')).toHaveLength(0);
    expect(text()).not.toContain('Edit');
    expect(root.querySelector('a')?.getAttribute('href')).toBe('/shows/brunchtime');
    expect(router.currentRoute.value.fullPath).toBe('/shows/42');
    // Where it stands, from the status endpoint: only the sent post, no caption.
    await vi.waitFor(() =>
      expect(went()).toEqual([
        ['On air', 'Live'],
        ['Replays', 'None planned'],
        ['SoundCloud', 'No track yet'],
        ['Instagram', 'Pre-announcement'],
      ])
    );
    expect(text()).not.toContain('Secret caption');
    expect(requests.map((r) => r.url)).not.toContain('/api/shows/42/announcements');
    expect(requests.map((r) => r.url)).not.toContain('/api/shows/42/announcements/meta');
    // Nor the Telegram message.
    expect(requests.map((r) => r.url)).not.toContain('/api/shows/42/telegram/onair');
  });

  it('shows another host on air with the public stream link', async () => {
    current = episode({ on_air: true });
    await mount('host', 7);
    await vi.waitFor(() => expect(text()).toContain('On air now'));
    const listen = [...root.querySelectorAll<HTMLAnchorElement>('a')].find(
      (a) => a.textContent?.trim() === 'Listen live'
    );
    expect(listen?.getAttribute('href')).toBe('https://live.moafunk.de');
    expect(listen?.target).toBe('_blank');
    expect(tabs()).toHaveLength(0);
    expect(root.querySelector('.on-air')).toBeNull();
    expect(text()).not.toContain('Back to On Air');
    expect(root.querySelectorAll('button')).toHaveLength(0);
  });

  it('shows the soundcheck saved at Go Live on the own finished episode, read-only', async () => {
    const at = Date.parse(`${PAST}T10:58:00Z`);
    current = episode({
      date: PAST,
      episode_status: 'finished',
      studio_log: {
        soundcheck: {
          at,
          input: 'Focusrite USB',
          checks: [
            { id: 'music', name: 'Music', state: 'ok', detail: 'Good · peak −9 dB' },
            { id: 'mic', name: 'Mic', state: 'skipped', detail: 'Not in this show' },
            { id: 'server', name: 'Server', state: 'ok', detail: 'Received your audio' },
            { id: 'return', name: 'Return feed', state: 'ok', detail: 'Your audio comes back' },
          ],
        },
      },
    });
    await mount();
    expect(badges(0)).toEqual([
      'Music: Good · peak −9 dB',
      'Mic: Not in this show',
      'Server: Received your audio',
      'Return feed: Your audio comes back',
    ]);
    tab(0).click();
    await settle();
    expect(isShown(studioView())).toBe(true);
    expect(studioView()?.textContent).toContain('Soundcheck · saved at Go Live');
    expect(studioView()?.textContent).toContain('Audio inputFocusrite USB');
    expect(studioView()?.textContent).toContain('MicNot in this show');
    expect(studioView()?.querySelectorAll('button, select')).toHaveLength(0);
  });

  // Another host's finished episode is the listen page (flow rev 91), so the host's own.
  it('keeps the values from the end after the show', async () => {
    const since = Date.parse(`${PAST}T11:01:00Z`);
    current = episode({
      date: PAST,
      episode_status: 'finished',
      studio_log: {
        on_air: {
          at: since + 7_000_000,
          since,
          ended: true,
          input: 'Screen audio',
          gain: 1,
          connection: 'tight',
          upload_kbps: 150,
          buffer_s: 2.5,
          rtt_ms: 80,
          history: [150],
          target_kbps: 128,
          quality: 128,
        },
      },
    });
    await mount();
    tab(1).click();
    await settle();
    expect(root.querySelector('.onair-badge')?.textContent).toBe('Aired');
    expect(root.querySelector('.on-air-clock')?.textContent).toBe('01:56:40');
    expect(panel()).toContain('Input Screen audio');
    expect(panel()).toContain('128 kbps');
  });

  it("names the help tour of another host's episode, none for the own episode", async () => {
    current = episode({ episode_status_label: 'Upcoming' });
    await mount('host', 7);
    await vi.waitFor(() => expect(useTourStore().variant).toBe('view'));
    // The steps' own tours are for the episode's hosts.
    expect(root.querySelector('.step-help')).toBeNull();

    app!.unmount();
    app = undefined;
    expect(useTourStore().variant).toBeNull();
    await mount();
    expect(useTourStore().variant).toBeNull();
  });

  describe("another host's finished episode: the listen page (flow rev 91)", () => {
    /** What Play played: jsdom has no audio. */
    let played: string[];
    beforeEach(() => {
      played = [];
      vi.stubGlobal(
        'Audio',
        class {
          currentTime = 0;
          preload = '';
          constructor(src: string) {
            played.push(src);
          }
          play() {
            return Promise.resolve();
          }
          pause() {}
          addEventListener() {}
          removeAttribute() {}
        }
      );
    });

    const finished = (overrides: Partial<ShowDetail> = {}) =>
      episode({
        date: PAST,
        episode_status: 'finished',
        soundcloud_url: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
        soundcloud_public: true,
        latest_recording: {
          id: 1,
          version: 'v1',
          status: 'raw',
          duration_ms: 7120000,
          download_url: 'https://r2.example/v1.mp3',
        },
        ...overrides,
      });
    const play = async () => {
      await vi.waitFor(() => expect(aria('Play')?.disabled).toBe(false));
      aria('Play')!.click();
      await settle();
    };

    it.each([
      [true, 'Public track', true],
      [false, 'Private track', false],
    ])(
      'plays the recording, also with a private track (public %s)',
      async (isPublic, line, linked) => {
        current = finished({ soundcloud_public: isPublic });
        announcements = [
          announcement('pre', { state: 'sent', sent_at: FR_2310_1800 }),
          announcement('post', { state: 'sent', sent_at: FR_2310_1800 }),
        ];
        await mount('host', 7);
        await play();
        expect(played).toEqual(['https://r2.example/v1.mp3']);
        expect(requests.map((r) => r.url)).toContain('/api/shows/42/recording/peaks');
        expect(went()).toEqual([
          ['On air', 'Live · 1:58:40'],
          ['Replays', 'None planned'],
          ['SoundCloud', line],
          ['Instagram', 'Pre-announcement · Post-announcement'],
        ]);
        const sc = root.querySelector<HTMLAnchorElement>('a[href^="https://soundcloud.com"]');
        expect(!!sc).toBe(linked);
        if (sc) expect(sc.textContent).toBe('Open on SoundCloud');
        // No step bar, no Instagram box, no cards, no downloads.
        expect(tabs()).toHaveLength(0);
        expect(root.querySelector('.ep-main')).toBeNull();
        expect(root.querySelector('.ep-ig')).toBeNull();
        expect(text()).not.toContain('Download');
        expect(text()).toContain('Read only · only its hosts can edit');
      }
    );

    it("plays the host's edit when there is one", async () => {
      current = finished({
        soundcloud_url: undefined,
        soundcloud_public: undefined,
        recording_edit_status: 'done',
        edited_recording_url: 'https://r2.example/edited.mp3',
      });
      recordingEdit = { ...newEdit(7120), start: 60, end: 7000 };
      await mount('host', 7);
      await play();
      expect(played).toEqual(['https://r2.example/edited.mp3']);
      expect(went()[2]).toEqual(['SoundCloud', 'No track yet']);
      expect(went()[3]).toEqual(['Instagram', 'Nothing posted']);
    });

    it('has its own help tour, with the player and where it went', async () => {
      current = finished();
      await mount('host', 7);
      await vi.waitFor(() => expect(useTourStore().variant).toBe('listen'));
      expect(root.querySelector('[data-tour="listen-player"]')).not.toBeNull();
      expect(root.querySelector('[data-tour="listen-went"]')).not.toBeNull();
    });

    it('says where the recording is when there is no file', async () => {
      current = finished({ latest_recording: undefined, live_recorded: false });
      await mount('host', 7);
      await vi.waitFor(() =>
        expect(root.querySelector('.listen')?.textContent).toContain(
          'No usable recording · Record this show was off.'
        )
      );
      expect(aria('Play')).toBeNull();
      expect(went()[0]).toEqual(['On air', 'Live']);
    });
  });
});
describe('Add to calendar', () => {
  const menu = () => root.querySelector<HTMLElement>('.cal-menu');
  const ask = () => document.body.querySelector<HTMLElement>('.cal-ask');
  const links = (el: HTMLElement | null) =>
    [...(el?.querySelectorAll<HTMLAnchorElement>('a') ?? [])].map((a) => [
      a.textContent?.trim(),
      a.getAttribute('href'),
    ]);

  it('opens a menu with this episode for Google, Outlook and as an .ics file', async () => {
    await mount();
    await openEdit();
    button('Add to calendar').click();
    await settle();
    const [google, outlook, ics, subscribe] = links(menu());
    expect(google[0]).toBe('Google Calendar');
    expect(google[1]).toContain('calendar.google.com/calendar/render?action=TEMPLATE');
    expect(outlook[0]).toBe('Outlook');
    expect(outlook[1]).toContain('outlook.live.com/calendar/0/deeplink/compose?');
    // No download attribute: an iPhone opens the file in Calendar.
    expect(ics).toEqual(['Apple Calendar · other (.ics)', '/api/shows/42/calendar.ics']);
    expect(menu()!.querySelector('a[download]')).toBeNull();
    // Its hosts may subscribe to all their episodes.
    expect(subscribe).toEqual(['Subscribe to all your episodes', '/profile#calendar']);
  });

  it('closes on a second click, Escape, a click outside or a picked way', async () => {
    await mount();
    await openEdit();
    const toggle = button('Add to calendar');
    toggle.click();
    await settle();
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    toggle.click();
    await settle();
    expect(menu()).toBeNull();

    toggle.click();
    await settle();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await settle();
    expect(menu()).toBeNull();

    toggle.click();
    await settle();
    document.body.click();
    await settle();
    expect(menu()).toBeNull();

    toggle.click();
    await settle();
    menu()!
      .querySelector<HTMLAnchorElement>('a[href$=".ics"]')!
      .dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await settle();
    expect(menu()).toBeNull();
  });

  it('sits only in edit mode (flow rev 141)', async () => {
    await mount();
    expect(text()).not.toContain('Add to calendar');
    await openEdit();
    expect(root.querySelector('.ep-edit .ebar')!.textContent).toContain('Add to calendar');
  });

  it("is not on another host's episode", async () => {
    current = episode({ host_user_id: 7, created_by: 7, host_username: 'jonas' });
    await mount();
    expect(text()).not.toContain('Add to calendar');
  });

  it('is not in edit mode after the show', async () => {
    current = episode({ date: PAST, episode_status: 'finished' });
    await mount();
    await openEdit();
    expect(text()).toContain('Editing episode details');
    expect(text()).not.toContain('Add to calendar');
  });

  it('asks to save the episode right after Book; Not now closes it', async () => {
    await mount('host', 1, { episodeBooked: 42 });
    await vi.waitFor(() => expect(ask()).not.toBeNull());
    expect(ask()!.querySelector('h2')?.textContent).toBe('Save this episode to your calendar?');
    expect(links(ask()).map(([name]) => name)).toEqual([
      'Google Calendar',
      'Outlook',
      'Apple Calendar · other (.ics)',
    ]);
    // A reload does not ask again (the app's hash history is the window's).
    expect(window.history.state?.episodeBooked).toBeNull();
    [...ask()!.querySelectorAll('button')].find((b) => b.textContent === 'Not now')!.click();
    await settle();
    expect(ask()).toBeNull();
    expect(requests.filter((r) => r.url === '/api/calendar/ask')).toEqual([]);
  });

  it('asks after the help tour when the first visit opened one', async () => {
    const shown = vi
      .spyOn(Element.prototype, 'getClientRects')
      .mockReturnValue([new DOMRect(0, 0, 10, 10)] as unknown as DOMRectList);
    await mount('host', 1, { episodeBooked: 42 });
    const tour = useTourStore();
    tour.start('show-detail', TOURS['show-detail']);
    await settle();
    expect(ask()).toBeNull();
    tour.stop();
    await vi.waitFor(() => expect(ask()).not.toBeNull());
    shown.mockRestore();
  });

  it('closes the question on a click outside it', async () => {
    await mount('host', 1, { episodeBooked: 42 });
    await vi.waitFor(() => expect(ask()).not.toBeNull());
    // A click inside keeps it open.
    ask()!.querySelector('h2')!.click();
    await settle();
    expect(ask()).not.toBeNull();
    document.body.querySelector<HTMLElement>('.modal-backdrop')!.click();
    await settle();
    expect(ask()).toBeNull();
  });

  it('Don’t ask again turns the question off', async () => {
    await mount('host', 1, { episodeBooked: 42 });
    await vi.waitFor(() => expect(ask()).not.toBeNull());
    ask()!.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click();
    ask()!
      .querySelector<HTMLAnchorElement>('a')!
      .dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await settle();
    expect(ask()).toBeNull();
    expect(requests.find((r) => r.url === '/api/calendar/ask')).toMatchObject({
      method: 'PUT',
      body: { ask: false },
    });
  });

  it('does not ask without Book, when turned off, or on another host’s episode', async () => {
    await mount();
    expect(requests.map((r) => r.url)).not.toContain('/api/calendar');
    app?.unmount();

    askAfterBooking = false;
    await mount('host', 1, { episodeBooked: 42 });
    expect(requests.map((r) => r.url)).toContain('/api/calendar');
    expect(ask()).toBeNull();
    app?.unmount();

    askAfterBooking = true;
    requests = [];
    current = episode({ host_user_id: 7, created_by: 7, host_username: 'jonas' });
    await mount('host', 1, { episodeBooked: 42 });
    expect(requests.map((r) => r.url)).not.toContain('/api/calendar');
    expect(ask()).toBeNull();
  });
});

describe('reruns', () => {
  const box = () => aria('Replays');
  const textOf = (el: Element) => (el.textContent ?? '').trim();
  const rows = () => [...root.querySelectorAll('.ep-reruns li')].map((li) => textOf(li));
  const badges = () => [...root.querySelectorAll('.rr-badge')].map((b) => textOf(b));

  beforeEach(() => {
    reruns.reruns = [rerun(1, '2026-10-26', '13:00'), rerun(2, '2026-10-29', '00:00')];
    reruns.free = [
      {
        starts_at: '2026-10-30T12:00:00Z',
        date: '2026-10-30',
        start_time: '13:00',
        kind: 'day',
      },
    ];
  });

  it('opens Replays from its box like Instagram, and Done closes it', async () => {
    await mount();
    // Flow rev 141: a small line under the hosts, one badge per rerun.
    expect(box()!.textContent).toBe('ReplaysMo 26.10. 13:00Do 29.10. 00:00');
    expect(badges()).toEqual(['Mo 26.10. 13:00', 'Do 29.10. 00:00']);
    const list = document.getElementById(box()!.getAttribute('aria-describedby')!);
    expect(list?.textContent).toBe('Mo 26.10. 13:00Do 29.10. 00:00');
    box()!.click();
    await settle();
    expect(box()!.getAttribute('aria-expanded')).toBe('true');
    expect(root.querySelector('.ep-tabs')).toBeNull();
    expect(rows()[0]).toBe(
      'Mo 26.10. · 13:00–15:00Replay 1 · Planned · Day replay time · planned by the appChangeRemove'
    );
    button('Done').click();
    await settle();
    expect(root.querySelector('.ep-reruns')).toBeNull();
    expect(root.querySelector('.ep-tabs')).not.toBeNull();
  });

  it('changes a rerun to a free time, removes one and adds one', async () => {
    await mount();
    box()!.click();
    await settle();
    const second = () => root.querySelectorAll('.ep-reruns li')[1];
    [...second().querySelectorAll('button')].find((b) => textOf(b) === 'Change')!.click();
    await settle();
    expect(textOf(second())).toContain('New time for replay 2');
    second().querySelector<HTMLButtonElement>('.tile')!.click();
    await settle();
    [...second().querySelectorAll('button')].find((b) => textOf(b) === 'Save')!.click();
    await settle();
    expect(requests.at(-1)).toMatchObject({
      url: '/api/shows/42/reruns/2',
      method: 'PUT',
      body: { date: '2026-10-30', start_time: '13:00' },
    });
    expect(rows()[1]).toContain('set by a host');
    button('Remove').click();
    await settle();
    expect(requests.at(-1)).toMatchObject({ url: '/api/shows/42/reruns/1', method: 'DELETE' });
    expect(rows()[0]).toContain('Replay 1 · Removed');
    reruns.can_add = true;
    button('Add a replay').click();
    await settle();
    expect(requests.at(-1)).toMatchObject({ url: '/api/shows/42/reruns', method: 'POST' });
  });

  it('has no buttons for a rerun that aired and shows a missed one', async () => {
    reruns.reruns = [
      rerun(1, '2026-10-26', '13:00', { state: 'aired' }),
      rerun(2, '2026-10-29', '00:00', { state: 'missed', reason: 'no_file' }),
    ];
    reruns.can_add = false;
    await mount();
    expect(box()!.textContent).toBe('ReplaysMo 26.10. 13:00Do 29.10. 00:00 missed');
    expect(root.querySelector('.rr-badge.aired')?.textContent).toBe('Mo 26.10. 13:00');
    expect(root.querySelector('.rr-badge.missed')?.textContent).toBe('Do 29.10. 00:00 missed');
    box()!.click();
    await settle();
    expect(rows()).toEqual([
      'Mo 26.10. · 13:00–15:00Replay 1 · Aired · Day replay time · planned by the app',
      'Do 29.10. · 00:00–02:00Replay 2 · Missed · Night replay time · planned by the app',
    ]);
    expect(text()).not.toContain('Add a replay');
  });
});

describe('reruns in edit mode', () => {
  const infos = () =>
    [...root.querySelectorAll('.ep-edit .rerun-row')].map((r) => r.textContent?.trim());
  const input = (label: string) =>
    root.querySelector<HTMLInputElement>(`.ep-edit input[aria-label="${label}"]`)!;
  async function type(el: HTMLInputElement, value: string) {
    el.value = value;
    el.dispatchEvent(new Event('input'));
    await settle();
  }
  const rerunCalls = () =>
    requests.filter((r) => r.url.startsWith('/api/shows/42/reruns') && r.method !== 'GET');

  beforeEach(() => {
    reruns.reruns = [rerun(1, '2026-10-26', '13:00'), rerun(2, '2026-10-29', '00:00')];
  });

  it('changes, removes and adds reruns on Save: changes first, then removes, then adds', async () => {
    await mount();
    await openEdit();
    expect(infos()).toEqual([
      'Replay 1 · Planned · Day replay time · planned by the app',
      'Replay 2 · Planned · Night replay time · planned by the app',
    ]);
    expect(input('Replay 2 · Start').value).toBe('00:00');
    // Two planned: no Add a replay yet.
    expect(text()).not.toContain('Add a replay');
    await type(input('Replay 2 · Start'), '01:00');
    aria('Remove replay 1')!.click();
    await settle();
    button('Add a replay').click();
    await settle();
    expect(infos().at(-1)).toBe('New replay · takes the next free replay time');
    // Nothing goes out before Save.
    expect(rerunCalls()).toEqual([]);
    button('Save').click();
    await settle();
    expect(rerunCalls()).toEqual([
      {
        url: '/api/shows/42/reruns/2',
        method: 'PUT',
        body: { date: '2026-10-29', start_time: '01:00' },
      },
      { url: '/api/shows/42/reruns/1', method: 'DELETE', body: undefined },
      { url: '/api/shows/42/reruns', method: 'POST', body: {} },
    ]);
    expect(root.querySelector('.ep-edit')).toBeNull();
    // The heading shows the reruns as the server has them now.
    expect(root.querySelector('button[aria-label="Replays"]')!.textContent).toBe(
      'ReplaysDo 29.10. 01:00'
    );
  });

  it('drops the rerun changes on Cancel', async () => {
    await mount();
    await openEdit();
    aria('Remove replay 2')!.click();
    await settle();
    expect(infos()).toHaveLength(1);
    button('Cancel').click();
    await settle();
    expect(rerunCalls()).toEqual([]);
    await openEdit();
    expect(infos()).toHaveLength(2);
  });

  it('keeps an aired rerun read-only and without ×', async () => {
    current = episode({ date: PAST, episode_status: 'finished' });
    reruns.reruns = [
      rerun(1, '2026-10-26', '13:00', { state: 'aired' }),
      rerun(2, '2026-10-29', '00:00'),
    ];
    await mount();
    await openEdit();
    expect(input('Replay 1 · Date').disabled).toBe(true);
    expect(input('Replay 1 · Start').disabled).toBe(true);
    expect(aria('Remove replay 1')).toBeNull();
    expect(input('Replay 2 · Date').disabled).toBe(false);
    expect(aria('Remove replay 2')).not.toBeNull();
  });

  it('keeps the reruns read-only during Show time', async () => {
    current = episode({ on_air: true });
    await mount();
    await openEdit();
    expect(input('Replay 1 · Date').disabled).toBe(true);
    expect(input('Replay 2 · Start').disabled).toBe(true);
    expect(aria('Remove replay 1')).toBeNull();
    expect(aria('Remove replay 2')).toBeNull();
    expect(text()).not.toContain('Add a replay');
  });

  it('keeps the form open with the error, and reloads what went through', async () => {
    rerunError = Response.json({ error: 'That time is taken.' }, { status: 409 });
    await mount();
    await openEdit();
    await type(root.querySelector<HTMLInputElement>('.ep-edit input.big')!, 'Brunchtime #31b');
    await type(input('Replay 1 · Start'), '14:00');
    requests = [];
    button('Save').click();
    await settle();
    expect(requests.find((r) => r.method === 'PUT' && r.url === '/api/shows/42')).toBeTruthy();
    expect(root.querySelector('.ep-edit [role="alert"]')?.textContent).toBe('That time is taken.');
    // The title went through: the page reloads the episode and its reruns.
    expect(requests.filter((r) => r.method === 'GET').map((r) => r.url)).toEqual(
      expect.arrayContaining(['/api/shows/42', '/api/shows/42/reruns'])
    );
    expect(root.querySelector('.ep-edit')).not.toBeNull();
  });
});

describe('flow', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('Episode matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-20T10:00:00Z'));
    current = episode({ date: '2026-10-25' });
    announcements = [announcement('pre', { scheduled_at: FR_2310_1800 }), announcement('onair')];
    await mount();
    // The flow screen shows the Social media section: open its tab.
    tab(3).click();
    await settle();
    await expectFlow('episode', root);
  });

  it('Episode · Replays matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-20T10:00:00Z'));
    current = episode({ date: '2026-10-25' });
    reruns.reruns = [rerun(1, '2026-10-26', '13:00'), rerun(2, '2026-10-29', '00:00')];
    // Two planned: no Add a replay.
    reruns.can_add = false;
    await mount();
    aria('Replays')!.click();
    await settle();
    const card = root.querySelector('.ep-reruns')!;
    await expectFlow('episode-reruns', card);
  });

  it('Episode · Add to calendar matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-20T10:00:00Z'));
    current = episode({ date: '2026-10-25' });
    await mount();
    await openEdit();
    button('Add to calendar').click();
    await settle();
    const menu = root.querySelector('.cal-menu')!;
    await expectFlow('episode-calendar', menu);
  });

  it('Episode · Booked matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-20T10:00:00Z'));
    current = episode({ date: '2026-11-01' });
    await mount('host', 1, { episodeBooked: 42 });
    await vi.waitFor(() => expect(dialog()?.querySelector('.cal-ask')).toBeTruthy());
    // The popup's own content; its frame (Close) belongs to every popup.
    const popup = dialog()!.querySelector('.cal-ask')!;
    await expectFlow('episode-booked', popup);
  });

  it('Pre-announcement matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-20T10:00:00Z'));
    current = episode({ date: '2026-10-25', description: 'Guest mix with Juno Park.' });
    times = [
      { scheduled_at: FR_2310_1800, free: true, default: true },
      { scheduled_at: '2026-10-24T10:00:00Z', free: true },
      { scheduled_at: '2026-10-24T16:00:00Z', free: true },
    ];
    await mount('host', 1, undefined, '/shows/42/announce/pre');
    await vi.waitFor(() => expect(text()).toContain('Fr 23.10. · 18:00'));
    await expectFlow('announce', root);
  });

  it('Book a time matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-20T10:00:00Z'));
    current = episode({ date: '2026-10-25', description: 'Guest mix with Juno Park.' });
    times = [
      { scheduled_at: FR_2310_1800, free: true, default: true },
      { scheduled_at: '2026-10-24T10:00:00Z', free: true },
      { scheduled_at: '2026-10-24T16:00:00Z', free: true },
    ];
    await mount('host', 1, undefined, '/shows/42/announce/pre');
    await vi.waitFor(() => expect(text()).toContain('Fr 23.10. · 18:00'));
    (root.querySelector('.goes-out') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(dialog()?.textContent).toContain('Book this time'));
    // The popup's own content; its frame (Close) belongs to every popup.
    const popup = dialog()!.querySelector('.book-time')!;
    await expectFlow('book-time', popup);
  });

  it('Episode · Pre-recorded matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-11-01T10:00:00Z'));
    current = episode({
      date: '2026-11-08',
      stream_mode: 'prerecorded',
      prerecorded_filename: 'brunchtime-0811.mp3',
      prerecorded_url: 'https://r2.example/brunchtime-0811.mp3',
      prerecorded_duration_secs: 7120,
      prerecorded_confirmed_at: '2026-11-01T10:00:00Z',
    });
    await mount();
    await expectFlow('episode-pre', root);
  });

  it('Episode (other host) matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-20T10:00:00Z'));
    current = episode({
      title: 'Night Shift',
      date: '2026-10-27',
      start_time: '20:00',
      end_time: '22:00',
      series_slug: 'night-shift',
      series_name: 'Night Shift',
      host_user_id: 7,
      created_by: 7,
      host_username: 'jonas',
      episode_status_label: 'Upcoming',
    });
    reruns = {
      can_edit: false,
      can_add: false,
      reruns: [rerun(1, '2026-10-28', '13:00'), rerun(2, '2026-11-02', '00:00')],
      free: [],
    };
    await mount();
    await expectFlow('episode-view', root);
  });

  it('Episode (other host) · ended matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-10-21T10:00:00Z'));
    current = episode({
      title: 'Night Shift',
      date: '2026-10-20',
      start_time: '20:00',
      end_time: '22:00',
      series_slug: 'night-shift',
      series_name: 'Night Shift',
      host_user_id: 7,
      created_by: 7,
      host_username: 'jonas',
      episode_status: 'finished',
      soundcloud_url: 'https://soundcloud.com/radio-moafunk/night-shift',
      soundcloud_public: true,
      latest_recording: {
        id: 1,
        version: 'v1',
        status: 'raw',
        duration_ms: 7120000,
        download_url: 'https://r2.example/v1.mp3',
      },
    });
    announcements = [
      announcement('pre', { state: 'sent', sent_at: FR_2310_1800 }),
      announcement('post', { state: 'sent', sent_at: FR_2310_1800 }),
    ];
    reruns = {
      can_edit: false,
      can_add: false,
      reruns: [rerun(1, '2026-10-21', '13:00'), rerun(2, '2026-10-26', '00:00')],
      free: [],
    };
    await mount();
    await vi.waitFor(() => expect(aria('Play')).not.toBeNull());
    await expectFlow('episode-view-ended', root);
  });

  it('Episode · Pre-recorded, no file matches the flow', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-11-01T10:00:00Z'));
    current = episode({
      date: '2026-11-08',
      title: 'Brunchtime #32',
      description: 'Guest mix with Juno Park.',
      stream_mode: 'prerecorded',
    });
    await mount();
    await expectFlow('episode-pre-nofile', root);
  });
});

describe('co-hosts (#1047)', () => {
  const HOSTS: SeriesHost[] = [
    { user_id: 1, username: 'lena', role: 'owner' },
    { user_id: 2, username: 'jonas', role: 'cohost' },
    { user_id: 3, username: 'mira', role: 'episode' },
  ];
  /** The Hosts row of the Edit form: "Hosts | names", without its × buttons. */
  function hostsRow(): string {
    const row = root.querySelector('.hosts-row > div')!.cloneNode(true) as Element;
    row.querySelectorAll('button').forEach((b) => b.remove());
    return [...row.children].map((c) => c.textContent?.replace(/\s+/g, ' ').trim()).join(' | ');
  }
  const removes = () =>
    [...root.querySelectorAll('.hosts-row button')].map((b) => b.getAttribute('aria-label'));
  const hostRequests = () => requests.filter((r) => r.url.startsWith('/api/shows/42/hosts'));

  it('lets a host of the Show add an episode co-host at once and remove one after asking', async () => {
    current = episode({ hosts: HOSTS });
    await mount();
    await vi.waitFor(() => expect(text()).toContain('Hosts: lena, jonas · mira'));
    button('Edit').click();
    await vi.waitFor(() => expect(root.querySelector('.hosts-row')).not.toBeNull());
    expect(hostsRow()).toBe('Hosts | lena, jonas · mira');
    expect(removes()).toEqual(['Remove mira']);
    expect(text()).toContain('Delete episode');

    (root.querySelector('[role="combobox"]') as HTMLInputElement).focus();
    await nextTick();
    [...root.querySelectorAll<HTMLElement>('[role="option"]')]
      .find((o) => o.textContent?.trim() === 'kai')!
      .click();
    await vi.waitFor(() => expect(hostsRow()).toBe('Hosts | lena, jonas · mira, kai'));
    expect(hostRequests()).toEqual([
      { url: '/api/shows/42/hosts', method: 'POST', body: { user_id: 4 } },
    ]);

    vi.spyOn(window, 'confirm').mockReturnValueOnce(true);
    (root.querySelector('[aria-label="Remove mira"]') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(hostsRow()).toBe('Hosts | lena, jonas · kai'));
    expect(hostRequests().at(-1)).toMatchObject({ url: '/api/shows/42/hosts/3', method: 'DELETE' });
  });

  it('gives an episode co-host Edit and Leave episode, but no Delete episode or Add host', async () => {
    current = episode({ hosts: HOSTS, can_edit: true, can_manage: false });
    const router = await mount('host', 3);
    await vi.waitFor(() => expect(text()).toContain('Hosts: lena, jonas · mira'));
    button('Edit').click();
    await vi.waitFor(() => expect(root.querySelector('.hosts-row')).not.toBeNull());
    expect(removes()).toEqual([]);
    expect(text()).not.toContain('Add host');
    expect(text()).not.toContain('Delete episode');

    vi.spyOn(window, 'confirm').mockReturnValueOnce(true);
    button('Leave episode').click();
    await vi.waitFor(() => expect(router.currentRoute.value.path).toBe('/dashboard'));
    expect(hostRequests()).toEqual([
      { url: '/api/shows/42/hosts/3', method: 'DELETE', body: undefined },
    ]);
  });

  it("shows a co-host who did not go live what the host's browser saved, read-only", async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    // As on staging and prod: a public stream is set, so On air has "What listeners hear".
    const stream = config.stream as { icecast: string };
    const icecast = stream.icecast;
    stream.icecast = 'https://stream.example/live.mp3';
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
    try {
      // 12:42 in Berlin; on air since 12:01, the last save 10 s ago.
      vi.setSystemTime(new Date(`${FUTURE}T11:42:00Z`));
      const since = Date.parse(`${FUTURE}T11:01:00Z`);
      current = episode({
        hosts: HOSTS,
        can_edit: true,
        can_manage: false,
        on_air: true,
        studio_log: {
          soundcheck: {
            at: since - 60_000,
            input: 'Focusrite USB',
            checks: [
              { id: 'music', name: 'Music', state: 'ok', detail: 'Good · peak −9 dB' },
              { id: 'mic', name: 'Mic', state: 'skipped', detail: 'Not in this show' },
              { id: 'server', name: 'Server', state: 'ok', detail: 'Received your audio' },
              { id: 'return', name: 'Return feed', state: 'ok', detail: 'Your audio comes back' },
            ],
          },
          on_air: {
            at: Date.now() - 10_000,
            since,
            ended: false,
            input: 'Focusrite USB',
            gain: 1.2,
            connection: 'stable',
            upload_kbps: 201,
            buffer_s: 0.4,
            rtt_ms: 38,
            history: [190, 201],
            target_kbps: 192,
            quality: 'auto',
          },
        },
      });
      streamStatus = { active: true, user: 'lena' };
      await mount('host', 2);
      await vi.waitFor(() =>
        expect(root.querySelector('.on-air-clock')?.textContent).toBe('00:41:00')
      );
      expect(panel()).toContain('Input Focusrite USB');
      expect(panel()).toContain('Input gain120 %');
      expect(panel()).toContain('Upload201 kbps');
      expect(panel()).toContain('Auto · 192 kbps');
      // No listener count, no moments, and no waveform: only the sending tab has it.
      expect(panel()).not.toContain('listening');
      expect(panel()).not.toContain('Moments');
      expect(root.querySelector('.wave')).toBeNull();
      // Read-only: no gain fader, quality buttons or reply. Only "What listeners hear"
      // works (Unmute, Monitor volume): it changes nothing but this tab's sound.
      const controls = [
        ...root.querySelector('.on-air')!.querySelectorAll('button, input, select, textarea'),
      ].map((e) => {
        const label = (e as HTMLInputElement).labels?.[0];
        return label ? (label.querySelector('.label') ?? label).textContent : e.textContent?.trim();
      });
      expect(controls).toEqual(['Unmute', 'Monitor volume']);

      // No save for a minute: the bar says the values may be old.
      vi.setSystemTime(new Date(`${FUTURE}T11:43:00Z`));
      await new Promise((resolve) => setTimeout(resolve, 1100));
      await settle();
      expect(panel()).toContain('Last update');
    } finally {
      vi.useRealTimers();
      stream.icecast = icecast;
    }
  });

  it('gives a co-host who did not go live Listen live, not Back to On Air', async () => {
    current = episode({ hosts: HOSTS, can_edit: true, can_manage: false, on_air: true });
    streamStatus = { active: true, user: 'lena' };
    await mount('host', 2);
    await vi.waitFor(() => expect(shown('.on-air')).toBe(true));
    expect(root.querySelector('.on-air .listen')).not.toBeNull();
    expect(text()).not.toContain('Back to On Air');
  });
});
