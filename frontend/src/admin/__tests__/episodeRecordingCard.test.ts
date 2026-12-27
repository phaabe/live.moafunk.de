import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App } from 'vue';
import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import type { RecordingPartsState, ShowDetail } from '../api';
import { expectFlow } from '../flow/expectFlow';
import { stubImages } from './cropFakes';

vi.mock('cropperjs', () => import('./cropFakes'));

// The Recording tab (#1082, design option C): the rows File, SoundCloud and
// Instagram, one open at a time. File has two tabs, Show recording and Own file,
// with the picked file's waveform and Continue. The episode page around it is
// covered in hostEpisode.

/** The flow's example: Brunchtime #31 on So 25.10., edited, private on SoundCloud. */
const SHOW: Partial<ShowDetail> = {
  id: 42,
  date: '2026-10-25',
  title: 'Brunchtime #31',
  episode_status: 'finished',
  recording_source: 'show',
  latest_recording: {
    id: 1,
    version: 'v1',
    status: 'raw',
    duration_ms: 7200000,
    download_url: 'https://r2.example/v1.mp3',
  },
  recording_edit_status: 'done',
  recording_edited_at: '2026-10-25 13:00:00',
  recording_edited_seconds: 6460,
  edited_recording_url: 'https://r2.example/edited.mp3',
  recording_download_url: 'https://r2.example/edited-dl.mp3',
  recording_original_download_url: 'https://r2.example/v1-dl.mp3',
  soundcloud_url: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
  soundcloud_public: false,
  // 13:20 UTC is 14:20 in Berlin.
  soundcloud_uploaded_at: '2026-10-25 13:20:00',
  soundcloud_source: 'show',
  soundcloud_edited: true,
  soundcloud_current: true,
};
const EDIT = {
  start: 369.6,
  end: 6829.6,
  gainDb: 2.5,
  sections: [{ id: 'a', start: 1800, end: 2160, gainDb: 4 }],
};
const SNIPPETS = [
  { slot: 1, start: 2712, length: 30 },
  { slot: 2, start: 4296, length: 20 },
];
const READY = { state: 'ok', text: 'Recording ready · 2:00:00' } as const;
/** The track as SoundCloud has it: the preview. */
const TRACK = {
  title: 'Brunchtime #31 · 25.10.2026',
  description: 'Brunchtime with lena. Sunday tunes from the moafunk studio.',
  genre: 'House',
  tag_list: 'moafunk radio live',
  artwork_url: 'https://i1.sndcdn.com/artworks-555-t500x500.jpg' as string | null,
  link: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
  public: false,
  saved: true,
};

/** One recording without a break: its one part is all of it. 12:00 UTC is 13:00 in Berlin. */
const ONE_PART: RecordingPartsState = {
  parts: [
    { id: 'v1_00000', started_at: '2026-10-25T12:00:00.000Z', duration_ms: 7200000, covered: true },
  ],
  joined: [],
};
/** The flow's example: two restarts, and the show recording has only the last part. */
const THREE_PARTS: RecordingPartsState = {
  parts: [
    {
      id: 'v1_00000',
      started_at: '2026-10-25T13:00:05.000Z',
      duration_ms: 2212000,
      covered: false,
    },
    {
      id: 'v1_00222',
      started_at: '2026-10-25T13:38:09.000Z',
      duration_ms: 1920000,
      covered: false,
    },
    { id: 'v2_00000', started_at: '2026-10-25T14:10:14.000Z', duration_ms: 3000000, covered: true },
  ],
  joined: [],
};
const JOINED: RecordingPartsState['joined'][number] = {
  id: 7,
  created_at: '2026-10-25T17:20:00.000Z',
  duration_ms: 7132000,
  parts: 3,
  status: 'ready',
  error: null,
  picked: false,
};

let app: App | null = null;
let root: HTMLElement;
let router: Router;
let requests: { url: string; method: string; body: unknown }[];
let snippets: typeof SNIPPETS;
let trackError: boolean;
let track: typeof TRACK;
let parts: RecordingPartsState | null;

beforeEach(() => {
  requests = [];
  snippets = structuredClone(SNIPPETS);
  trackError = false;
  track = { ...TRACK };
  parts = structuredClone(ONE_PART);
  // jsdom has no media playback.
  vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      const method = options?.method ?? 'GET';
      const body =
        typeof options?.body === 'string'
          ? JSON.parse(options.body)
          : options?.body instanceof FormData
            ? Object.fromEntries(options.body)
            : undefined;
      requests.push({ url, method, body });
      if (url === '/api/shows/42/recording/edit')
        return Response.json({
          source: { url: 'https://r2.example/v1.mp3', duration: 7200 },
          file: 'show',
          filename: 'v1.mp3',
          edit: EDIT,
          snippets,
          status: 'done',
          error: null,
          edited_url: 'https://r2.example/edited.mp3',
          rendered_at: '2026-10-25 13:00:00',
        });
      if (url === '/api/shows/42/recording/peaks')
        return Response.json({ duration: 7200, per_second: 1, peaks: [0.4, 0.6, 0.5] });
      if (url === '/api/shows/42/recording/source' && method === 'PUT') return Response.json(body);
      if (url === '/api/shows/42/recording/parts')
        return parts ? Response.json(parts) : new Response('Database error', { status: 500 });
      if (url === '/api/shows/42/recording/parts/v1_00000/audio')
        return Response.json({ url: 'https://r2.example/part-1.m4a' });
      if (url === '/api/shows/42/recording/parts/join' && method === 'POST') {
        parts!.joined.unshift({ ...JOINED, duration_ms: null, status: 'joining' });
        return Response.json({ status: 'joining' }, { status: 202 });
      }
      if (url === '/api/shows/42/recording/parts/pick' && method === 'PUT') {
        const { id } = body as { id: number | null };
        if (id === null)
          return Response.json({ error: 'There is no such recording.' }, { status: 400 });
        parts!.joined.forEach((j) => (j.picked = j.id === id));
        parts!.parts.forEach((p) => (p.covered = true));
        return Response.json({ id });
      }
      if (url === '/api/shows/42/soundcloud/track') {
        if (trackError) return new Response('SoundCloud did not answer.', { status: 503 });
        if (method === 'PUT') {
          track = { ...track, ...(body as object), saved: true };
          return Response.json({ success: true });
        }
        return Response.json(track);
      }
      if (url === '/api/shows/42/soundcloud/artwork' && method === 'POST')
        return Response.json({
          success: true,
          artwork_url: 'https://i1.sndcdn.com/artworks-555-new-t500x500.jpg',
        });
      if (url === '/api/shows/42/recording/snippets' && method === 'PUT') {
        snippets = (body as { snippets: typeof SNIPPETS }).snippets;
        return Response.json({ edit: EDIT, snippets });
      }
      if (url === '/api/shows/42/soundcloud/upload' && method === 'POST')
        return Response.json({
          success: true,
          track_id: '556',
          track_url: 'https://soundcloud.com/radio-moafunk/brunchtime-31-2/s-Secret1',
        });
      // A private track has a secret link.
      if (url === '/api/shows/42/soundcloud/privacy' && method === 'POST')
        return Response.json({
          success: true,
          track_id: '556',
          track_url: `https://soundcloud.com/radio-moafunk/brunchtime-31-2${(body as { public: boolean }).public ? '' : '/s-Secret1'}`,
        });
      throw new Error(`Unexpected API request: ${method} ${url}`);
    })
  );
});

