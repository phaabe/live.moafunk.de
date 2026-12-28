// Local stand-in for the backend and the relay, to open the Studio soundcheck
// without the stream stack. See docs/stream-rework/studio-soundcheck-local.md.
//
//   node scripts/studio-mock.mjs          (in frontend/, port 8000)
//
// - /api/*: one host, always signed in, with one live episode at air time.
// - /ws/stream: counts the audio chunks the browser sends and reports them in
//   each pong, like the backend.
// - /test.mp3: the test broadcast as MP3 (through ffmpeg), like the relay.
// - /mock/mode/<mode>: ok | no-chunks | no-return | no-cors. It also ends the
//   show and signs in the host again, so each test starts off air.
// - /mock/role/<role>: sign in as host or admin.
// - /mock/viewer/<id>: sign in as user 1 (the episode's host) or another host.
// - PUT /api/shows/1/studio-log: what the Studio and the live panel saved;
//   GET /api/shows/1 returns it, like the backend.
// - /mock/live: how many LIVE broadcasts are open, and the audio chunks each got.
// - MOCK_RECORDING=<mp3>: episode 1 has that file as its recording, for the
//   Edit recording page (/admin/#/shows/1/edit-recording): edit, snippets, peaks
//   (ffmpeg) and /mock/recording.mp3 with CORS and Range, like R2. Apply only pretends.
// - MOCK_EPISODE=after (with MOCK_RECORDING, best a 30 min file): episode 1
//   ended yesterday, its recording edited and private on SoundCloud, for the
//   Recording tab (/admin/#/shows/1). Picking the file, Private / Public and
//   the SoundCloud preview (cover at /mock/cover.svg) work.
// - MOCK_PARTS=1 (with MOCK_EPISODE=after): the show had two breaks, so it has
//   three recordings, each with its own edit. Use this recording takes 8 s.
// - Profiles (#1117): /admin/#/profile (the host's own, kept in memory; a
//   photo upload is served at /mock/photo) and /admin/#/profile/jonas.
// - MOCK_EPISODE=soon: episode 1 is in 5 days at 19:00, for the Social media
// - MOCK_WELCOME=1: the host has not done the one-time welcome form yet
//   (/admin/#/welcome, flow rev 104). The email for a new password is kept in memory.
//   tiles and Book a time (#1091). Announcements live in memory: set up, book
//   a time (pre: 7 days before, post: 14 days after; every third day is full)
//   and cancel work.
import { createReadStream, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { WebSocketServer } from 'ws';

const PORT = Number(process.env.PORT ?? 8000);
const MODES = ['ok', 'no-chunks', 'no-return', 'no-cors'];
/** What ffmpeg says about a WebM stream that ends inside a block. */
const TAIL_CUT = /File ended prematurely|Error parsing Opus packet header/;
let mode = 'ok';

const HOST_ID = 1;
const JONAS_PHOTO = 'data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyIDIiPjxjaXJjbGUgY3g9IjEiIGN5PSIxIiByPSIxIiBmaWxsPSIjZjQ3MmI2Ii8+PC9zdmc+';
const user = {
  id: HOST_ID,
  username: 'local-host',
  role: 'host',
  has_show: true,
  welcome_pending: !!process.env.MOCK_WELCOME,
};
/** The confirmed email; a new one is confirmed at once here (no mail). */
let email = null;
/** Three Dashboard rows, `sign` -1 in the past (newest first) or 1 upcoming (soonest first). */
function dashboardEpisodes(sign) {
  const day = (n) => new Date(Date.now() + sign * n * 86_400_000).toISOString().slice(0, 10);
  const hosts = {
    Brunchtime: [user.username, 'robi', 'richard', 'anton', 'cara'],
    'Work Life Balance': ['antonhost'],
    'Most Silent Steppers': ['fynn', 'malte'],
  };
  return [
    [11, 3, '14:00', '22:00', 'Brunchtime', 'live', null],
    [12, 16, '10:00', '12:00', 'Work Life Balance', 'live', 'private'],
    [13, 26, '21:30', '23:59', 'Most Silent Steppers', 'prerecorded', 'public'],
  ].map(([id, n, start, end, show, mode, soundcloud]) => ({
    id,
    title: `${show} #${id}`,
    date: day(n),
    start_time: start,
    end_time: end,
    show_name: show,
    series_slug: show.toLowerCase().replace(/\s+/g, '-'),
    host_username: hosts[show][0],
    hosts: hosts[show],
    mode,
    mode_label: mode === 'live' ? 'Live' : 'Pre-recorded',
    ...(sign < 0 && { status: 'finished', status_label: 'Finished', soundcloud }),
  }));
}
/** Moafunkbot switches on the admin Config page. */
const botSwitches = { enabled: true, live_chat: true, onair_message: true };
/** Admin edits of the help tours (PUT /api/settings/tours replaces them). */
let tourTexts = {};
/** Admin edit of the start message (PUT /api/settings/welcome replaces it). */
let welcomeText = {};
/** The mock user's seen help tours (POST /api/tours/seen adds to them). */
let toursSeen = [];
/** What the host's browser saved for the episode. */
let studioLog = {};

// Like the backend: the show is on air while a LIVE broadcast is open, and
// for 10 minutes after one dropped without "stop".
const GRACE_MS = 600_000;
const live = new Set();
let droppedAt = -Infinity;
const onAir = () => live.size > 0 || Date.now() - droppedAt < GRACE_MS;

function endShow() {
  const open = [...live];
  studioLog = {};
  live.clear();
  droppedAt = -Infinity;
  for (const ws of open) ws.terminate();
}

/** One live episode that started a minute ago, Berlin time. */
/** The next `n` Berlin dates from today, "YYYY-MM-DD". */
function berlinDays(n) {
  const day = (ms) =>
    new Intl.DateTimeFormat('sv-SE', { timeZone: 'Europe/Berlin' }).format(new Date(ms));
  return Array.from({ length: n }, (_, i) => day(Date.now() + i * 86_400_000));
}

/** A show that started 30 min ago and runs 2 h, open to take over. */
function idleShow() {
  const at = (minutes) =>
    new Date(Date.now() + minutes * 60_000).toLocaleString('sv-SE', { timeZone: 'Europe/Berlin' });
  const [start, end] = [at(-30), at(90)];
  return {
    date: start.slice(0, 10),
    start_time: start.slice(11, 16),
    end_time: end.slice(11, 16),
    name: 'Idle Show',
    take_over: true,
  };
}

/** The Show's Instagram handles (PUT /api/series/brunchtime/instagram). */
let showHandles = ['brunchtime', 'local.host'];

function show() {
  const berlin = (date) =>
    new Intl.DateTimeFormat('sv-SE', {
      timeZone: 'Europe/Berlin',
      dateStyle: 'short',
      timeStyle: 'short',
    })
      .format(date)
      .split(' ');
  const [date, start] = berlin(new Date(Date.now() - 60_000));
  // Ends at 23:59, so it never runs over midnight.
  return {
    id: 1,
    title: 'Brunchtime',
    date,
    start_time: start,
    end_time: '23:59',
    show_type: 'external',
    stream_mode: 'live',
    status: 'scheduled',
    artists: [],
    on_air: onAir(),
    // The host's own episode, so /shows/1 opens its episode page with the Studio tab.
    host_user_id: HOST_ID,
    created_by: HOST_ID,
    host_username: 'local-host',
    // Like the backend: an admin or the episode's host runs it (#1047).
    can_edit: user.role === 'admin' || user.id === HOST_ID,
    can_manage: user.role === 'admin' || user.id === HOST_ID,
    episode_status: 'upcoming',
    // Its Show: the Social media card edits the Show's Instagram handles.
    series_slug: 'brunchtime',
    series_name: 'Brunchtime',
    series_instagram_handles: showHandles,
    studio_log: studioLog,
    listener_samples: [],
    ...(AFTER ? after(berlin(new Date(Date.now() - 86_400_000))[0]) : {}),
    ...(SOON
      ? { date: berlin(new Date(Date.now() + 5 * 86_400_000))[0], start_time: '19:00', end_time: '21:00' }
      : {}),
  };
}

// ---- Social media (#1091): announcements in memory ----
const SOON = process.env.MOCK_EPISODE === 'soon';
let announcements = [];
/** The on-air Telegram message (#1056); null: none yet. */
let telegramOnAir = null;

/** 12:00 and 18:00 Berlin (UTC+1 in winter, rough) in the slot's window; every third day full. */
function feedTimes(slot) {
  const { date, start_time } = show();
  const start = new Date(`${date}T${start_time}:00+01:00`);
  const out = [];
  for (let d = -8; d <= 15; d++) {
    const day = new Date(start.getTime() + d * 86_400_000).toISOString().slice(0, 10);
    for (const hh of ['11', '17']) {
      const at = new Date(`${day}T${hh}:00:00Z`);
      const before = at < start && at > new Date(start.getTime() - 7 * 86_400_000);
      const after = at > start && at <= new Date(start.getTime() + 14 * 86_400_000);
      if (at <= new Date() || !(slot === 'pre' ? before : after)) continue;
      const full = Math.abs(d) % 3 === 1;
      out.push({ scheduled_at: at.toISOString().replace('.000', ''), free: !full, reason: full ? 'Full' : null });
    }
  }
  const pick = out.filter((t) => t.free)[slot === 'pre' ? 2 : 3] ?? out.find((t) => t.free);
  if (pick) pick.default = true;
  return out;
}

function announcement(slot, fields) {
  const old = announcements.find((a) => a.slot === slot) ?? {};
  const row = {
    id: { pre: 1, onair: 2, post: 3 }[slot], show_id: 1, slot, channel: 'instagram',
    state: 'draft', scheduled_at: null, requested_at: null, headline: '', caption: '',
    image_source: 'cover', image_key: null, layout: 'band', collaborator: true,
    extra_collaborators: [], user_tags: [], sent_at: null, permalink: null, error: null,
    send_now: false, updated_at: new Date().toISOString(), ...old, ...fields,
  };
  announcements = [...announcements.filter((a) => a.slot !== slot), row];
  return row;
}

/** The same episode the day after: recording edited, private on SoundCloud (#1082). */
function after(date) {
  const url = `http://localhost:${PORT}/mock/recording.mp3`;
  const edit = recording.edit;
  const done = recording.status === 'done' && edit;
  return {
    date,
    start_time: '12:00',
    end_time: '14:00',
    on_air: false,
    episode_status: 'finished',
    latest_recording: { id: 1, version: 'v1', status: 'raw', duration_ms: 1_800_000, download_url: url },
    recording_source: recordingSource,
    recording_edit_status: recording.status,
    recording_edited_at: `${date} 13:00:00`,
    recording_edited_seconds: done ? edit.end - edit.start : null,
    edited_recording_url: done ? url : null,
    recording_download_url: url,
    recording_original_download_url: done ? url : null,
    // The episode image, right in the open SoundCloud row.
    cover_url: `http://localhost:${PORT}/mock/cover.svg`,
    ...soundcloud,
  };
}

const calendar = {
  feed_url: `http://localhost:${PORT}/api/calendar/feed/local-token.ics`,
  ask_after_booking: true,
};
const routes = {
  'POST /api/auth/login': () => ({ user }),
  'GET /api/auth/me': () => user,
  'GET /api/auth/recovery': () => ({ enabled: true, eligible: true, email }),
  'POST /api/auth/welcome/done': () => {
    user.welcome_pending = false;
    return { success: true };
  },
  'GET /api/settings/notifications': () => botSwitches,
  'GET /api/settings/services': () => ({ soundcloud: true, instagram: true }),
  'GET /api/settings/tours': () => tourTexts,
  'GET /api/settings/welcome': () => welcomeText,
  'GET /api/tours/seen': () => toursSeen,
  // Add to calendar (flow rev 112–115): the private feed link and the after-Book question.
  'GET /api/calendar': () => calendar,
  'POST /api/calendar/reset': () => {
    calendar.feed_url = `http://localhost:${PORT}/api/calendar/feed/${Date.now().toString(36)}.ics`;
    return calendar;
  },
  'GET /api/my-show': () =>
    user.id === HOST_ID ? { assigned: true, shows: [show()] } : { assigned: false, shows: [] },
  'GET /api/shows/1/announcements/status': () => announcements.filter((a) => a.state !== 'draft'),
  'GET /api/shows/1': () => show(),
  'GET /api/shows/1/announcements': () => announcements,
  'GET /api/shows/1/announcements/meta': () => ({
    paused: false,
    needs_approval: false,
    post_now: true,
    services: { soundcloud: true, instagram: true },
    telegram: true,
  }),
  'GET /api/shows/1/telegram/onair': () => telegramOnAir,
  'DELETE /api/shows/1/telegram/onair': () =>
    (telegramOnAir = telegramOnAir && { ...telegramOnAir, state: 'cancelled' }),
  // Book Slot (#1118): /shows/brunchtime/book (Sundays 12:00–14:00) and
  // /shows/night/book (no fixed rhythm). Tomorrow 21:00–23:00 is taken.
  'GET /api/series/brunchtime': () => ({
    id: 1,
    slug: 'brunchtime',
    name: 'Brunchtime',
    cover_url: null,
    rhythm: { repeat_rule: 'weekly', weekday: 7, start_time: '12:00', end_time: '14:00' },
    rhythm_line: 'Sundays · 12:00–14:00',
    instagram_handles: showHandles,
    hosts: [{ user_id: HOST_ID, username: 'local-host', role: 'owner' }],
    can_edit: true,
    episodes: [],
  }),
  // New Show and the Show form: the body is not read, every save is Brunchtime.
  'POST /api/series': () => routes['GET /api/series/brunchtime'](),
  'PUT /api/series/brunchtime': () => routes['GET /api/series/brunchtime'](),
  'DELETE /api/series/brunchtime': () => null,
  // Add host: jonas has a photo (a pink circle), mira the initial. jonas and
  // local-host are online (the Dashboard's green dot).
  'GET /api/hosts': () =>
    [
      { id: 7, username: 'jonas', photo_srcset: `${JONAS_PHOTO} 160w`, online: true },
      { id: HOST_ID, username: 'local-host', online: true },
      { id: 9, username: 'mira' },
      ...['anna', 'dj-kurt', 'nicola', 'paula', 'sam', 'tomek'].map((username, i) => ({ id: 20 + i, username })),
    ].sort((a, b) => a.username.localeCompare(b.username)),
  'POST /api/series/brunchtime/hosts': () => routes['GET /api/series/brunchtime']().hosts,
  // Instagram on the Social media card: local-host and jonas have profile handles.
  'GET /api/instagram-handles': () => [
    { handle: 'jonas.dj', username: 'jonas' },
    { handle: 'jonas.edits', username: 'jonas' },
    { handle: 'local.host', username: 'local-host' },
    { handle: 'mira.sounds', username: 'mira' },
    { handle: 'brunchtime', show: 'Brunchtime' },
    { handle: 'nightshift.radio', show: 'Night Shift' },
  ],
  'GET /api/series/brunchtime/slots': () => ({
    slots: berlinDays(14)
      .filter((d) => new Date(`${d}T12:00:00Z`).getUTCDay() === 0)
      .map((date) => ({ date, start_time: '12:00', end_time: '14:00' })),
  }),
  // Book Slot's proposals as the flow writes them: the next Sundays, the second
  // one moved off a taken 12:00, and one "Often on air" time.
  'GET /api/series/brunchtime/proposals': () => {
    const sundays = berlinDays(22).filter((d) => new Date(`${d}T12:00:00Z`).getUTCDay() === 0);
    return {
      proposals: [
        { date: berlinDays(3)[2], start_time: '19:00', end_time: '21:00', tag: 'Often on air', picked: false },
        { date: sundays[0], start_time: '12:00', end_time: '14:00', tag: 'Rhythm', picked: true },
        { date: sundays[1], start_time: '15:00', end_time: '17:00', tag: '12:00 taken', picked: false },
        { date: sundays[2], start_time: '12:00', end_time: '14:00', tag: 'Rhythm', picked: false },
      ].sort((x, y) => x.date.localeCompare(y.date)),
    };
  },
  // No rhythm and no history: no proposals, only Now and More days.
  'GET /api/series/night/proposals': () => ({ proposals: [] }),
  'GET /api/series/night': () => ({
    id: 2,
    slug: 'night',
    name: 'Night Shift',
    cover_url: null,
    rhythm: null,
    rhythm_line: null,
    can_edit: true,
    episodes: [],
  }),
  'GET /api/booked-times': () => ({
    times: [
      { date: berlinDays(2)[1], start_time: '21:00', end_time: '23:00', name: 'Night Shift' },
      {
        date: berlinDays(22).filter((d) => new Date(`${d}T12:00:00Z`).getUTCDay() === 0)[1],
        start_time: '12:00',
        end_time: '14:00',
        name: 'Morning Mix',
      },
      // MOCK_IDLE_SHOW=1: booked 30 min ago, never on air, so Book Slot may book over it.
      ...(process.env.MOCK_IDLE_SHOW ? [idleShow()] : []),
    ],
  }),
  'POST /api/series/brunchtime/episodes': () => ({ id: 1 }),
  'POST /api/series/night/episodes': () => ({ id: 1 }),
  'GET /api/stream/status': () => ({ active: false }),
  'GET /api/stream/metrics': () => ({ online: true, total_listeners: 0, mounts: [] }),
  'GET /api/recording/status': () => ({ is_recording: false }),
  // Dashboard Episodes card: Brunchtime is the host's, the others are read-only.
  'GET /api/past-episodes': () => ({ episodes: dashboardEpisodes(-1) }),
  'GET /api/upcoming-episodes': () => ({ episodes: dashboardEpisodes(1) }),
  'GET /api/series-overview': () => ({
    series: [
      {
        id: 1,
        slug: 'brunchtime',
        name: 'Brunchtime',
        cover_url: `http://localhost:${PORT}/mock/cover.svg`,
        host_username: user.username,
        hosts: [user.username, 'robi', 'richard', 'anton', 'cara'],
        finished_episodes: 21,
      },
    ],
  }),
};

/** Browsers listening to /test.mp3. */
const listeners = new Set();

// ---- Edit recording (#883) ----
const RECORDING = process.env.MOCK_RECORDING ?? null;
const recording = { edit: null, snippets: [], status: 'none', peaks: null, reading: false };
const AFTER = !!RECORDING && process.env.MOCK_EPISODE === 'after';
let recordingSource = 'show';
// A new track: the Recording tab opens it in edit mode until the first Save.
const scTrack = {
  title: 'Brunchtime #1 · Show recording',
  description: 'Lena plays house and disco for a slow Sunday.\n\nInstagram: @lena\nMixcloud: mixcloud.com/lena',
  genre: '',
  tag_list: 'moafunk radio live',
  saved: false,
};
// A cover the host put on the SoundCloud track (Replace image), served at /mock/artwork.
let scArtwork = null;
const soundcloud = {
  soundcloud_url: 'https://soundcloud.com/radio-moafunk/brunchtime-1',
  soundcloud_public: false,
  soundcloud_uploaded_at: null,
  soundcloud_source: 'show',
  soundcloud_edited: true,
  soundcloud_current: true,
};
if (AFTER) {
  // An applied edit of a 30 min file: cut, one louder part; two snippets.
  recording.edit = {
    start: 60,
    end: 1740,
    gainDb: 2,
    sections: [{ id: 'a', start: 450, end: 540, gainDb: 4 }],
  };
  recording.snippets = [
    { slot: 1, start: 720, length: 30 },
    { slot: 2, start: 1080, length: 20 },
  ];
  recording.status = 'done';
  soundcloud.soundcloud_uploaded_at = new Date(Date.now() - 82_800_000)
    .toISOString()
    .replace('T', ' ')
    .slice(0, 19);
}

// The recordings of a show with two breaks: slices of MOCK_RECORDING. They all
// play the whole file.
const partsState = { parts: [], picked: false, join: null };
if (AFTER && process.env.MOCK_PARTS) {
  const start = Date.now() - 86_400_000;
  const part = (id, from, to) => ({
    id,
    from,
    to,
    started_at: new Date(start + from * 1000).toISOString(),
    duration_ms: (to - from) * 1000,
    covered: false,
    edit: null,
    edited_seconds: null,
    edit_status: null,
    edit_error: null,
  });
  partsState.parts = [
    part('v1_00000', 0, 560),
    part('v2_00000', 644, 1700),
    part('v3_00000', 1714, 1743),
  ];
  partsState.parts[1].covered = true;
}

/** `/api/shows/1/recording/…` of a show with several recordings; false: not one of them. */
function recordingParts(req, res, url) {
  const send = (status, body) =>
    res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body));
  const name = url.pathname.slice('/api/shows/1/recording/'.length);
  if (name === 'parts') return (send(200, partsState), true);
  if (/^parts\/\w+\/audio$/.test(name)) {
    const file = `http://localhost:${PORT}/mock/recording.mp3`;
    return (send(200, { url: file, download_url: file }), true);
  }
  if (name === 'parts/use') {
    readJson(req, ({ parts }) => {
      partsState.join = { status: 'joining', error: null };
      setTimeout(() => {
        partsState.join = { status: 'ready', error: null };
        partsState.picked = true;
        for (const p of partsState.parts) p.covered = parts.includes(p.id);
      }, 8000);
      send(202, { status: 'joining' });
    });
    return true;
  }
  const part = partsState.parts.find((p) => p.id === url.searchParams.get('part'));
  if (!part) return false;
  const seconds = part.to - part.from;
  const state = () => ({
    ...editState(),
    source: { url: `http://localhost:${PORT}/mock/recording.mp3`, duration: seconds },
    file: 'show',
    recording: partsState.parts.indexOf(part) + 1,
    edit: part.edit,
    snippets: [],
    status: part.edit_status ?? 'none',
  });
  if (name === 'peaks') {
    if (!recording.peaks && !recording.reading) readPeaks();
    const peaks = recording.peaks?.peaks.slice(part.from * 20, part.to * 20);
    send(peaks ? 200 : 202, peaks ? { duration: seconds, per_second: 20, peaks } : { status: 'processing' });
  } else if (name === 'edit' && req.method === 'PUT') {
    readJson(req, (edit) => {
      part.draft = edit;
      send(200, { ...state(), edit });
    });
  } else if (name === 'edit/apply') {
    part.edit_status = 'rendering';
    setTimeout(() => {
      part.edit = part.draft;
      part.edited_seconds = part.edit.end - part.edit.start;
      part.edit_status = 'done';
    }, 8000);
    send(202, { status: 'rendering' });
  } else send(200, state());
  return true;
}

