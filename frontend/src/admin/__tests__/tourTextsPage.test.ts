import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, nextTick, type App } from 'vue';
import { createPinia } from 'pinia';
import TourTextsPage from '../pages/TourTextsPage.vue';
import { useTourStore } from '../stores/tour';
import { TOURS } from '../tour/tours';
import type { TourTexts } from '../api';

let app: App | undefined;
let root: HTMLDivElement;
let stored: TourTexts;
let puts: TourTexts[];
let failGet: boolean;

const ON_AIR = '[data-tour="on-air"]';

beforeEach(() => {
  stored = { dashboard: { steps: { intro: { title: 'Start here' } } } };
  puts = [];
  failGet = false;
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

  it('cannot save when the edits did not load, so it never wipes them', async () => {
    failGet = true;
    await mount();
    expect(root.querySelectorAll('details')).toHaveLength(0);
    expect(saveButton()).toBeUndefined();
  });
});
