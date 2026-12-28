import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, ref, type App, type Component } from 'vue';
import { createPinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView } from 'vue-router';
import NavBar from '@shared/components/NavBar.vue';
import appRouter from '../router';
import { useAuthStore } from '../stores/auth';
import { useTourStore } from '../stores/tour';
import TourOverlay from '../tour/TourOverlay.vue';
import { place, STEP_TOURS, stepKey, tourFor, TOURS } from '../tour/tours';
import type { TourTexts, User, WelcomeText } from '../api';

/** The welcome box in the seen list. */
const START = 'start-message';

describe('place', () => {
  const view = { width: 1200, height: 800 };
  const pop = { width: 360, height: 200 };

  it('puts the bubble on its own side, centred on the target', () => {
    const p = place({ top: 100, left: 400, width: 200, height: 100 }, pop, view, 'bottom');
    expect(p).toEqual({ side: 'bottom', top: 218, left: 320, notch: 180 });
  });

  it('flips to the other side when there is no room', () => {
    const p = place({ top: 600, left: 400, width: 200, height: 150 }, pop, view, 'bottom');
    expect(p.side).toBe('top');
    expect(p.top).toBe(600 - 18 - 200);
  });

  it('takes the side with the most room when neither fits, and stays in view', () => {
    const p = place({ top: 20, left: 20, width: 700, height: 760 }, pop, view, 'bottom');
    expect(p.side).toBe('right');
    expect(p.left).toBe(738);
    expect(p.top).toBeGreaterThanOrEqual(12);
    expect(p.top + pop.height).toBeLessThanOrEqual(view.height - 12);
  });

  it('keeps the bubble inside the viewport at the edge', () => {
    const p = place({ top: 10, left: 1100, width: 32, height: 32 }, pop, view, 'bottom');
    expect(p.left).toBe(1200 - 360 - 12);
    // The notch still points at the target, but keeps off the round corner.
    expect(p.notch).toBe(1116 - p.left);
    expect(place({ top: 10, left: 1160, width: 32, height: 32 }, pop, view, 'bottom').notch).toBe(
      360 - 24
    );
  });
});

describe('tourFor', () => {
  it('has a tour on every page a host can open: what the page is for first, the ? button last', () => {
    // Pages with no role list are open to every signed-in user, hosts too.
    const open = ['show-create', 'stream-live', 'stream-on-air', 'change-password'];
    const pages = appRouter
      .getRoutes()
      .filter((r) => (r.meta.roles as string[] | undefined)?.includes('host'))
      .map((r) => String(r.name))
      .concat(open)
      // Another host's episode: read-only, or for listening once finished.
      .concat(['show-detail:view', 'show-detail:listen']);
    expect(pages.length).toBeGreaterThan(10);
    for (const name of pages) {
      const tour = tourFor(name, 'host');
      expect(tour, name).not.toBeNull();
      expect(tour!.steps[0].title).toBe('What this page is for');
      expect(tour!.steps[0].target).toBeUndefined();
      expect(tour!.steps.at(-1)!.target).toBe('[data-tour="help"]');
    }
  });

  it('has the host tours for admins, none for guests or other pages', () => {
    expect(tourFor('dashboard', 'admin')).toBe(tourFor('dashboard', 'host'));
    expect(tourFor('dashboard', 'superadmin')).toBe(tourFor('dashboard', 'host'));
    expect(tourFor('dashboard', 'guest')).toBeNull();
    expect(tourFor('dashboard', undefined)).toBeNull();
    expect(tourFor('users', 'host')).toBeNull();
    expect(tourFor(undefined, 'host')).toBeNull();
  });

  it('names every step of a tour by a different key, for the admin edits', () => {
    for (const [key, tour] of Object.entries(TOURS)) {
      const keys = tour.steps.map(stepKey);
      expect(new Set(keys).size, key).toBe(keys.length);
    }
  });

  it('points every step at a part that a page marks with data-tour', () => {
    const sources = Object.values(
      import.meta.glob(['../**/*.vue', '../../shared/**/*.vue'], {
        query: '?raw',
        import: 'default',
        eager: true,
      })
    ).join('\n');
    const marks = new Set([...sources.matchAll(/data-tour="([a-z0-9-]+)"/g)].map((m) => m[1]));
    // The step bar builds its marks from the tab index.
    if (sources.includes('`episode-tab-${'))
      [0, 1, 2, 3].forEach((i) => marks.add(`episode-tab-${i}`));
    for (const [key, tour] of Object.entries(TOURS)) {
      for (const { target } of tour.steps) {
        if (target)
          expect(marks, `${key}: ${target}`).toContain(target.slice('[data-tour="'.length, -2));
      }
    }
  });
});