afterEach(() => {
  app?.unmount();
  app = null;
  root?.remove();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function mount(
  show: Partial<ShowDetail> = {},
  opts: {
    phase?: 'pre' | 'post';
    recording?: { state: 'ok' | 'processing' | 'failed'; text: string };
    onChanged?: () => void;
    onSocial?: () => void;
  } = {}
) {
  const { default: Card } = await import('../components/EpisodeRecordingCard.vue');
  router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { render: () => null } }],
  });
  root = document.createElement('div');
  document.body.appendChild(root);
  app = createApp({
    render: () =>
      h(Card, {
        show: { ...SHOW, ...show } as ShowDetail,
        phase: opts.phase ?? 'post',
        state: 'now',
        recording: opts.recording ?? READY,
        onChanged: opts.onChanged ?? (() => {}),
        onSocial: opts.onSocial ?? (() => {}),
      }),
  });
  app.use(router);
  app.mount(root);
  await nextTick();
}

const text = () => root.textContent?.replace(/\s+/g, ' ') ?? '';
const button = (name: string) =>
  [...root.querySelectorAll('button')].find(
    (b) => (b.getAttribute('aria-label') ?? b.textContent?.trim()) === name
  );
const openRow = async (row: string) => {
  [...root.querySelectorAll<HTMLButtonElement>('.rec-toggle')]
    .find((b) => b.querySelector('.rec-name')?.textContent?.trim() === row)!
    .click();
  await nextTick();
};
const openRows = () =>
  [...root.querySelectorAll('.rec-toggle[aria-expanded="true"] .rec-name')].map((n) =>
    n.textContent?.trim()
  );
const downloads = () =>
  Object.fromEntries(
    [...root.querySelectorAll('a[download]')].map((a) => [
      a.textContent?.trim(),
      a.getAttribute('href'),
    ])
  );
/** Edit recording: a small link in the player's header. */
const editLink = () =>
  [...root.querySelectorAll<HTMLAnchorElement>('.rp-head a')].find(
    (a) => a.textContent?.trim() === 'Edit recording'
  );