/** Peaks like the backend: 8 kHz mono, loudest sample per 1/20 s, 0..1. */
function readPeaks() {
  recording.reading = true;
  const ffmpeg = spawn('ffmpeg', ['-v', 'error', '-i', RECORDING, '-ac', '1', '-ar', '8000', '-f', 's16le', '-']);
  const peaks = [];
  let rest = Buffer.alloc(0);
  let samples = 0;
  ffmpeg.stdout.on('data', (chunk) => {
    const data = Buffer.concat([rest, chunk]);
    const whole = data.length - (data.length % 800);
    for (let i = 0; i < whole; i += 800) {
      let max = 0;
      for (let k = i; k < i + 800; k += 2) max = Math.max(max, Math.abs(data.readInt16LE(k)));
      peaks.push(Math.round((max / 32768) * 100) / 100);
    }
    samples += whole / 2;
    rest = data.subarray(whole);
  });
  ffmpeg.on('close', () => {
    recording.peaks = { duration: samples / 8000, per_second: 20, peaks };
    recording.reading = false;
    console.log(`recording peaks: ${peaks.length}`);
  });
}

function readJson(req, done) {
  let body = '';
  req.on('data', (chunk) => (body += chunk));
  req.on('end', () => done(JSON.parse(body || '{}')));
}

