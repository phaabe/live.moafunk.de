import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App } from 'vue';
import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import type { ShowDetail } from '../api';
import type { SlotReading } from '../promotion';
import { expectFlow } from '../flow/expectFlow';

// The Recording tab (#1082, design option C): the rows File, SoundCloud and
// Instagram, one open at a time. File has two tabs, Show recording and Own file,
// with the picked file's waveform and Continue. The episode page around it is
// covered in hostEpisode.

/** The flow's example: Brunchtime #31 on So 25.10., edited, private on SoundCloud. */
const SHOW: Partial<ShowDetail> = {
  id: 42,
  date: '2026-10-25',
  title: 'Brunchtime #31',
  episode_status: 'wrapup_open',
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
  description: 'Lena plays house.\nInstagram: @lena',
  artwork_url: 'https://i1.sndcdn.com/artworks-555-t500x500.jpg',
  link: 'https://soundcloud.com/radio-moafunk/brunchtime-31',
  public: false,
};

let app: App | null = null;
let root: HTMLElement;
let router: Router;
let requests: { url: string; method: string; body: unknown }[];
let snippets: typeof SNIPPETS;
let trackError: boolean;

beforeEach(() => {
  requests = [];
  snippets = structuredClone(SNIPPETS);
  trackError = false;
  // jsdom has no media playback.
  vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      const method = options?.method ?? 'GET';
      const body = typeof options?.body === 'string' ? JSON.parse(options.body) : undefined;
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
      if (url === '/api/shows/42/soundcloud/track') {
        if (trackError) return new Response('SoundCloud did not answer.', { status: 503 });
        return Response.json(TRACK);
      }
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
    announcements?: SlotReading[];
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
        announcements: opts.announcements,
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
/** The one-line summary of a row: File, SoundCloud or Instagram. */
const summary = (row: string) =>
  [...root.querySelectorAll('.rec-toggle')]
    .find((b) => b.querySelector('.rec-name')?.textContent?.trim() === row)
    ?.querySelector('.rec-sum')
    ?.textContent?.replace(/\s+/g, ' ')
    .trim();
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

  it('matches the flow on the Own file tab before an own file is uploaded', async () => {
    await mount();
    await openRow('File');
    await openTab('Own file');
    expect(fileTab()).toBe('Own file');
    expect(text()).toContain('Drop an MP3 or WAV here');
    await expectFlow('episode-recording-own', root);
  });

  it('matches the flow with the Instagram row open', async () => {
    const scheduled: SlotReading = {
      slot: 'post',
      state: 'scheduled',
      scheduled_at: '2026-10-28T17:00:00Z',
      sent_at: null,
    };
    await mount({ soundcloud_public: true }, { announcements: [scheduled] });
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
    expect(root.querySelector('.rp-title')?.textContent).toBe('Show recording · edited · 1:47:40');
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
    expect(summary('File')).toBe('Show recording · 2:00:00');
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
    expect(summary('File')).toBe('No usable show recording · upload your own file');
    expect(summary('SoundCloud')).toBe('Needs a file first');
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
    expect(summary('SoundCloud')).toBe('After the recording is ready');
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

  it('names the own file, edits and replaces it on its tab', async () => {
    await mount({
      recording_source: 'own',
      recording_filename: 'set.mp3',
      recording_url: 'https://r2.example/set.mp3',
    });
    expect(summary('File')).toBe('Own file · set.mp3 · edited · 1:47:40');
    await openRow('File');
    expect(fileTab()).toBe('Own file');
    await playerReady();
    expect(root.querySelector('.rp-title')?.textContent).toBe(
      'Own file · set.mp3 · edited · 1:47:40'
    );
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
    expect(summary('File')).toBe('Show recording · making the edited file…');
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

describe('Recording tab · SoundCloud', () => {
  /** A status line of the open SoundCloud row, without its small buttons. */
  const status = (name: string) => {
    const row = [...root.querySelectorAll('.sc-status dl > div')].find(
      (d) => d.querySelector('dt')?.textContent?.trim() === name
    );
    const dd = row?.querySelector('dd')?.cloneNode(true) as HTMLElement | undefined;
    dd?.querySelectorAll('button').forEach((b) => b.remove());
    return dd?.textContent?.replace(/\s+/g, ' ').trim();
  };
  const privacy = async (choice: 'Public' | 'Private') => {
    button('Edit')!.click();
    await nextTick();
    button(choice)!.click();
    await nextTick();
    button('Save')!.click();
  };

  it('shows the status left and the track from SoundCloud right', async () => {
    await mount();
    expect(summary('SoundCloud')).toBe('Private · Show recording, edited · So 25.10. · 14:20');
    expect(status('File')).toBe('Show recording, edited (1:47:40)');
    expect(status('Uploaded')).toBe('So 25.10. · 14:20');
    expect(status('Privacy')).toBe('Private');
    expect(text()).not.toContain('older file');
    // Read only until Edit.
    expect(button('Public')).toBeUndefined();
    expect(text()).toContain('Only people with the secret link can listen.');

    await vi.waitFor(() =>
      expect(root.querySelector('.scp-title')?.textContent).toBe('Brunchtime #31 · 25.10.2026')
    );
    expect(root.querySelector('.scp-desc')?.textContent).toBe(TRACK.description);
    expect(root.querySelector('.scp img')?.getAttribute('src')).toBe(TRACK.artwork_url);
    expect(root.querySelector('.scp a')?.getAttribute('href')).toBe(SHOW.soundcloud_url);
  });

  it('keeps the link when SoundCloud gives no preview', async () => {
    trackError = true;
    await mount();
    await vi.waitFor(() => expect(text()).toContain('No preview right now.'));
    expect(root.querySelector('.scp img')).toBeNull();
    expect(root.querySelector('.scp a')?.getAttribute('href')).toBe(SHOW.soundcloud_url);
  });

  it('switches privacy only on Save, and stays in edit mode when it fails', async () => {
    const changed = vi.fn();
    await mount({}, { onChanged: changed });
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
    expect(status('Privacy')).toBe('Public');
    expect(changed).toHaveBeenCalled();

    // Save without a change only leaves edit mode.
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
    expect(summary('SoundCloud')).toMatch(/^Public/);
  });

  it('puts the older file and Re-upload next to Uploaded', async () => {
    const changed = vi.fn();
    await mount({ soundcloud_current: false }, { onChanged: changed });
    expect(summary('SoundCloud')).toBe(
      'Private · Show recording, edited · So 25.10. · 14:20 · older file'
    );
    expect(status('Uploaded')).toBe('So 25.10. · 14:20 Older file');
    expect(text()).toContain('Re-upload makes a new private track and deletes the old one.');
    button('Re-upload')!.click();
    await vi.waitFor(() => expect(changed).toHaveBeenCalled());
    expect(requests.filter((r) => r.url.endsWith('/soundcloud/upload'))).toHaveLength(1);
    expect(summary('SoundCloud')).toBe('Private');
    expect(root.querySelector('.scp a')?.getAttribute('href')).toBe(
      'https://soundcloud.com/radio-moafunk/brunchtime-31-2/s-Secret1'
    );

    // The link follows the privacy: plain once public, secret again once private.
    await privacy('Public');
    await vi.waitFor(() =>
      expect(root.querySelector('.scp a')?.getAttribute('href')).toBe(
        'https://soundcloud.com/radio-moafunk/brunchtime-31-2'
      )
    );
    await privacy('Private');
    await vi.waitFor(() =>
      expect(root.querySelector('.scp a')?.getAttribute('href')).toBe(
        'https://soundcloud.com/radio-moafunk/brunchtime-31-2/s-Secret1'
      )
    );
  });

  it('tells an older file by the time for tracks from before the file was stored', async () => {
    const legacy = { soundcloud_source: null, soundcloud_current: null, soundcloud_edited: false };
    await mount({ ...legacy, soundcloud_uploaded_at: '2026-10-25 12:00:00' });
    expect(text()).toContain('older file');
    app!.unmount();
    root.remove();
    await mount({ ...legacy, soundcloud_uploaded_at: '2026-10-25 13:20:00' });
    expect(text()).not.toContain('older file');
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
    expect(root.querySelector('.scp')).toBeNull();
  });

  it('puts Upload to SoundCloud on the row before the first upload', async () => {
    await mount({ soundcloud_url: undefined, soundcloud_uploaded_at: undefined });
    expect(summary('SoundCloud')).toBe('No track yet');
    expect(button('Upload to SoundCloud')).toBeTruthy();
  });
});

describe('Recording tab · Instagram', () => {
  it('opens Instagram once the track is public, and leads to Social media', async () => {
    const social = vi.fn();
    await mount({ soundcloud_public: true }, { onSocial: social });
    expect(openRows()).toEqual(['Instagram']);
    expect(summary('Instagram')).toBe('Post-announcement not set up');
    button('Go to Social media')!.click();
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

  it('names the post time once the track is public: going public schedules it', async () => {
    const post: SlotReading = {
      slot: 'post',
      state: 'waiting_soundcloud',
      scheduled_at: null,
      sent_at: null,
    };
    await mount({}, { announcements: [post] });
    expect(summary('Instagram')).toBe('Post-announcement waits for a public track');
    app!.unmount();
    root.remove();
    // 3 days after So 25.10., 17:00 UTC is 18:00 in Berlin.
    const scheduled = {
      ...post,
      state: 'scheduled',
      scheduled_at: '2026-10-28T17:00:00Z',
    } as const;
    await mount({ soundcloud_public: true }, { announcements: [scheduled] });
    expect(summary('Instagram')).toBe('Post-announcement: Scheduled · Mi 28.10. · 18:00');
  });

  it('says the post goes out after the show, before it', async () => {
    await mount(
      { latest_recording: undefined, soundcloud_url: undefined, recording_edit_status: null },
      { phase: 'pre' }
    );
    expect(summary('Instagram')).toBe('Goes out after the show, once the track is public');
    expect(summary('SoundCloud')).toBe('After the show');
    expect(summary('File')).toBe('Show recording · starts when you go live');
    expect(editLink()).toBeUndefined();
  });
});
