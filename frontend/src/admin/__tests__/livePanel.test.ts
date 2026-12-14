import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, ref, type App, type Component, type Ref } from 'vue';

// The live panel's parts (#1053) that the On Air page tests do not reach:
// folding on phones, the chat's "new" count, and the time helpers.

const chat = vi.hoisted(() => ({
  messages: null as null | Ref<
    { id: number; author: string; text: string; ts: number; host: boolean }[]
  >,
}));
vi.mock('@admin/composables', () => ({
  useLiveChat: () => ({
    messages: chat.messages,
    connected: ref(true),
    error: ref(null),
    send: vi.fn(() => true),
  }),
}));

import LivePanelCard from '../components/live-panel/LivePanelCard.vue';
import LiveChatCard from '../components/LiveChatCard.vue';
import { formatHms, formatLeft, slotWindow, waveColumns } from '../components/live-panel/onAir';

let app: App | null = null;
let root: HTMLElement;
let phone = false;

function mount(component: Component, props: Record<string, unknown> = {}) {
  root = document.createElement('div');
  document.body.appendChild(root);
  app = createApp({ render: () => h(component, props, { default: () => h('p', 'Body') }) });
  app.mount(root);
}

beforeEach(() => {
  phone = false;
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: phone && query.includes('max-width'),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }));
  chat.messages = ref([]);
});

afterEach(() => {
  app?.unmount();
  app = null;
  root?.remove();
  vi.unstubAllGlobals();
});

const body = () => root.querySelector('.panel-body') as HTMLElement;
const toggle = () => root.querySelector('.panel-toggle') as HTMLButtonElement | null;

describe('a panel card', () => {
  it('is always open on a wide screen, with no toggle', () => {
    mount(LivePanelCard, { title: 'Connection', icon: 'wifi', status: 'Stable', tone: 'ok' });
    expect(root.querySelector('h2')!.textContent).toBe('Connection');
    expect(root.querySelector('.panel-status')!.textContent).toBe('Stable');
    expect(toggle()).toBeNull();
    expect(body().style.display).toBe('');
  });

  it('folds on a phone; a tap on the title opens it', async () => {
    phone = true;
    mount(LivePanelCard, { title: 'Connection', icon: 'wifi' });
    expect(body().style.display).toBe('none');
    expect(toggle()!.getAttribute('aria-expanded')).toBe('false');
    toggle()!.click();
    await nextTick();
    expect(body().style.display).toBe('');
    expect(toggle()!.getAttribute('aria-expanded')).toBe('true');
  });

  it('starts open on a phone when asked, and a problem keeps it open', async () => {
    phone = true;
    mount(LivePanelCard, { title: 'Audio', icon: 'mic', phoneOpen: true });
    expect(body().style.display).toBe('');
    app!.unmount();
    root.remove();

    mount(LivePanelCard, { title: 'Audio', icon: 'mic', alert: true });
    expect(body().style.display).toBe('');
    expect(toggle()).toBeNull();
    expect(root.querySelector('section')!.classList).toContain('alert');
  });
});

describe('the live chat', () => {
  const message = (id: number) => ({
    id,
    author: 'tom',
    text: `Hi ${id}`,
    ts: 1_700_000_000,
    host: false,
  });
  const status = () => root.querySelector('.panel-status')!.textContent;

  it('names the bridge while connected', () => {
    mount(LiveChatCard, { active: true });
    expect(status()).toBe('Telegram');
    expect(root.querySelector('label')!.textContent).toBe('Reply as host');
    expect(root.querySelector('button[aria-label="Send"]')).not.toBeNull();
  });

  it('counts new messages while folded on a phone, not the history', async () => {
    phone = true;
    mount(LiveChatCard, { active: true });
    chat.messages!.value = [message(1), message(2), message(3)];
    await nextTick();
    expect(status()).toBe('Telegram');

    chat.messages!.value = [...chat.messages!.value, message(4), message(5)];
    await nextTick();
    expect(status()).toBe('2 new');

    toggle()!.click();
    await nextTick();
    expect(status()).toBe('Telegram');
    expect(root.querySelectorAll('li')).toHaveLength(5);
  });
});

describe('the show waveform columns', () => {
  const wave = {
    peak: [0.2, 0.8, 0.4, 0.6],
    loud: [0.25, 0.75, 0.5, 0.5],
    clip: [false, false, true, false],
  };

  it('fold values into columns: loudest peak, mean loudness, clipped if any clipped', () => {
    expect(waveColumns(wave, 2, 4)).toEqual([
      { peak: 0.8, loud: 0.5, clip: false },
      { peak: 0.6, loud: 0.5, clip: true },
    ]);
  });

  it('leave the rest of the first minute empty', () => {
    expect(waveColumns(wave, 4, 8).slice(2)).toEqual([null, null]);
  });

  it('repeat a value when there are more columns than values', () => {
    expect(waveColumns(wave, 8, 4).map((c) => c?.peak)).toEqual([
      0.2, 0.2, 0.8, 0.8, 0.4, 0.4, 0.6, 0.6,
    ]);
  });
});

describe('time helpers', () => {
  it('formats time on air and time left', () => {
    expect(formatHms(2530)).toBe('00:42:10');
    expect(formatHms(-5)).toBe('00:00:00');
    expect(formatLeft(4670)).toBe('1:17:50');
    expect(formatLeft(252)).toBe('4:12');
    expect(formatLeft(9)).toBe('0:09');
  });

  it('puts an end at or before the start on the next day', () => {
    const utc = (date: string, time: string) => new Date(`${date}T${time}:00Z`);
    expect(slotWindow({ date: '2026-11-15', start_time: '12:00', end_time: '14:00' }, utc)).toEqual(
      {
        start: new Date('2026-11-15T12:00:00Z'),
        end: new Date('2026-11-15T14:00:00Z'),
      }
    );
    expect(
      slotWindow({ date: '2026-11-15', start_time: '23:00', end_time: '01:00' }, utc).end
    ).toEqual(new Date('2026-11-16T01:00:00Z'));
    expect(slotWindow({ date: '2026-11-15' }, utc)).toEqual({ start: null, end: null });
    expect(slotWindow(undefined, utc)).toEqual({ start: null, end: null });
  });
});