const playerReady = () => vi.waitFor(() => expect(button('Play')).toBeTruthy());
/** The File tabs: which one is open, and a click on one. */
const fileTab = () => root.querySelector('[role="tab"][aria-selected="true"]')?.textContent?.trim();
const openTab = async (name: string) => {
  [...root.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    .find((t) => t.textContent?.trim() === name)!
    .click();
  await nextTick();
};

describe('Recording tab · flow', () => {
  it('matches the flow after the show, private on SoundCloud', async () => {
    await mount();
    expect(openRows()).toEqual(['SoundCloud']);
    // The waveform is in the File row.
    expect(button('Play')).toBeUndefined();
    await vi.waitFor(() => expect(root.querySelector('.sc-fields dt')?.textContent).toBe('Title'));
    await expectFlow('episode-recording', root);
  });

  it('matches the flow with the File row open', async () => {
    await mount();
    await openRow('File');
    await playerReady();
    expect(openRows()).toEqual(['File']);
    expect(fileTab()).toBe('Show recording');
    await expectFlow('episode-recording-file', root);
  });

  it('matches the flow with Parts open and a joined recording', async () => {
    parts = { ...structuredClone(THREE_PARTS), joined: [JOINED] };
    await mount();
    await openRow('File');
    await playerReady();
    await vi.waitFor(() => expect(button('Join parts')).toBeTruthy());
    await expectFlow('episode-recording-parts', root);
  });

  it('matches the flow on the Own file tab before an own file is uploaded', async () => {
    await mount();
    await openRow('File');
    await openTab('Own file');
    expect(fileTab()).toBe('Own file');
    expect(text()).toContain('Drop an MP3 or WAV here');
    await expectFlow('episode-recording-own', root);
  });

  it('matches the flow in SoundCloud edit mode', async () => {
    await mount();
    await vi.waitFor(() => expect(root.querySelector('.sc-fields dt')?.textContent).toBe('Title'));
    button('Edit')!.click();
    await nextTick();
    await expectFlow('episode-recording-sc-edit', root);
  });

  it('matches the flow with the Instagram row open', async () => {
    await mount({ soundcloud_public: true });
    expect(openRows()).toEqual(['Instagram']);
    await vi.waitFor(() => expect(root.querySelectorAll('.sn-row')).toHaveLength(3));
    await expectFlow('episode-recording-instagram', root);
  });
});

describe('Recording tab · player', () => {
  it('shows the applied edit and plays the edited file', async () => {
    await mount();
    await openRow('File');
    await playerReady();
    // Rows show only their name; the player heading names only the file, no hint line.
    expect(
      [...root.querySelectorAll('.rec-toggle')].map((b) =>
        b.textContent?.replace(/\s+/g, ' ').trim()
      )
    ).toEqual(['File', 'SoundCloud', 'Instagram']);
    expect(root.querySelector('.rp-title')?.textContent).toBe('Show recording');
    expect(text()).not.toContain('Plays the');
    expect(root.querySelectorAll('.rp-mark.cut')).toHaveLength(2);
    expect(root.querySelectorAll('.rp-mark.section')).toHaveLength(1);
    // Snippets are not marks of the edit: they sit in the Instagram row.
    expect(root.querySelectorAll('.rp-mark.snippet')).toHaveLength(0);
    expect([...root.querySelectorAll('.rp-flag')].map((f) => f.textContent)).toEqual([
      'START',
      'END',
    ]);
    // The edited file starts at the edit's start.
    expect(root.querySelector('.rp-time')?.textContent).toBe('0:00:00 / 1:47:40');
    expect(downloads()).toEqual({
      Download: 'https://r2.example/edited-dl.mp3',
      'Download original': 'https://r2.example/v1-dl.mp3',
    });
  });

  it('plays the file as it is without an applied edit', async () => {
    await mount({
      recording_edit_status: null,
      edited_recording_url: null,
      recording_download_url: 'https://r2.example/v1-dl.mp3',
      recording_original_download_url: null,
      soundcloud_url: undefined,
    });
    await openRow('File');
    await playerReady();
    expect(root.querySelector('.rp-title')?.textContent).toBe('Show recording');
    expect(root.querySelectorAll('.rp-mark')).toHaveLength(0);
    expect(downloads()).toEqual({ Download: 'https://r2.example/v1-dl.mp3' });
  });

  it('says why there is no show recording and opens File on Own file', async () => {
    await mount(
      { latest_recording: undefined, recording_edit_status: null, soundcloud_url: undefined },
      { recording: { state: 'failed', text: 'No usable recording · Shorter than 1 minute' } }
    );
    expect(openRows()).toEqual(['File']);
    expect(fileTab()).toBe('Own file');
    // The reason stays in view above the drop field.
    expect(root.querySelector('.rec-why')?.textContent?.trim()).toBe(
      'No usable recording · Shorter than 1 minute.'
    );
    expect(button('Choose file')).toBeTruthy();
    expect(button('Continue')!.disabled).toBe(true);
    expect(button('Upload to SoundCloud')).toBeUndefined();

    // The Show recording tab says why; there is no file to pick.
    await openTab('Show recording');
    expect(text()).toContain(
      'No usable recording · Shorter than 1 minute. Upload your own file under Own file.'
    );
    expect(button('Play')).toBeUndefined();
    expect(requests.some((r) => r.url.endsWith('/recording/source'))).toBe(false);
  });

  it('waits while the recording processes', async () => {
    await mount(
      { latest_recording: undefined, recording_edit_status: null, soundcloud_url: undefined },
      { recording: { state: 'processing', text: 'Recording processing…' } }
    );
    // No file yet, so File opens and says why.
    expect(openRows()).toEqual(['File']);
    expect(fileTab()).toBe('Show recording');
    expect(text()).toContain('Processing the recording. The waveform shows up when it is ready.');
    expect(button('Continue')!.disabled).toBe(true);
  });
});

describe('Recording tab · File', () => {
  it('picks the own file with its tab', async () => {
    const changed = vi.fn();
    await mount(
      { recording_filename: 'set.mp3', recording_url: 'https://r2.example/set.mp3' },
      { onChanged: changed }
    );
    await openRow('File');
    expect(fileTab()).toBe('Show recording');
    await openTab('Own file');
    await vi.waitFor(() => expect(changed).toHaveBeenCalled());
    expect(requests.find((r) => r.url.endsWith('/recording/source'))).toEqual({
      url: '/api/shows/42/recording/source',
      method: 'PUT',
      body: { source: 'own' },
    });
  });

  it('edits and replaces the own file on its tab', async () => {
    await mount({
      recording_source: 'own',
      recording_filename: 'set.mp3',
      recording_url: 'https://r2.example/set.mp3',
    });
    await openRow('File');
    expect(fileTab()).toBe('Own file');
    await playerReady();
    expect(root.querySelector('.rp-title')?.textContent).toBe('Own file');
    expect(editLink()?.getAttribute('href')).toBe('/shows/42/edit-recording');
    const input = root.querySelector<HTMLInputElement>('input[type="file"]')!;
    const click = vi.spyOn(input, 'click').mockImplementation(() => {});
    button('Replace file')!.click();
    expect(click).toHaveBeenCalled();
    expect(button('Choose file')).toBeUndefined();
  });

  it('has a drop field on Own file without one, and picks nothing yet', async () => {
    await mount({});
    await openRow('File');
    await openTab('Own file');
    expect(requests.some((r) => r.url.endsWith('/recording/source'))).toBe(false);
    expect(button('Play')).toBeUndefined();
    expect(editLink()).toBeUndefined();
    expect(button('Continue')!.disabled).toBe(true);
    const input = root.querySelector<HTMLInputElement>('input[type="file"]')!;
    const click = vi.spyOn(input, 'click').mockImplementation(() => {});
    // Vue drops a bubbled click in the same millisecond its handler was added.
    await new Promise((r) => setTimeout(r, 5));
    button('Choose file')!.click();
    expect(click).toHaveBeenCalledTimes(1);
  });

  it('uploads a dropped MP3 or WAV, and refuses other files', async () => {
    const { showsApi } = await import('../api');
    const upload = vi.spyOn(showsApi, 'uploadRecording').mockResolvedValue(undefined as never);
    const uploaded = vi.fn();
    await mount({});
    app!.unmount();
    root.remove();
    const { default: Card } = await import('../components/EpisodeRecordingCard.vue');
    root = document.createElement('div');
    document.body.appendChild(root);
    app = createApp({
      render: () =>
        h(Card, {
          show: SHOW as ShowDetail,
          phase: 'post',
          state: 'now',
          recording: READY,
          onUploaded: uploaded,
        }),
    });
    app.use(router);
    app.mount(root);
    await nextTick();
    await openRow('File');
    await openTab('Own file');
    const field = root.querySelector('.rec-drop')!;
    const dropFile = async (name: string) => {
      const event = new Event('drop', { bubbles: true, cancelable: true });
      Object.defineProperty(event, 'dataTransfer', {
        value: { files: [new File(['x'], name)] },
      });
      field.dispatchEvent(event);
      await nextTick();
    };
    await dropFile('notes.txt');
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('Only MP3 or WAV files.');
    expect(upload).not.toHaveBeenCalled();
    await dropFile('set.WAV');
    await vi.waitFor(() => expect(uploaded).toHaveBeenCalled());
    expect(upload.mock.calls[0][0]).toBe(42);
    expect(upload.mock.calls[0][1].name).toBe('set.WAV');
  });

  it('opens SoundCloud with Continue', async () => {
    await mount();
    await openRow('File');
    await playerReady();
    button('Continue')!.click();
    await nextTick();
    expect(openRows()).toEqual(['SoundCloud']);
  });

  it('opens Edit recording for the picked file', async () => {
    await mount();
    await openRow('File');
    await playerReady();
    editLink()!.click();
    await vi.waitFor(() => expect(router.currentRoute.value.path).toBe('/shows/42/edit-recording'));
  });

  it('looks again while the edited file is made, and says when it failed', async () => {
    vi.useFakeTimers();
    const changed = vi.fn();
    await mount({ recording_edit_status: 'rendering' }, { onChanged: changed });
    vi.advanceTimersByTime(5000);
    expect(changed).toHaveBeenCalledTimes(1);
    vi.useRealTimers();
    app!.unmount();
    root.remove();
    await mount({ recording_edit_status: 'failed' });
    await openRow('File');
    expect(text()).toContain('Edit failed. Open Edit recording to try again.');
  });
});

describe('Recording tab · Parts', () => {
  const lines = () =>
    [...root.querySelectorAll('.part-pick, .part-gap')].map((l) =>
      l.textContent?.replace(/\s+/g, ' ').trim()
    );
  const loaded = () => vi.waitFor(() => expect(button('Parts')).toBeTruthy());
  const ticks = () => [...root.querySelectorAll<HTMLInputElement>('.part-pick input')];
  const files = () => [...root.querySelectorAll<HTMLInputElement>('.parts-files input')];

  it('stays closed when the recording has every part', async () => {
    await mount();
    await openRow('File');
    await loaded();
    expect(button('Parts')!.getAttribute('aria-expanded')).toBe('false');
    expect(lines()).toEqual([]);
    button('Parts')!.click();
    await nextTick();
    expect(lines()).toEqual(['Part 1 13:00:00–15:00:00 · 2:00:00']);
    expect(text()).not.toContain('The recording misses');
    expect(files()).toHaveLength(0);
  });

  it('opens File with the parts and gaps when the recording misses a part', async () => {
    parts = structuredClone(THREE_PARTS);
    await mount({ soundcloud_url: undefined });
    await vi.waitFor(() => expect(openRows()).toEqual(['File']));
    expect(text()).toContain('The recording misses 2 parts of the show.');
    expect(lines()).toEqual([
      'Part 1 14:00:05–14:36:57 · 36:52 · Not in the recording',
      'Gap 1:12',
      'Part 2 14:38:09–15:10:09 · 32:00 · Not in the recording',
      'Gap 0:05',
      'Part 3 15:10:14–16:00:14 · 50:00',
    ]);
  });

  it('shows the parts first when there is no usable recording', async () => {
    parts = structuredClone(THREE_PARTS);
    parts.parts.forEach((p) => (p.covered = false));
    await mount(
      { latest_recording: undefined, recording_edit_status: null, soundcloud_url: undefined },
      { recording: { state: 'failed', text: 'No usable recording · The join failed' } }
    );
    await loaded();
    expect(fileTab()).toBe('Show recording');
    expect(text()).toContain(
      'No usable recording · The join failed. Join the parts below, or upload your own file under Own file.'
    );
    expect(text()).toContain('No part of the show is in the recording.');
  });

  it('plays one part at a time', async () => {
    parts = structuredClone(THREE_PARTS);
    await mount();
    await openRow('File');
    await loaded();
    button('Play part 1')!.click();
    await nextTick();
    expect(text()).toContain('Loading part 1…');
    await vi.waitFor(() =>
      expect(root.querySelector('audio')?.getAttribute('src')).toBe('https://r2.example/part-1.m4a')
    );
    button('Close part 1')!.click();
    await nextTick();
    expect(root.querySelector('audio')).toBeNull();
  });

  it('joins the picked parts, waits, and picks the joined recording', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    const changed = vi.fn();
    parts = structuredClone(THREE_PARTS);
    await mount({ soundcloud_url: undefined }, { onChanged: changed });
    await loaded();
    ticks()[2].click();
    await nextTick();
    button('Join parts')!.click();
    await vi.waitFor(() => expect(text()).toContain('Joining the parts…'));
    expect(requests.find((r) => r.url.endsWith('/parts/join'))?.body).toEqual({
      parts: ['v1_00000', 'v1_00222'],
    });
    expect(button('Join parts')!.disabled).toBe(true);
    // Not a file to pick until it is ready.
    expect(files()).toHaveLength(0);

    parts.joined = [{ ...JOINED, parts: 2, duration_ms: 4132000 }];
    vi.advanceTimersByTime(5000);
    await vi.waitFor(() => expect(files()).toHaveLength(2));
    expect(root.querySelector('.parts-files')?.textContent).toContain(
      'Joined So 25.10. · 18:20 · 2 parts · 1:08:52'
    );
    // Nothing is picked by itself.
    expect(files().map((f) => f.checked)).toEqual([true, false]);
    expect(changed).not.toHaveBeenCalled();

    files()[1].click();
    await vi.waitFor(() => expect(changed).toHaveBeenCalledTimes(1));
    expect(requests.find((r) => r.url.endsWith('/parts/pick'))?.body).toEqual({ id: 7 });
    await vi.waitFor(() => expect(text()).not.toContain('Not in the recording'));
    // The row and the parts stay open.
    expect(openRows()).toEqual(['File']);
    expect(files().map((f) => f.checked)).toEqual([false, true]);

    // The server refuses: the choice goes back and the reason shows.
    files()[0].click();
    await vi.waitFor(() => expect(text()).toContain('There is no such recording.'));
    expect(files().map((f) => f.checked)).toEqual([false, true]);
  });

  it('says why a join failed and lets the host join again', async () => {
    parts = {
      ...structuredClone(THREE_PARTS),
      joined: [{ ...JOINED, status: 'failed', error: 'Join the parts again.' }],
    };
    await mount();
    await openRow('File');
    await loaded();
    expect(root.querySelector('.parts [role="alert"]')?.textContent).toBe('Join the parts again.');
    expect(button('Join parts')!.disabled).toBe(false);
    ticks().forEach((t) => t.click());
    await nextTick();
    expect(button('Join parts')!.disabled).toBe(true);
  });

  it('says when the parts could not be loaded, and never asks for them on air', async () => {
    parts = null;
    await mount();
    await openRow('File');
    await vi.waitFor(() => expect(text()).toContain('The parts could not be loaded.'));
    app!.unmount();
    root.remove();
    requests = [];
    await mount({ on_air: true, latest_recording: undefined }, { phase: 'pre' });
    expect(requests.some((r) => r.url.endsWith('/recording/parts'))).toBe(false);
  });
});