function editState() {
  if (!RECORDING)
    return { source: null, edit: null, snippets: [], status: 'none', error: null, edited_url: null, rendered_at: null };
  return {
    source: { url: `http://localhost:${PORT}/mock/recording.mp3`, duration: recording.peaks?.duration ?? null },
    edit: recording.edit,
    snippets: recording.snippets,
    status: recording.status,
    error: null,
    edited_url: null,
    rendered_at: null,
  };
}

/** The recording with CORS and Range, so the editor can seek and use Web Audio. */
function serveRecording(req, res) {
  const size = statSync(RECORDING).size;
  const headers = {
    'content-type': 'audio/mpeg',
    'accept-ranges': 'bytes',
    'access-control-allow-origin': '*',
  };
  const m = /bytes=(\d*)-(\d*)/.exec(req.headers.range ?? '');
  if (!m) {
    res.writeHead(200, { ...headers, 'content-length': size });
    createReadStream(RECORDING).pipe(res);
    return;
  }
  const start = m[1] ? Number(m[1]) : 0;
  const end = m[2] ? Math.min(Number(m[2]), size - 1) : size - 1;
  res.writeHead(206, {
    ...headers,
    'content-range': `bytes ${start}-${end}/${size}`,
    'content-length': end - start + 1,
  });
  createReadStream(RECORDING, { start, end }).pipe(res);
}

