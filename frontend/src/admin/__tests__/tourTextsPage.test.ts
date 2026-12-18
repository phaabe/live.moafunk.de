import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, nextTick, type App } from 'vue';
import { createPinia } from 'pinia';
import TourTextsPage from '../pages/TourTextsPage.vue';
import { useTourStore } from '../stores/tour';
import { TOURS, WELCOME } from '../tour/tours';
import type { TourTexts, WelcomeText } from '../api';

let app: App | undefined;
let root: HTMLDivElement;
let stored: TourTexts;
let puts: TourTexts[];
let welcome: WelcomeText;
let welcomePuts: WelcomeText[];
let failGet: boolean;
/** Tour keys an admin showed again (DELETE /api/settings/tours/seen/:key). */
let resets: string[];

const ON_AIR = '[data-tour="on-air"]';

beforeEach(() => {
  stored = { dashboard: { steps: { intro: { title: 'Start here' } } } };
  puts = [];
  welcome = { version: 1 };
  welcomePuts = [];
  failGet = false;
  resets = [];
  root = document.createElement('div');
  document.body.appendChild(root);
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      const method = options?.method ?? 'GET';
      if (url === '/api/settings/tours' && method === 'GET')
        return failGet ? Response.json({ error: 'down' }, { status: 500 }) : Response.json(stored);
      if (url === '/api/settings/tours' && method === 'PUT') {
        stored = JSON.parse(options!.body as string);
        puts.push(stored);
        return Response.json(stored);
      }
      if (url === '/api/settings/welcome' && method === 'GET') return Response.json(welcome);
      if (url === '/api/settings/welcome' && method === 'PUT') {
        welcome = JSON.parse(options!.body as string);
        welcomePuts.push(welcome);
        return Response.json(welcome);
      }
      const seen = url.match(/^\/api\/settings\/tours\/seen\/(.+)$/);
      if (seen && method === 'DELETE') {
        resets.push(decodeURIComponent(seen[1]));
        return Response.json({ reset: 3 });
      }
      throw new Error(`Unexpected API request: ${method} ${url}`);
    })
  );
});

afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
  vi.unstubAllGlobals();
});

async function settle() {
  for (let i = 0; i < 4; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
}

async function mount() {
  const pinia = createPinia();
  app = createApp(TourTextsPage).use(pinia);
  app.mount(root);
  await settle();
  return useTourStore(pinia);
}

const tour = (key: string) =>
  [...root.querySelectorAll('details')].find((d) => d.querySelector('code')?.textContent === key)!;
const field = (key: string, step: number, part: 'title' | 'text' | 'active') =>
  tour(key).querySelector<HTMLInputElement>(`[aria-label="Step ${step} ${part}"]`)!;
const start = (part: 'emoji' | 'title' | 'text') =>
  root.querySelector<HTMLInputElement>(`[aria-label="Start message ${part}"]`)!;
const again = () =>
  [...root.querySelectorAll('label')]
    .find((l) => l.textContent?.includes('Show again on next login'))!
    .querySelector('input')!;
const saveButton = () =>
  [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Save');

async function type(el: HTMLInputElement, value: string) {
  el.value = value;
  el.dispatchEvent(new Event('input'));
  await nextTick();
}
async function toggle(el: HTMLInputElement) {
  el.click();
  await nextTick();
}

describe('Help tours page', () => {
  it('lists every tour with its steps, the stored edits filled in', async () => {
    await mount();
    expect(root.querySelectorAll('details')).toHaveLength(Object.keys(TOURS).length);
    expect(field('dashboard', 1, 'title').value).toBe('Start here');
    expect(field('dashboard', 1, 'text').value).toBe(TOURS.dashboard.steps[0].text);
    expect(field('dashboard', 2, 'title').value).toBe('On air');
    expect(tour('dashboard').textContent).toContain('edited');
    expect(tour('shows').textContent).not.toContain('edited');
    expect(saveButton()!.disabled).toBe(true);
  });

  it('saves only what differs from the defaults, and the tours use it at once', async () => {
    const store = await mount();
    await type(field('dashboard', 2, 'text'), 'Who is live.');
    await toggle(field('dashboard', 4, 'active'));
    await toggle(tour('profile').querySelector<HTMLInputElement>('.tour-on input')!);
    expect(saveButton()!.disabled).toBe(false);

    saveButton()!.click();
    await settle();
    const saved = {
      dashboard: {
        steps: {
          intro: { title: 'Start here' },
          [ON_AIR]: { text: 'Who is live.' },
          '[data-tour="episodes"]': { off: true },
        },
      },
      profile: { off: true },
    };
    expect(puts).toEqual([saved]);
    expect(store.texts).toEqual(saved);
    expect(saveButton()!.disabled).toBe(true);
    expect(tour('profile').textContent).toContain('Off');
  });

  it('goes back to the default with Reset or an empty field', async () => {
    stored = {
      dashboard: { steps: { intro: { title: 'Start here' }, [ON_AIR]: { text: 'Old' } } },
    };
    await mount();
    tour('dashboard').querySelector<HTMLButtonElement>('.reset')!.click();
    await nextTick();
    await type(field('dashboard', 2, 'text'), '  ');

    saveButton()!.click();
    await settle();
    expect(puts).toEqual([{}]);
    expect(field('dashboard', 1, 'title').value).toBe('What this page is for');
    expect(field('dashboard', 2, 'text').value).toBe(TOURS.dashboard.steps[1].text);
  });

  it('edits the start message and shows it again on next login when asked', async () => {
    const store = await mount();
    expect(start('emoji').value).toBe(WELCOME.emoji);
    expect(start('title').value).toBe(WELCOME.title);
    expect(start('text').value).toBe(WELCOME.text);
    expect(saveButton()!.disabled).toBe(true);

    await type(start('emoji'), '📣');
    await type(start('text'), 'New studio from Monday.');
    await toggle(again());
    saveButton()!.click();
    await settle();

    const saved = { emoji: '📣', text: 'New studio from Monday.', version: 2 };
    expect(welcomePuts).toEqual([saved]);
    expect(puts).toEqual([]);
    expect(store.welcomeText).toEqual(saved);
    expect(again().checked).toBe(false);
    expect(saveButton()!.disabled).toBe(true);

    // A text change alone keeps the version: only users who did not see it get it.
    await type(start('title'), 'News, {name}!');
    saveButton()!.click();
    await settle();
    expect(welcomePuts[1]).toEqual({ ...saved, title: 'News, {name}!' });
  });

  it('shows a tour again to everyone, also to the admin; step tours have no button', async () => {
    const store = await mount();
    store.seen = ['show-detail:view', 'shows'];
    const showAgain = (key: string) =>
      [...tour(key).querySelectorAll('button')].find((b) =>
        b.textContent?.includes('Show again to everyone')
      );
    expect(showAgain('show-detail:soundcheck')).toBeUndefined();

    showAgain('show-detail:view')!.click();
    await settle();
    expect(resets).toEqual(['show-detail:view']);
    expect(store.seen).toEqual(['shows']);
    // Nothing to save: it is done at once.
    expect(saveButton()!.disabled).toBe(true);
  });

  it('cannot save when the edits did not load, so it never wipes them', async () => {
    failGet = true;
    await mount();
    expect(root.querySelectorAll('details')).toHaveLength(0);
    expect(saveButton()).toBeUndefined();
  });
});