describe('Recording tab · SoundCloud', () => {
  /** The small meta line at the top left of the open SoundCloud row, without its buttons. */
  const meta = () => {
    const p = root.querySelector('.sc-meta')?.cloneNode(true) as HTMLElement | undefined;
    p?.querySelectorAll('button').forEach((b) => b.remove());
    return p?.textContent?.replace(/\s+/g, ' ').trim();
  };
  /** Read only: the values under their small headings. */
  const values = () =>
    Object.fromEntries(
      [...root.querySelectorAll('.sc-fields > div')].map((d) => [
        d.querySelector('dt')?.textContent?.trim(),
        d.querySelector('dd')?.textContent?.trim(),
      ])
    );
  const trackLink = () => root.querySelector('.sc-link')?.getAttribute('href');
  /** The picked side of the privacy switch. */
  const priv = () => root.querySelector('.sc-priv .on')?.textContent?.trim();
  const cover = () => root.querySelector('.sc-cover')?.getAttribute('src');
  /** The buttons at the bottom of the section. */
  const foot = () =>
    [...root.querySelectorAll('.rec-detail.sc > .rec-foot button')].map((b) =>
      b.textContent?.trim()
    );
  const field = (name: string) =>
    [...root.querySelectorAll('label')]
      .find((l) => l.querySelector('.label')?.textContent?.trim() === name)
      ?.querySelector<HTMLInputElement | HTMLTextAreaElement>('input, textarea');
  const type = async (name: string, value: string) => {
    const el = field(name)!;
    el.value = value;
    el.dispatchEvent(new Event('input'));
    await nextTick();
  };
  const loaded = () => vi.waitFor(() => expect(values().Title).toBe(track.title));
  const puts = () =>
    requests.filter((r) => r.method === 'PUT' && r.url.endsWith('/soundcloud/track'));
  const privacy = async (choice: 'Public' | 'Private') => {
    button('Edit')!.click();
    await nextTick();
    button(choice)!.click();
    await nextTick();
    button('Save')!.click();
  };

  it('shows the track read only: cover on top, details under small headings, the privacy', async () => {
    await mount({ cover_url: 'https://r2.example/cover.png' });
    expect(meta()).toBe('Uploaded So 25.10. · 14:20 · Show recording, edited (1:47:40)');
    expect(text()).toContain('Loading the track…');
    await loaded();
    expect(values()).toEqual({
      Title: TRACK.title,
      Genre: 'House',
      'Additional tags': '#moafunk #radio #live',
      Description: TRACK.description,
    });
    expect(trackLink()).toBe(SHOW.soundcloud_url);
    expect(text()).not.toContain('Older file');
    // The cover is SoundCloud's own, above the title.
    expect(cover()).toBe(TRACK.artwork_url);
    const art = root.querySelector('.sc-art')!;
    expect(art.compareDocumentPosition(root.querySelector('.sc-fields')!)).toBe(
      Node.DOCUMENT_POSITION_FOLLOWING
    );
    // Read only until Edit: the switch shows the privacy but cannot be clicked.
    expect(root.querySelector('.sc-col input, .sc-col textarea')).toBeNull();
    expect(button('Replace image')).toBeUndefined();
    expect(priv()).toBe('Private');
    expect(button('Public')!.disabled).toBe(true);
    expect(foot()).toEqual(['Continue']);
    expect(text()).toContain('Only people with the secret link can listen.');
  });

  it('reads empty values as None and quoted tags as one tag', async () => {
    track = { ...TRACK, genre: '', tag_list: 'moafunk "deep house"', description: '' };
    await mount();
    await loaded();
    expect(values()).toMatchObject({
      Genre: 'None',
      'Additional tags': '#moafunk #deep house',
      Description: 'None',
    });
  });

  it('opens a new track in edit mode until the first Save', async () => {
    track = { ...TRACK, saved: false };
    await mount();
    await vi.waitFor(() => expect(field('Title')?.value).toBe(TRACK.title));
    expect(field('Genre')!.value).toBe('House');
    expect(field('Additional tags')!.value).toBe('moafunk radio live');
    expect(field('Description')!.value).toBe(TRACK.description);
    expect(button('Private')!.getAttribute('aria-pressed')).toBe('true');
    // The first Save sends the details even without a change.
    button('Save')!.click();
    await vi.waitFor(() => expect(button('Edit')).toBeTruthy());
    expect(puts()).toHaveLength(1);
    expect(values().Title).toBe(TRACK.title);
    // Saved now: the next Save without a change sends nothing.
    button('Edit')!.click();
    await nextTick();
    button('Save')!.click();
    await vi.waitFor(() => expect(button('Edit')).toBeTruthy());
    expect(puts()).toHaveLength(1);
  });

  it('keeps the link when SoundCloud gives no preview, and edits only the privacy then', async () => {
    trackError = true;
    await mount({ cover_url: 'https://r2.example/cover.png' });
    await vi.waitFor(() => expect(text()).toContain('No preview right now.'));
    expect(root.querySelector('.sc-fields')).toBeNull();
    expect(priv()).toBe('Private');
    // Without SoundCloud's answer the cover is the episode image.
    expect(cover()).toBe('https://r2.example/cover.png');
    expect(trackLink()).toBe(SHOW.soundcloud_url);
    button('Edit')!.click();
    await nextTick();
    expect(field('Title')).toBeUndefined();
    expect(button('Public')).toBeTruthy();
  });

  it('changes the details on Save, and Cancel drops the changes', async () => {
    await mount();
    await loaded();
    button('Edit')!.click();
    await nextTick();
    expect(field('Title')!.value).toBe(TRACK.title);
    // Cancel and Save take the place of Continue at the bottom of the section.
    expect(foot()).toEqual(['Cancel', 'Save']);

    await type('Title', 'Something else');
    button('Cancel')!.click();
    await nextTick();
    expect(values().Title).toBe(TRACK.title);

    button('Edit')!.click();
    await nextTick();
    expect(field('Title')!.value).toBe(TRACK.title);
    await type('Title', '  ');
    expect(button('Save')!.disabled).toBe(true);
    await type('Title', ' Brunchtime #31 · with lena ');
    await type('Genre', ' Deep House ');
    await type('Additional tags', '#moafunk "#deep house" sunday ');
    await type('Description', 'New text.\nLine 2\n\n');
    button('Save')!.click();
    await vi.waitFor(() => expect(button('Edit')).toBeTruthy());
    expect(puts()).toEqual([
      {
        url: '/api/shows/42/soundcloud/track',
        method: 'PUT',
        body: {
          title: 'Brunchtime #31 · with lena',
          genre: 'Deep House',
          tag_list: 'moafunk "deep house" sunday',
          description: 'New text.\nLine 2',
        },
      },
    ]);
    expect(values()).toMatchObject({
      Title: 'Brunchtime #31 · with lena',
      Genre: 'Deep House',
      'Additional tags': '#moafunk #deep house #sunday',
      Description: 'New text.\nLine 2',
    });
    // The privacy did not change, so it was not sent.
    expect(requests.some((r) => r.url.endsWith('/soundcloud/privacy'))).toBe(false);

    // SoundCloud refuses: the error shows and edit mode stays.
    button('Edit')!.click();
    await nextTick();
    await type('Title', 'Refused');
    vi.mocked(fetch).mockImplementationOnce(
      async () => new Response('SoundCloud refused the change (422).', { status: 503 })
    );
    button('Save')!.click();
    await vi.waitFor(() => expect(root.querySelector('[role="alert"]')).toBeTruthy());
    expect(field('Title')!.value).toBe('Refused');
  });

  it('switches privacy only on Save, and stays in edit mode when it fails', async () => {
    const changed = vi.fn();
    await mount({}, { onChanged: changed });
    await loaded();
    button('Edit')!.click();
    await nextTick();
    button('Public')!.click();
    await nextTick();
    expect(button('Public')!.getAttribute('aria-pressed')).toBe('true');
    expect(text()).toContain('Everyone can listen.');
    // A click only picks.
    expect(requests.some((r) => r.url.endsWith('/soundcloud/privacy'))).toBe(false);
    button('Save')!.click();
    await vi.waitFor(() => expect(button('Edit')).toBeTruthy());
    expect(requests.filter((r) => r.url.endsWith('/soundcloud/privacy'))).toEqual([
      { url: '/api/shows/42/soundcloud/privacy', method: 'POST', body: { public: true } },
    ]);
    expect(priv()).toBe('Public');
    expect(changed).toHaveBeenCalled();
    // The details did not change, so they were not sent.
    expect(puts()).toHaveLength(0);

    // Save without a change only leaves edit mode.
    await loaded();
    button('Edit')!.click();
    await nextTick();
    button('Save')!.click();
    await vi.waitFor(() => expect(button('Edit')).toBeTruthy());
    expect(requests.filter((r) => r.url.endsWith('/soundcloud/privacy'))).toHaveLength(1);

    // SoundCloud refuses: the error shows and edit mode stays.
    vi.mocked(fetch).mockImplementationOnce(async () =>
      Response.json({ success: false, error: 'SoundCloud API error (500)' })
    );
    await privacy('Private');
    await vi.waitFor(() => expect(text()).toContain('SoundCloud API error (500)'));
    expect(button('Save')).toBeTruthy();
    // The track stays public.
    expect(text()).toContain('Public on SoundCloud');
  });

  it('replaces only the SoundCloud cover, on Save after the details', async () => {
    // jsdom has no object URLs; the preview needs one. A square picture skips the crop.
    URL.createObjectURL = () => 'blob:art';
    URL.revokeObjectURL = () => {};
    stubImages();
    await mount({ cover_url: 'https://r2.example/cover.png' });
    await loaded();
    button('Edit')!.click();
    await nextTick();
    const input = root.querySelector<HTMLInputElement>('input[aria-label="Track cover"]')!;
    const pick = (file: File) => {
      Object.defineProperty(input, 'files', { value: [file], configurable: true });
      input.dispatchEvent(new Event('change'));
    };
    pick(new File(['gif'], 'a.gif', { type: 'image/gif' }));
    await vi.waitFor(() => expect(text()).toContain('The cover must be a PNG or JPEG.'));

    // Cancel drops the picked cover.
    pick(new File(['jpg'], 'cover.jpg', { type: 'image/jpeg' }));
    await vi.waitFor(() => expect(cover()).toBe('blob:art'));
    button('Cancel')!.click();
    await nextTick();
    expect(cover()).toBe(TRACK.artwork_url);

    button('Edit')!.click();
    await nextTick();
    pick(new File(['jpg'], 'cover.jpg', { type: 'image/jpeg' }));
    await vi.waitFor(() => expect(cover()).toBe('blob:art'));
    await type('Title', 'New title');
    button('Public')!.click();
    await nextTick();
    button('Save')!.click();
    await vi.waitFor(() => expect(button('Edit')).toBeTruthy());
    // Details first, then the cover, then the privacy. The episode image stays.
    const changes = requests.filter((r) => r.method !== 'GET');
    expect(changes.map((r) => `${r.method} ${r.url}`)).toEqual([
      'PUT /api/shows/42/soundcloud/track',
      'POST /api/shows/42/soundcloud/artwork',
      'POST /api/shows/42/soundcloud/privacy',
    ]);
    expect((changes[1].body as { file: File }).file.name).toBe('cover.jpg');
    expect(cover()).toBe('https://i1.sndcdn.com/artworks-555-new-t500x500.jpg');
  });

  it('puts the older file and Re-upload into the meta line', async () => {
    const changed = vi.fn();
    await mount({ soundcloud_current: false }, { onChanged: changed });
    expect([...root.querySelectorAll('.sc-meta > span')].map((s) => s.textContent)).toEqual([
      'Uploaded So 25.10. · 14:20 · Show recording, edited',
      'Older file',
    ]);
    expect(text()).toContain('Re-upload makes a new private track and deletes the old one.');
    await loaded();
    button('Re-upload')!.click();
    await vi.waitFor(() => expect(changed).toHaveBeenCalled());
    expect(requests.filter((r) => r.url.endsWith('/soundcloud/upload'))).toHaveLength(1);
    expect(text()).not.toContain('Older file');
    expect(trackLink()).toBe('https://soundcloud.com/radio-moafunk/brunchtime-31-2/s-Secret1');

    // The link follows the privacy: plain once public, secret again once private.
    await privacy('Public');
    await vi.waitFor(() =>
      expect(trackLink()).toBe('https://soundcloud.com/radio-moafunk/brunchtime-31-2')
    );
    await privacy('Private');
    await vi.waitFor(() =>
      expect(trackLink()).toBe('https://soundcloud.com/radio-moafunk/brunchtime-31-2/s-Secret1')
    );
  });

  it('tells an older file by the time for tracks from before the file was stored', async () => {
    const legacy = { soundcloud_source: null, soundcloud_current: null, soundcloud_edited: false };
    await mount({ ...legacy, soundcloud_uploaded_at: '2026-10-25 12:00:00' });
    expect(text()).toContain('Older file');
    app!.unmount();
    root.remove();
    await mount({ ...legacy, soundcloud_uploaded_at: '2026-10-25 13:20:00' });
    expect(text()).not.toContain('Older file');
  });

  it('opens Instagram with Continue, once there is a track', async () => {
    await mount();
    button('Continue')!.click();
    await nextTick();
    expect(openRows()).toEqual(['Instagram']);
    app!.unmount();
    root.remove();
    await mount({ soundcloud_url: undefined, soundcloud_uploaded_at: undefined });
    expect(openRows()).toEqual(['SoundCloud']);
    expect(button('Continue')!.disabled).toBe(true);
    expect(root.querySelector('.sc-col')).toBeNull();
  });

  it('puts Upload to SoundCloud on the row before the first upload', async () => {
    await mount({ soundcloud_url: undefined, soundcloud_uploaded_at: undefined });
    expect(button('Upload to SoundCloud')).toBeTruthy();
  });
});