// ---- Profiles (#1117) ----
const ADDRESS = 'https://';
const platform = (key, name, group, prefix, suffix = '', at = false, hint = 'yourhandle') => ({
  key, name, group, prefix, suffix, at, hint,
});
const PLATFORMS = [
  platform('instagram', 'Instagram', 'common', 'instagram.com/', '', true),
  platform('soundcloud', 'SoundCloud', 'common', 'soundcloud.com/'),
  platform('mixcloud', 'Mixcloud', 'common', 'mixcloud.com/'),
  platform('bandcamp', 'Bandcamp', 'common', '', '.bandcamp.com'),
  platform('ra', 'Resident Advisor', 'music', 'ra.co/dj/'),
  platform('spotify', 'Spotify', 'music', 'open.spotify.com/artist/', '', false, 'artist ID'),
  platform('applemusic', 'Apple Music', 'music', ADDRESS, '', false, 'music.apple.com/…'),
  platform('beatport', 'Beatport', 'music', ADDRESS, '', false, 'beatport.com/artist/…'),
  platform('discogs', 'Discogs', 'music', ADDRESS, '', false, 'discogs.com/artist/…'),
  platform('youtube', 'YouTube', 'social', 'youtube.com/@', '', true),
  platform('tiktok', 'TikTok', 'social', 'tiktok.com/@', '', true),
  platform('facebook', 'Facebook', 'social', 'facebook.com/'),
  platform('x', 'X (Twitter)', 'social', 'x.com/', '', true),
  platform('threads', 'Threads', 'social', 'threads.net/@', '', true),
  platform('bluesky', 'Bluesky', 'social', 'bsky.app/profile/', '', false, 'you.bsky.social'),
  platform('mastodon', 'Mastodon', 'social', ADDRESS, '', false, 'mastodon.social/@you'),
  platform('twitch', 'Twitch', 'social', 'twitch.tv/'),
  platform('linktree', 'Linktree', 'other', 'linktr.ee/'),
  platform('website', 'Website', 'other', ADDRESS, '', false, 'yourwebsite.com'),
  platform('custom', 'Custom', 'other', ADDRESS, '', false, 'yourlink.com'),
];
/** Like the backend, without its checks: the link and the text the profile shows. */
function profileLink({ platform: key, value, label }) {
  const p = PLATFORMS.find((x) => x.key === key);
  const address = p.prefix === ADDRESS;
  const v = address && !value.includes('://') ? `${ADDRESS}${value}` : value.replace(/^@/, '');
  const url = address ? v : `${ADDRESS}${p.prefix}${v}${p.suffix}`;
  const text = address ? v.replace(/^https?:\/\//, '').replace(/\/$/, '') : p.at ? `@${v}` : `${p.prefix}${v}${p.suffix}`;
  return { platform: key, name: key === 'custom' ? label : p.name, label: key === 'custom' ? label : null, value: v, url, text };
}
const ownProfile = {
  username: user.username,
  display_name: null,
  about: null,
  aka: null,
  tagline: null,
  tags: [],
  crew: null,
  city: null,
  since: '2025-03-02 10:00:00',
  online: true,
  photo_url: null,
  photo_srcset: null,
  shows: [{ slug: 'brunchtime', name: 'Brunchtime' }],
  links: [],
};
const profileOut = () => ({ ...ownProfile, name: ownProfile.display_name ?? ownProfile.username, role: user.role });
const JONAS = {
  username: 'jonas',
  display_name: null,
  name: 'jonas',
  role: 'host',
  about: 'Club records after dark, every Tuesday from 20:00.',
  aka: null,
  tagline: null,
  tags: [],
  crew: null,
  city: null,
  since: '2025-11-04 10:00:00',
  online: false,
  photo_url: null,
  photo_srcset: null,
  shows: [{ slug: 'night-shift', name: 'Night Shift' }],
  links: [
    profileLink({ platform: 'instagram', value: 'nightshift.jonas' }),
    profileLink({ platform: 'mixcloud', value: 'nightshift' }),
  ],
};
let photo = null;

/** The first file part of a multipart body. */
function multipartFile(body, contentType) {
  const boundary = Buffer.from(`--${/boundary=(.+)$/.exec(contentType)[1]}`);
  const start = body.indexOf('\r\n\r\n', body.indexOf(boundary)) + 4;
  return body.subarray(start, body.indexOf(boundary, start) - 2);
}

function profileRoute(req, res, path) {
  const send = (value, status = 200) =>
    res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(value));
  if (path === '/api/profile' && req.method === 'GET') return send({ profile: profileOut(), platforms: PLATFORMS });
  if (path === '/api/profile' && req.method === 'PUT') {
    readJson(req, (body) => {
      ownProfile.display_name = body.display_name.trim() || null;
      ownProfile.about = body.about.trim() || null;
      for (const key of ['aka', 'tagline', 'crew', 'city']) ownProfile[key] = body[key]?.trim() || null;
      // Same as the backend: split at commas, trim, drop empties and case-blind duplicates.
      const seen = new Set();
      ownProfile.tags = (body.tags ?? [])
        .flatMap((t) => t.split(','))
        .map((t) => t.trim())
        .filter((t) => t && !seen.has(t.toLowerCase()) && seen.add(t.toLowerCase()));
      ownProfile.links = body.links.filter((l) => l.value.trim()).map(profileLink);
      send(profileOut());
    });
    return true;
  }
  if (path === '/api/profile/photo' && req.method === 'POST') {
    const chunks = [];
    req.on('data', (chunk) => chunks.push(chunk));
    req.on('end', () => {
      photo = multipartFile(Buffer.concat(chunks), req.headers['content-type']);
      // Vite proxies only /api, so the page loads the photo from the mock itself.
      ownProfile.photo_url = `http://localhost:${PORT}/mock/photo?${Date.now()}`;
      ownProfile.photo_srcset = `${ownProfile.photo_url} 640w`;
      user.photo_srcset = ownProfile.photo_srcset;
      send(profileOut());
    });
    return true;
  }
  if (path === '/api/profile/photo' && req.method === 'DELETE') {
    photo = null;
    ownProfile.photo_url = null;
    ownProfile.photo_srcset = null;
    user.photo_srcset = null;
    return send(profileOut());
  }
  if (path === '/mock/photo' && photo) return res.writeHead(200).end(photo);
  // Welcome form step 1 and Edit profile: no mail here, so the email counts as confirmed.
  if (['/api/auth/welcome/email', '/api/auth/recovery-email'].includes(path) && req.method === 'POST') {
    readJson(req, (body) => {
      email = body.email.trim().toLowerCase();
      send({ success: true });
    });
    return true;
  }
  if (path === '/api/profiles/jonas') return send(JONAS);
  if (path.startsWith('/api/profiles/')) return send({ error: 'No profile' }, 404);
  return false;
}

