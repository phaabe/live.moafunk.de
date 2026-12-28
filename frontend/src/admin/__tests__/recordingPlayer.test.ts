import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, shallowRef, type App, type Component } from 'vue';
import { createMemoryHistory, createRouter } from 'vue-router';
import type { ShowDetail } from '../api';

// The episode page loads the episode again while the server works on it, and each
// answer signs the file addresses again. The player must not stop for that.

/** The episode as one answer of the server has it: `sig` signs its files. */
const show = (sig: number, more: Partial<ShowDetail> = {}) =>
  ({
    id: 42,
    date: '2026-10-25',
    title: 'Brunchtime #31',
    episode_status: 'finished',
    recording_source: 'own',
    recording_filename: 'set.mp3',
    recording_url: `https://r2.example/set.mp3?sig=${sig}`,
    ...more,
  }) as ShowDetail;
const edited = (sig: number) =>
  show(sig, {
    recording_edit_status: 'done',
    recording_edited_at: '2026-10-25 13:00:00',
    edited_recording_url: `https://r2.example/edited.mp3?sig=${sig}`,
  });

let app: App | null = null;
let root: HTMLElement;
let requests: string[];
/** jsdom has no playback: the elements that play now, and all that Play started. */
let running: Set<HTMLMediaElement>;
let started: HTMLMediaElement[];
let broken: boolean;

beforeEach(() => {
  requests = [];
  running = new Set();
  started = [];
  broken = false;
  const media = HTMLMediaElement.prototype;
  vi.spyOn(media, 'paused', 'get').mockImplementation(function (this: HTMLMediaElement) {
    return !running.has(this);
  });
  vi.spyOn(media, 'pause').mockImplementation(function (this: HTMLMediaElement) {
    running.delete(this);
  });
  vi.spyOn(media, 'play').mockImplementation(async function (this: HTMLMediaElement) {
    if (broken) throw new DOMException('No supported source', 'NotSupportedError');
    running.add(this);
    started.push(this);
  });
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string) => {
      requests.push(url);
      if (url === '/api/shows/42/recording/edit')
        return Response.json({ edit: { start: 12, end: 7000, gainDb: 0, sections: [] } });
      if (url.startsWith('/api/shows/42/recording/peaks'))
        return Response.json({ duration: 7200, per_second: 1, peaks: [0.4, 0.6, 0.5] });
      if (url === '/api/shows/42/recording/parts')
        return Response.json({ parts: [], picked: false, join: null });
      throw new Error(`Unexpected API request: ${url}`);
    })
  );
});

afterEach(() => {
  app?.unmount();
  app = null;
  root?.remove();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const button = (name: string) => root.querySelector<HTMLButtonElement>(`[aria-label="${name}"]`);
const settle = async () => {
  await new Promise((resolve) => setTimeout(resolve));
  await nextTick();
};
const click = async (name: string) => {
  button(name)!.click();
  await settle();
};

/** Mounts a page part with the player. Returns how the page loads the episode again. */
async function mount(part: Component, first: ShowDetail) {
  const now = shallowRef(first);
  root = document.createElement('div');
  document.body.appendChild(root);
  app = createApp({
    render: () =>
      h(part, {
        show: now.value,
        phase: 'post',
        state: 'now',
        recording: { state: 'ok', text: 'Recording ready' },
        announcements: [],
      }),
  });
  app.use(
    createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/:p(.*)*', component: { render: () => null } }],
    })
  );
  app.mount(root);
  await settle();
  if (!button('Play')) {
    [...root.querySelectorAll<HTMLButtonElement>('.rec-toggle')]
      .find((b) => b.textContent?.trim() === 'File')
      ?.click();
  }
  await vi.waitFor(() => expect(button('Play')?.disabled).toBe(false));
  return async (next: ShowDetail) => {
    now.value = next;
    await settle();
  };
}

const card = async () => (await import('../components/EpisodeRecordingCard.vue')).default;
const listen = async () => (await import('../components/episode/EpisodeListen.vue')).default;

describe.each([
  ['Recording card', card],
  ['listen page', listen],
])('Recording player · %s', (_, part) => {
  it('goes on when the page loads the episode again', async () => {
    const reload = await mount(await part(), show(1));
    await click('Play');
    await reload(show(2));
    await reload(show(3));
    expect(button('Pause')).toBeTruthy();
    expect(started.map((a) => a.src)).toEqual(['https://r2.example/set.mp3?sig=1']);
    expect(running.size).toBe(1);
  });

  it('goes on with the edited file and does not load the edit again', async () => {
    const reload = await mount(await part(), edited(1));
    await click('Play');
    await reload(edited(2));
    expect(button('Pause')).toBeTruthy();
    expect(started.map((a) => a.src)).toEqual(['https://r2.example/edited.mp3?sig=1']);
    expect(running.size).toBe(1);
    expect(requests.filter((url) => url.endsWith('/recording/edit'))).toHaveLength(1);
  });
});

describe('Recording player', () => {
  it('goes on from the pause with the new address', async () => {
    const reload = await mount(await card(), show(1));
    await click('Play');
    started[0].currentTime = 90;
    // The playhead follows the sound once per frame.
    await vi.waitFor(() => expect(root.querySelector('.rp-time')?.textContent).toMatch(/^0:01:30/));
    await click('Pause');
    await reload(show(2));
    await click('Play');
    expect(started[1].src).toBe('https://r2.example/set.mp3?sig=2');
    expect(started[1].currentTime).toBe(90);
  });

  it('stops when the edited file replaces the original', async () => {
    const reload = await mount(await card(), show(1));
    await click('Play');
    await reload(edited(2));
    expect(running.size).toBe(0);
    await click('Play');
    expect(started[1].src).toBe('https://r2.example/edited.mp3?sig=2');
    expect(started[1].currentTime).toBe(0);
  });

  it('says when the recording cannot be played, and Play tries again', async () => {
    await mount(await card(), show(1));
    broken = true;
    await click('Play');
    const message = () => root.querySelector('.rp-error')?.textContent;
    expect(message()).toBe('The recording could not be played. Reload the page and try again.');
    broken = false;
    await click('Play');
    expect(message()).toBeUndefined();
    expect(button('Pause')).toBeTruthy();
  });

  it('says when the sound breaks off', async () => {
    await mount(await card(), show(1));
    await click('Play');
    started[0].dispatchEvent(new Event('error'));
    await nextTick();
    expect(button('Play')).toBeTruthy();
    expect(root.querySelector('.rp-error')).toBeTruthy();
  });
});