describe('page help tour', () => {
  let app: App | undefined;
  let root: HTMLElement;
  /** What GET /api/settings/tours answers: the admin's edits. */
  let texts: TourTexts;
  /** What GET /api/settings/welcome answers. */
  let welcome: WelcomeText;
  /** The seen list on the server, by user id; POST /api/tours/seen adds to it. */
  let serverSeen: Record<number, string[]>;
  /** The signed-in user, for the seen list. */
  let who: number;
  let seenDown: boolean;
  /** lena never opened a tour. */
  const noToursSeen = () => (serverSeen[1] = serverSeen[1].filter((k) => k.startsWith(START)));
  /** lena never got the welcome box. */
  const notWelcomed = () => (serverSeen[1] = serverSeen[1].filter((k) => !k.startsWith(START)));

  /** A dashboard with only some of its tour targets: the rest are skipped. */
  const Page = {
    render: () =>
      h('div', [
        h('section', { 'data-tour': 'on-air' }, 'On air'),
        h('section', { 'data-tour': 'episodes' }, 'Episodes'),
      ]),
  };

  beforeEach(() => {
    // Node's own localStorage hides jsdom's: give the store a fresh one.
    const items = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => items.get(k) ?? null,
      setItem: (k: string, v: string) => void items.set(k, v),
    });
    // lena opened every tour and had her welcome box; the first-visit tests clear this.
    serverSeen = { 1: [START, ...Object.keys(TOURS)] };
    who = 1;
    seenDown = false;
    texts = {};
    welcome = {};
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string, init?: RequestInit) => {
        if (url === '/api/settings/tours') return Response.json(texts);
        if (url === '/api/settings/welcome') return Response.json(welcome);
        if (url === '/api/tours/seen' && init?.method === 'POST') {
          const keys: string[] = JSON.parse(init.body as string);
          const had = serverSeen[who] ?? [];
          serverSeen[who] = [...had, ...keys.filter((k) => !had.includes(k))];
          return new Response(null, { status: 204 });
        }
        if (url === '/api/tours/seen')
          return seenDown
            ? Response.json({ error: 'down' }, { status: 500 })
            : Response.json(serverSeen[who] ?? []);
        throw new Error(`Unexpected API request: ${url}`);
      })
    );
    root = document.createElement('div');
    document.body.appendChild(root);
    // jsdom lays nothing out: give every element a box, so it counts as shown,
    // except inside [hidden] (a card of a step that is not open).
    vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function (this: Element) {
      return (this.closest('[hidden]')
        ? []
        : [new DOMRect(0, 0, 10, 10)]) as unknown as DOMRectList;
    });
  });

  afterEach(() => {
    app?.unmount();
    app = undefined;
    root.remove();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  async function mount(role: User['role'], name = 'dashboard', page: Component = Page, id = 1) {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', name, component: page },
        { path: '/other', name: 'users', component: { render: () => h('p', 'Users') } },
      ],
    });
    const pinia = createPinia();
    app = createApp({ render: () => [h(NavBar), h(RouterView), h(TourOverlay)] });
    app.use(pinia).use(router);
    who = id;
    useAuthStore(pinia).user = { id, username: 'lena', role };
    await router.push('/');
    await router.isReady();
    app.mount(root);
    // The admin's text edits load first.
    for (let i = 0; i < 4; i++) {
      await new Promise((resolve) => setTimeout(resolve, 0));
      await nextTick();
    }
    return router;
  }

  const help = () => root.querySelector<HTMLButtonElement>('[data-tour="help"]');
  const dialog = () => root.querySelector('[role="dialog"]');
  const text = (el: Element | null) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
  const button = (label: string) =>
    [...(dialog()?.querySelectorAll('button') ?? [])].find(
      (b) => (b.getAttribute('aria-label') ?? text(b)) === label
    )!;
  async function click(el: HTMLElement | null) {
    el!.click();
    await nextTick();
    await nextTick();
  }
  /** Starts the tour and clicks through it: the step titles. */
  async function walk() {
    await click(help());
    const titles: string[] = [];
    for (let i = 0; i < 30 && dialog(); i++) {
      titles.push(text(dialog()!.querySelector('h2')));
      await click(button('Next →') ?? button('Done'));
    }
    return titles;
  }

  it('on an episode, walks through the step boxes, not the parts of their cards', async () => {
    const Episode = {
      render: () =>
        h('div', [
          h('header', { 'data-tour': 'episode' }),
          [0, 1, 2].map((i) => h('button', { 'data-tour': `episode-tab-${i}` })),
          // The Soundcheck step is open; the other cards are hidden.
          h('section', [
            h('div', { 'data-tour': 'studio-input' }),
            h('ol', { 'data-tour': 'studio-checks' }),
          ]),
          h('section', { hidden: true }, [h('div', { 'data-tour': 'broadcast' })]),
          h('section', { hidden: true }, [h('div', { 'data-tour': 'rec-file' })]),
        ]),
    };
    await mount('host', 'show-detail', Episode);
    expect(await walk()).toEqual([
      'What this page is for',
      'This episode',
      'Soundcheck',
      'On air',
      'Recording',
      'Help any time',
    ]);
  });

  it('a step’s own tour walks through the parts of its card that are on the page', async () => {
    const Episode = {
      render: () =>
        h('div', [
          h('div', { 'data-tour': 'studio-input' }),
          h('ol', { 'data-tour': 'studio-checks' }),
          h('section', { hidden: true }, [h('div', { 'data-tour': 'set-file' })]),
        ]),
    };
    await mount('host', 'show-detail', Episode);
    await useTourStore().startWhenShown(STEP_TOURS[0], tourFor(STEP_TOURS[0], 'host', {})!);
    await nextTick();
    expect(text(dialog())).toContain('Soundcheck · step 1 of 3');
    const titles: string[] = [];
    for (let i = 0; i < 10 && dialog(); i++) {
      titles.push(text(dialog()!.querySelector('h2')));
      await click(button('Next →') ?? button('Done'));
    }
    // It ends on its last part, not on the ? in the nav bar.
    expect(titles).toEqual(['What this step is for', 'Audio input', 'Checks']);
  });

  it('a step’s tour waits for its card, and does not start once stopped', async () => {
    const card = ref(false);
    const Episode = {
      render: () => h('div', card.value ? [h('div', { 'data-tour': 'rec-file' })] : []),
    };
    await mount('host', 'show-detail', Episode);
    const tour = useTourStore();
    const recording = tourFor(STEP_TOURS[2], 'host', {})!;
    const started = tour.startWhenShown(STEP_TOURS[2], recording);
    await new Promise((done) => requestAnimationFrame(done));
    expect(tour.step).toBeNull();
    card.value = true;
    await started;
    expect(tour.steps.map((s) => s.title)).toEqual(['What this step is for', 'File']);
    tour.stop();

    // A page change while it waits (stop) drops it.
    card.value = false;
    await nextTick();
    const dropped = tour.startWhenShown(STEP_TOURS[2], recording);
    tour.stop();
    await dropped;
    expect(tour.step).toBeNull();
  });

  it('shows another host’s finished episode its own tour, named by the page', async () => {
    const Listen = {
      setup() {
        useTourStore().variant = 'listen';
        return () =>
          h('div', [
            h('header', { 'data-tour': 'episode' }),
            h('section', { 'data-tour': 'listen-player' }),
            h('dl', { 'data-tour': 'listen-went' }),
          ]);
      },
    };
    noToursSeen();
    await mount('host', 'show-detail', Listen);
    expect(text(dialog())).toContain('Another host’s finished episode');
    await click(button('Skip tour'));
    expect(await walk()).toEqual([
      'What this page is for',
      'This episode',
      'Recording',
      'Where it went',
      'Help any time',
    ]);
    // Seen per tour: the own Episode tour keeps its dot.
    expect(serverSeen[1]).toEqual([START, 'show-detail:listen']);
  });

  it('walks through the steps on the page, then ends on the ? button', async () => {
    await mount('host');
    expect(dialog()).toBeNull();
    await click(help());

    expect(help()!.getAttribute('aria-pressed')).toBe('true');
    // The Feedback widget hides while the tour runs.
    expect(document.body.classList.contains('tour-running')).toBe(true);
    // First the box in the middle: no part of the page is lit.
    expect(text(dialog())).toContain('Dashboard · step 1 of 4');
    expect(text(dialog()!.querySelector('h2'))).toBe('What this page is for');
    expect(text(dialog())).toContain('Your start page');
    expect(dialog()!.classList.contains('center')).toBe(true);
    expect(root.querySelector('.hole')).toBeNull();
    expect(text(dialog())).not.toContain('Back');

    await click(button('Next →'));
    expect(text(dialog())).toContain('step 2 of 4');
    expect(text(dialog()!.querySelector('h2'))).toBe('On air');
    expect(dialog()!.classList.contains('center')).toBe(false);

    await click(button('Next →'));
    expect(text(dialog()!.querySelector('h2'))).toBe('Episodes');

    await click(button('Back'));
    expect(text(dialog()!.querySelector('h2'))).toBe('On air');

    await click(button('Next →'));
    await click(button('Next →'));
    expect(text(dialog()!.querySelector('h2'))).toBe('Help any time');
    await click(button('Done'));

    expect(dialog()).toBeNull();
    expect(help()!.getAttribute('aria-pressed')).toBe('false');
    expect(document.body.classList.contains('tour-running')).toBe(false);
    expect(document.activeElement).toBe(help());
  });

  it('closes with Skip tour and with Escape', async () => {
    await mount('host');
    await click(help());
    await click(button('Skip tour'));
    expect(dialog()).toBeNull();

    await click(help());
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await nextTick();
    expect(dialog()).toBeNull();
  });

  it('steps with the arrow keys', async () => {
    await mount('host');
    await click(help());
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }));
    await nextTick();
    expect(text(dialog()!.querySelector('h2'))).toBe('On air');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft' }));
    await nextTick();
    expect(text(dialog()!.querySelector('h2'))).toBe('What this page is for');
  });

  it('ends when the page changes', async () => {
    const router = await mount('host');
    await click(help());
    await router.push('/other');
    await nextTick();
    expect(dialog()).toBeNull();
    // No tour on that page, so no ?.
    expect(help()).toBeNull();
  });

  it('opens by itself on a user’s first visit to a page, and only then', async () => {
    noToursSeen();
    const Any = {
      render: () => [
        h('section', { 'data-tour': 'my-shows' }),
        h('section', { 'data-tour': 'about-you' }),
      ],
    };
    await mount('host', 'shows', Any);
    expect(text(dialog())).toContain('Shows · step 1');
    await click(button('Skip tour'));
    expect(help()!.classList.contains('fresh')).toBe(false);
    expect(serverSeen[1]).toEqual([START, 'shows']);

    app!.unmount();
    root.innerHTML = '';
    await mount('host', 'shows', Any);
    expect(dialog()).toBeNull();

    // Another page is a first visit again, and so is the same page for another user.
    app!.unmount();
    root.innerHTML = '';
    await mount('host', 'profile', Any);
    expect(text(dialog())).toContain('Profile · step 1');

    app!.unmount();
    root.innerHTML = '';
    await mount('host', 'shows', Any, 2);
    expect(text(dialog())).toContain('Shows · step 1');
  });

  it('waits on a first visit until the page has loaded and no dialog is open', async () => {
    noToursSeen();
    const loaded = ref(false);
    const asking = ref(true);
    const more = ref(false);
    const Slow = {
      render: () =>
        h('div', [
          loaded.value ? h('section', { 'data-tour': 'my-shows' }) : null,
          more.value ? h('section', { 'data-tour': 'other-shows' }) : null,
          asking.value ? h('div', { 'aria-modal': 'true' }) : null,
        ]),
    };
    const later = () => new Promise((done) => setTimeout(done, 250));
    await mount('host', 'shows', Slow);
    await later();
    expect(dialog()).toBeNull();
    // The ? keeps its dot: the tour was not shown yet.
    expect(help()!.classList.contains('fresh')).toBe(true);

    loaded.value = true;
    await later();
    expect(dialog()).toBeNull();

    asking.value = false;
    await later();
    expect(text(dialog())).toContain('Shows · step 1 of 3');

    // A part that loads while the first box is open joins the tour.
    more.value = true;
    await later();
    expect(text(dialog())).toContain('Shows · step 1 of 4');
  });

  it('does not open on the next page when the user left before the page had loaded', async () => {
    noToursSeen();
    const router = await mount('host', 'shows', { render: () => h('p', 'Loading') });
    await router.push('/other');
    await new Promise((done) => setTimeout(done, 250));
    expect(dialog()).toBeNull();
    expect(serverSeen[1]).toEqual([START]);
  });

  it('keeps the seen list on the server: a new browser or a new login opens nothing again', async () => {
    noToursSeen();
    const Any = { render: () => h('section', { 'data-tour': 'my-shows' }) };
    await mount('host', 'shows', Any);
    await click(button('Skip tour'));

    // Another browser: its storage is empty, the server still knows.
    app!.unmount();
    root.innerHTML = '';
    localStorage.setItem('tour_seen', '[]');
    await mount('host', 'shows', Any);
    expect(dialog()).toBeNull();
  });

  it('moves the old per-browser seen lists to the server once, keeping other users’ entries', async () => {
    serverSeen[1] = [];
    // Bare keys are from before user ids (and the e2e seed); "1" is lena's welcome box.
    localStorage.setItem('tour_seen', JSON.stringify(['shows', '1:profile', '2:dashboard']));
    localStorage.setItem('welcome_seen', JSON.stringify(['1', '1:2', '2']));
    await mount('host', 'shows', { render: () => h('section', { 'data-tour': 'my-shows' }) });
    expect(dialog()).toBeNull();
    expect(serverSeen[1]).toEqual(['shows', 'profile', START, `${START}:2`]);
    expect(JSON.parse(localStorage.getItem('tour_seen')!)).toEqual(['2:dashboard']);
    expect(JSON.parse(localStorage.getItem('welcome_seen')!)).toEqual(['2']);
  });

  it('opens nothing by itself when the seen list does not load; the ? still works', async () => {
    noToursSeen();
    notWelcomed();
    seenDown = true;
    await mount('host');
    await new Promise((done) => setTimeout(done, 250));
    expect(dialog()).toBeNull();
    await click(help());
    expect(text(dialog())).toContain('Dashboard · step 1');
  });

  it('drops the waiting tour when the page turns out to be a variant whose tour is off', async () => {
    noToursSeen();
    texts = { 'show-detail:view': { off: true } };
    const loaded = ref(false);
    await mount('host', 'show-detail', {
      render: () => h('div', loaded.value ? [h('header', { 'data-tour': 'episode' })] : []),
    });
    useTourStore().variant = 'view';
    loaded.value = true;
    await new Promise((done) => setTimeout(done, 250));
    expect(dialog()).toBeNull();
  });

  it('shows the ? to admins (they get the host pages), not to guests', async () => {
    await mount('admin');
    expect(help()).not.toBeNull();

    app!.unmount();
    root.innerHTML = '';
    await mount('guest');
    expect(help()).toBeNull();
  });

  it('welcomes a host on their first visit, then shows the tour on request', async () => {
    notWelcomed();
    await mount('host');

    expect(text(dialog()!.querySelector('h2'))).toBe('Hi lena!');
    expect(text(dialog())).toContain('Welcome to Moafunk');
    expect(dialog()!.classList.contains('center')).toBe(true);
    expect(dialog()!.querySelector('.dots')).toBeNull();
    expect(serverSeen[1]).toContain(START);

    await click(button('Show me around →'));
    expect(text(dialog()!.querySelector('h2'))).toBe('What this page is for');
    expect(text(dialog())).toContain('Dashboard · step 1 of 4');
  });

  it('closes the welcome box with Not now; the next visit opens the tour instead', async () => {
    notWelcomed();
    noToursSeen();
    await mount('host');
    await click(button('Not now'));
    expect(dialog()).toBeNull();

    app!.unmount();
    root.innerHTML = '';
    await mount('host');
    expect(text(dialog()!.querySelector('h2'))).toBe('What this page is for');
  });

  it('shows the admin’s start message, and again once when they raise its version', async () => {
    welcome = { emoji: '📣', title: 'News, {name}!', text: 'New studio.' };
    // lena saw the first start message.
    await mount('host');
    expect(dialog()).toBeNull();

    app!.unmount();
    root.innerHTML = '';
    welcome = { ...welcome, version: 1 };
    await mount('host');
    expect(text(dialog()!.querySelector('h2'))).toBe('News, lena!');
    expect(text(dialog()!.querySelector('.badge'))).toBe('📣');
    expect(text(dialog())).toContain('New studio.');
    expect(serverSeen[1].filter((k) => k.startsWith(START))).toEqual([START, `${START}:1`]);
    await click(button('Not now'));

    app!.unmount();
    root.innerHTML = '';
    await mount('host');
    expect(dialog()).toBeNull();
  });

  it('welcomes on the Dashboard only, and not guests', async () => {
    notWelcomed();
    await mount('host', 'shows');
    expect(dialog()).toBeNull();

    app!.unmount();
    root.innerHTML = '';
    await mount('guest');
    expect(dialog()).toBeNull();
  });

  it('shows the admin’s texts and leaves out the steps they turned off', async () => {
    texts = {
      dashboard: {
        steps: {
          intro: { title: 'Start here', text: 'Your page.' },
          '[data-tour="on-air"]': { off: true },
        },
      },
    };
    await mount('host');
    await click(help());
    expect(text(dialog())).toContain('Your page.');
    expect(text(dialog())).toContain('Dashboard · step 1 of 3');
    await click(button('Skip tour'));
    expect(await walk()).toEqual(['Start here', 'Episodes', 'Help any time']);
  });

  it('has no ?, no welcome box and no tour when the admin turned the tour off', async () => {
    notWelcomed();
    noToursSeen();
    texts = { dashboard: { off: true } };
    await mount('host');
    expect(help()).toBeNull();
    expect(dialog()).toBeNull();
  });

  it('every page tour names its page', () => {
    expect(Object.values(TOURS).map((t) => t.page)).toEqual([
      'Dashboard',
      'Episode',
      'Soundcheck',
      'On air',
      'Recording',
      'Episode',
      'Episode',
      'Shows',
      'Playlists',
      'Playlist',
      'Playlist',
      'Playlist',
      'Timetable',
      'Playlist settings',
      'Track library',
      'Show',
      'New Show',
      'Book Slot',
      'Announcement',
      'Edit recording',
      'Studio',
      'Studio',
      'Profile',
      'Profile',
      'Password',
    ]);
  });
});