const server = createServer((req, res) => {
  const path = req.url.split('?')[0];
  if (path.startsWith('/mock/mode/')) {
    const wanted = path.slice('/mock/mode/'.length);
    if (MODES.includes(wanted)) mode = wanted;
    endShow();
    user.role = 'host';
    user.id = HOST_ID;
    console.log(`mode: ${mode}`);
    res.writeHead(200, { 'content-type': 'text/plain' }).end(`mode: ${mode}\n`);
    return;
  }
  if (path.startsWith('/mock/role/')) {
    const wanted = path.slice('/mock/role/'.length);
    if (wanted === 'host' || wanted === 'admin') user.role = wanted;
    res.writeHead(200, { 'content-type': 'text/plain' }).end(`role: ${user.role}\n`);
    return;
  }
  if (path.startsWith('/mock/viewer/')) {
    user.id = Number(path.slice('/mock/viewer/'.length)) || HOST_ID;
    res.writeHead(200, { 'content-type': 'text/plain' }).end(`viewer: ${user.id}\n`);
    return;
  }
  if (req.method === 'PUT' && path === '/api/shows/1/studio-log') {
    let body = '';
    req.on('data', (chunk) => (body += chunk));
    req.on('end', () => {
      Object.assign(studioLog, JSON.parse(body));
      res.writeHead(204).end();
    });
    return;
  }
  if (RECORDING && path === '/mock/recording.mp3') {
    serveRecording(req, res);
    return;
  }
  if (path === '/api/shows/1/recording/parts' && !partsState.parts.length) {
    // One recording without a break: it is the show recording.
    const part = { id: 'v1_00000', started_at: new Date(Date.now() - 86_400_000).toISOString() };
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(
      JSON.stringify({ parts: [{ ...part, duration_ms: 1_800_000, covered: true }], picked: false, join: null })
    );
    return;
  }
  if (path.startsWith('/api/shows/1/recording/') && partsState.parts.length) {
    if (recordingParts(req, res, new URL(req.url, 'http://localhost'))) return;
  }
  if (path === '/api/shows/1/recording/peaks') {
    if (!RECORDING) return res.writeHead(404).end('{"error":"no recording"}');
    if (!recording.peaks && !recording.reading) readPeaks();
    res.writeHead(recording.peaks ? 200 : 202, { 'content-type': 'application/json' });
    res.end(JSON.stringify(recording.peaks ?? { status: 'processing' }));
    return;
  }
  if (path === '/api/shows/1/recording/edit' && req.method === 'PUT') {
    let body = '';
    req.on('data', (chunk) => (body += chunk));
    req.on('end', () => {
      recording.edit = JSON.parse(body);
      recording.status = 'draft';
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(editState()));
    });
    return;
  }
  if (path === '/api/shows/1/recording/snippets' && req.method === 'PUT') {
    readJson(req, (body) => {
      recording.snippets = [...body.snippets].sort((a, b) => a.slot - b.slot);
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(editState()));
    });
    return;
  }
  if (path === '/api/shows/1/recording/edit/apply' && req.method === 'POST') {
    recording.status = 'rendering';
    setTimeout(() => (recording.status = 'done'), 5000);
    res.writeHead(202, { 'content-type': 'application/json' }).end('{"status":"rendering"}');
    return;
  }
  if (path === '/api/shows/1/recording/edit') {
    res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(editState()));
    return;
  }
  if (req.method === 'PUT' && path === '/api/settings/tours') {
    readJson(req, (body) => {
      tourTexts = body;
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(body));
    });
    return;
  }
  if (req.method === 'POST' && path === '/api/tours/seen') {
    readJson(req, (keys) => {
      toursSeen = [...new Set([...toursSeen, ...keys])];
      res.writeHead(204).end();
    });
    return;
  }
  if (req.method === 'DELETE' && path.startsWith('/api/settings/tours/seen/')) {
    const key = decodeURIComponent(path.slice('/api/settings/tours/seen/'.length));
    const reset = toursSeen.includes(key) ? 1 : 0;
    toursSeen = toursSeen.filter((k) => k !== key);
    res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ reset }));
    return;
  }
  if (req.method === 'PUT' && path === '/api/settings/welcome') {
    readJson(req, (body) => {
      welcomeText = body;
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(body));
    });
    return;
  }
  if (AFTER && req.method === 'PUT' && path === '/api/shows/1/recording/source') {
    readJson(req, (body) => {
      recordingSource = body.source;
      soundcloud.soundcloud_current = body.source === soundcloud.soundcloud_source;
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(body));
    });
    return;
  }
  // Edit mode of the SoundCloud row saves title, genre, tags and description with PUT.
  if (AFTER && req.method === 'PUT' && path === '/api/shows/1/soundcloud/track') {
    readJson(req, (body) => {
      Object.assign(scTrack, body, { saved: true });
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ success: true }));
    });
    return;
  }
  if (AFTER && req.method === 'POST' && path === '/api/shows/1/soundcloud/artwork') {
    const chunks = [];
    req.on('data', (chunk) => chunks.push(chunk));
    req.on('end', () => {
      scArtwork = multipartFile(Buffer.concat(chunks), req.headers['content-type']);
      res
        .writeHead(200, { 'content-type': 'application/json' })
        .end(JSON.stringify({ success: true, artwork_url: `http://localhost:${PORT}/mock/artwork?${Date.now()}` }));
    });
    return;
  }
  if (path === '/mock/artwork' && scArtwork) return res.writeHead(200).end(scArtwork);
  if (AFTER && path === '/api/shows/1/soundcloud/track') {
    return res.writeHead(200, { 'content-type': 'application/json' }).end(
      JSON.stringify({
        ...scTrack,
        artwork_url: scArtwork
          ? `http://localhost:${PORT}/mock/artwork`
          : `http://localhost:${PORT}/mock/cover.svg`,
        link: soundcloud.soundcloud_url,
        public: soundcloud.soundcloud_public,
      })
    );
  }
  if (path === '/mock/cover.svg') {
    return res
      .writeHead(200, { 'content-type': 'image/svg+xml' })
      .end(
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#fbbf24"/><circle cx="5" cy="5" r="3" fill="#111"/></svg>'
      );
  }
  if (AFTER && req.method === 'POST' && path === '/api/shows/1/soundcloud/privacy') {
    readJson(req, (body) => {
      soundcloud.soundcloud_public = !!body.public;
      res
        .writeHead(200, { 'content-type': 'application/json' })
        .end(JSON.stringify({ success: true, track_url: soundcloud.soundcloud_url }));
    });
    return;
  }
  if (path === '/api/shows/1/announcements/slots') {
    const slot = new URL(req.url, 'http://x').searchParams.get('slot');
    res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(feedTimes(slot)));
    return;
  }
  if (path === '/api/series/brunchtime/instagram' && req.method === 'PUT') {
    readJson(req, (body) => {
      showHandles = body.handles.map((h) => h.replace(/^@/, '').trim().toLowerCase());
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(showHandles));
    });
    return;
  }
  const booked = path.match(/^\/api\/shows\/1\/announcements\/(pre|post)\/time$/);
  if (booked && req.method === 'PUT') {
    readJson(req, (body) => {
      const old = announcements.find((a) => a.slot === booked[1]);
      const state = !old || ['draft', 'cancelled'].includes(old.state) ? 'draft'
        : old.state === 'waiting_soundcloud' ? 'scheduled' : old.state;
      const row = announcement(booked[1], { state, scheduled_at: body.scheduled_at, requested_at: null });
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(row));
    });
    return;
  }
  const slotOf = path.match(/^\/api\/shows\/1\/announcements\/(pre|onair|post)$/);
  if (slotOf && req.method === 'PUT') {
    readJson(req, (body) => {
      const { date, start_time } = show();
      const at = slotOf[1] === 'onair' ? new Date(`${date}T${start_time}:00+01:00`).toISOString() : body.scheduled_at ?? null;
      const state = slotOf[1] === 'onair' ? 'armed' : at ? 'scheduled' : 'waiting_soundcloud';
      const row = announcement(slotOf[1], { ...body, state, scheduled_at: at, requested_at: null });
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(row));
    });
    return;
  }
  if (path === '/api/shows/1/telegram/onair' && req.method === 'PUT') {
    readJson(req, (body) => {
      telegramOnAir = {
        id: 1, show_id: 1, state: 'scheduled', text: body.text, image_source: 'cover',
        image_key: null, silent: false, pin: true, sent_at: null, permalink: null, error: null,
      };
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(telegramOnAir));
    });
    return;
  }
  if (slotOf && req.method === 'DELETE') {
    const row = announcement(slotOf[1], { state: 'cancelled' });
    res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(row));
    return;
  }
  if (path === '/mock/live') {
    const chunks = [...live].map((ws) => ws.chunks);
    res
      .writeHead(200, { 'content-type': 'application/json' })
      .end(JSON.stringify({ live: live.size, chunks }));
    return;
  }
  if (path === '/test.mp3') {
    const headers = { 'content-type': 'audio/mpeg', 'cache-control': 'no-store' };
    if (mode !== 'no-cors') headers['access-control-allow-origin'] = '*';
    res.writeHead(200, headers);
    listeners.add(res);
    req.on('close', () => listeners.delete(res));
    return;
  }
  if (req.method === 'PUT' && path === '/api/calendar/ask') {
    readJson(req, (body) => {
      calendar.ask_after_booking = body.ask;
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(calendar));
    });
    return;
  }
  if (req.method === 'PUT' && path === '/api/settings/notifications') {
    readJson(req, (body) => {
      Object.assign(botSwitches, body);
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(botSwitches));
    });
    return;
  }
  if (profileRoute(req, res, path) !== false) return;
  const route = routes[`${req.method} ${path}`];
  if (!route) console.log(`not mocked: ${req.method} ${path}`);
  res.writeHead(route ? 200 : 404, { 'content-type': 'application/json' });
  res.end(JSON.stringify(route ? route() : { error: 'not mocked' }));
});