describe('Recording tab · Instagram', () => {
  it('opens Instagram once the track is public, and leads to the Instagram tab', async () => {
    const social = vi.fn();
    await mount({ soundcloud_public: true }, { onSocial: social });
    expect(openRows()).toEqual(['Instagram']);
    button('Go to Instagram')!.click();
    expect(social).toHaveBeenCalled();
  });

  it('starts with one unsaved snippet; its check button saves it and adds the next', async () => {
    snippets = [];
    await mount({ soundcloud_public: true });
    await vi.waitFor(() => expect(root.querySelectorAll('.sn-row')).toHaveLength(1));
    expect(text()).toContain(
      'Up to 3 snippets of 5–30 s. They go into the post as video slides after the image.'
    );
    expect(root.querySelector('.notice.info svg')).toBeTruthy();
    // Not placed yet: nothing to save.
    expect(button('Save snippet 1')!.disabled).toBe(true);
    expect(button('Remove snippet 1')).toBeUndefined();

    const first = root.querySelector<HTMLInputElement>('.sn-time')!;
    first.value = '0:10:00';
    first.dispatchEvent(new Event('input'));
    first.dispatchEvent(new Event('blur'));
    await nextTick();
    button('Snippet 1 1 second later')!.click();
    await nextTick();
    expect(first.value).toBe('0:10:01.0');
    // Placed, but kept on the page until the check button.
    expect(text()).not.toContain('Saving…');
    expect(requests.filter((r) => r.url === '/api/shows/42/recording/snippets')).toEqual([]);

    button('Save snippet 1')!.click();
    await nextTick();
    expect(root.querySelectorAll('.sn-row')).toHaveLength(2);
    expect(button('Remove snippet 1')).toBeTruthy();
    expect(button('Save snippet 2')!.disabled).toBe(true);
    expect(text()).toContain('Click the waveform to place snippet 2.');
    await vi.waitFor(() => expect(text()).toContain('Saved.'), { timeout: 2000 });
    expect(snippets).toEqual([{ slot: 1, start: 601, length: 30 }]);
  });

  it('shows no new row once 3 snippets are saved', async () => {
    snippets = [...SNIPPETS, { slot: 3, start: 600, length: 10 }];
    await mount({ soundcloud_public: true });
    await vi.waitFor(() => expect(root.querySelectorAll('.sn-row')).toHaveLength(3));
    expect(root.querySelectorAll('.sn-keep')).toHaveLength(0);
    button('Remove snippet 1')!.click();
    await nextTick();
    // The rest move up a slot; a new row comes back at the end.
    expect([...root.querySelectorAll<HTMLInputElement>('.sn-time')].map((i) => i.value)).toEqual([
      '1:11:36.0',
      '0:10:00.0',
      '',
    ]);
    expect(button('Save snippet 3')).toBeTruthy();
  });

  it('places, moves and removes snippets and saves each change', async () => {
    await mount({ soundcloud_public: true });
    await vi.waitFor(() => expect(root.querySelectorAll('.sn-row')).toHaveLength(3));
    const times = () =>
      [...root.querySelectorAll<HTMLInputElement>('.sn-time')].map((i) => i.value);
    expect(times()).toEqual(['0:45:12.0', '1:11:36.0', '']);
    expect(text()).toContain('Click the waveform to place snippet 3.');

    // Snippet 3 is new, so it is picked: a click on the whole set places it there.
    const map = root.querySelector('.sn-map')!;
    vi.spyOn(map, 'getBoundingClientRect').mockReturnValue({ left: 0, width: 1000 } as DOMRect);
    map.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: 500 }));
    await nextTick();
    expect(times()[2]).toBe('1:00:00.0');
    // The zoom shows 2 minutes around it; a click there places it to the second.
    expect(text()).toContain('Zoom · 0:59:15 – 1:01:15');
    const zoom = root.querySelector('.sn-zoom')!;
    vi.spyOn(zoom, 'getBoundingClientRect').mockReturnValue({ left: 0, width: 1200 } as DOMRect);
    zoom.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: 600 }));
    await nextTick();
    expect(times()[2]).toBe('1:00:15.0');
    expect(text()).not.toContain('Saving…');

    button('Snippet 2 1 second longer')!.click();
    button('Remove snippet 1')!.click();
    await nextTick();
    // Snippet 2 moves up to 1, the new one up to 2.
    expect(times()).toEqual(['1:11:36.0', '1:00:15.0']);
    button('Save snippet 2')!.click();
    await nextTick();
    expect(times()).toEqual(['1:11:36.0', '1:00:15.0', '']);
    expect(text()).toContain('Saving…');
    // One save for the row of clicks.
    await vi.waitFor(() => expect(text()).toContain('Saved.'), { timeout: 2000 });
    const saves = requests.filter((r) => r.url === '/api/shows/42/recording/snippets');
    expect(saves).toEqual([
      {
        url: '/api/shows/42/recording/snippets',
        method: 'PUT',
        body: {
          snippets: [
            { slot: 1, start: 4296, length: 21 },
            { slot: 2, start: 3615, length: 30 },
          ],
        },
      },
    ]);
  });

  it('types a snippet time and keeps the length within 5 to 30 s', async () => {
    await mount({ soundcloud_public: true });
    await vi.waitFor(() => expect(root.querySelectorAll('.sn-row')).toHaveLength(3));
    const first = root.querySelector<HTMLInputElement>('.sn-time')!;
    first.value = '0:50:00';
    first.dispatchEvent(new Event('input'));
    first.dispatchEvent(new Event('blur'));
    await nextTick();
    expect(first.value).toBe('0:50:00.0');
    first.value = 'nonsense';
    first.dispatchEvent(new Event('input'));
    first.dispatchEvent(new Event('blur'));
    await nextTick();
    expect(first.value).toBe('0:50:00.0');
    expect(button('Snippet 1 1 second longer')!.disabled).toBe(true);
    expect(button('Snippet 3 1 second later')!.disabled).toBe(true);
  });

  it('says snippets wait for the recording', async () => {
    await mount(
      { soundcloud_public: true, latest_recording: undefined },
      { recording: { state: 'processing', text: 'Recording processing' } }
    );
    await openRow('Instagram');
    expect(text()).toContain('Snippets can be placed once the recording is ready.');
    expect(root.querySelector('.sn')).toBeNull();
  });

  it('has no Edit recording link before the show', async () => {
    await mount(
      { latest_recording: undefined, soundcloud_url: undefined, recording_edit_status: null },
      { phase: 'pre' }
    );
    expect(editLink()).toBeUndefined();
  });
});