const sockets = new WebSocketServer({ server, path: '/ws/stream' });
sockets.on('connection', (ws, req) => {
  const test = new URL(req.url, 'http://x').searchParams.get('test') === 'true';
  let chunks = 0;
  ws.chunks = 0;
  let bytes = 0;
  let stream = null;
  let ended = false;
  let stopped = false;
  if (!test) live.add(ws);
  // The relay: WebM/Opus in, MP3 out to every listener. Started on the first
  // chunk: an ffmpeg that gets no data at all fails with "Error opening input".
  let relay = null;
  function startRelay() {
    const ffmpeg = spawn(
      'ffmpeg',
      ['-loglevel', 'error', '-i', 'pipe:0', '-vn', '-c:a', 'libmp3lame', '-b:a', '128k'].concat([
        '-f',
        'mp3',
        'pipe:1',
      ]),
      { stdio: ['pipe', 'pipe', 'pipe'] }
    );
    ffmpeg.stdin.on('error', () => {});
    ffmpeg.stdout.on('data', (data) => {
      if (mode === 'no-return' || mode === 'no-chunks') return;
      for (const listener of listeners) listener.write(data);
    });
    createInterface({ input: ffmpeg.stderr }).on('line', (line) => {
      // The Studio closes the socket before the recorder's last chunk, so the
      // broadcast can end inside a WebM block: expected, not an error.
      if (ended && TAIL_CUT.test(line)) return;
      console.error(line);
    });
    return ffmpeg;
  }
  console.log(`${test ? 'test broadcast' : 'LIVE broadcast'} connected (mode ${mode})`);
  ws.send('connected');

  ws.on('message', (data, isBinary) => {
    if (isBinary) {
      // no-chunks: the socket is up, but the audio never arrives.
      if (mode === 'no-chunks') return;
      ws.chunks = ++chunks;
      bytes += data.length;
      relay ??= startRelay();
      relay.stdin.write(data);
      return;
    }
    const text = data.toString();
    if (text.startsWith('ping:')) {
      const echo = Number(text.slice(5));
      ws.send(`pong:${JSON.stringify({ echo, chunks, bytes, late: 0, stream, offset: bytes })}`);
    } else if (text.startsWith('stream:')) {
      stream = text.slice(7);
    } else if (text === 'stop') {
      stopped = true;
      ws.close(1000);
    }
  });
  ws.on('close', () => {
    console.log(`broadcast ended: ${chunks} chunks / ${bytes} bytes received`);
    ended = true;
    // endShow() already took it off air.
    if (live.delete(ws)) droppedAt = stopped ? -Infinity : Date.now();
    relay?.stdin.end();
  });
});

server.listen(PORT, '127.0.0.1', () =>
  console.log(`Studio mock on http://localhost:${PORT} (mode ${mode})`)
);
