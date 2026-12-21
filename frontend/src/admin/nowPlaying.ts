import type { StreamStatus, UpcomingEpisode, WeekRerun } from './api';
import { episodeDay } from './episodeRow';
import {
  airWindow,
  airsAt,
  clockParts,
  hostsOf,
  timeRange,
} from './components/dashboard/dashboard';
import { trackName } from './components/playlists/weekPlan';

/** The stream user of a rerun (backend `stream_bridge::RERUN_USER`). */
export const RERUN_USER = 'rerun';

export type NowKind = 'live' | 'rerun' | 'playlist' | 'off' | 'down';

/** What the Now playing bar at the bottom shows (flow screen `now-playing`, rev 145). */
export interface NowPlaying {
  kind: NowKind;
  /** On air, Replay, Playlist, Off air or Backup track. */
  tag: string;
  /** The Show name, the track, or the tag again. */
  title: string;
  /** The pill's last bit: time on air, first air date, artist, next start. */
  short: string;
  /** Right of the panel's tag: "18:00–20:00" or the playlist's name. */
  when: string;
  /** Under the title: hosts, "Replay of So 25.10.", the artist, or a sentence. */
  sub: string;
  progress: { percent: number; left: string; right: string } | null;
  /** "Next track: …" or "Next: Brunchtime · Fr 18:00". */
  next: string;
  listen: boolean;
}

export interface NowInput {
  status: StreamStatus;
  upcoming: UpcomingEpisode[];
  reruns: WeekRerun[];
  /** When the playlist track started, ms since the epoch. */
  trackStart: number;
  now: number;
}

const pad = (n: number) => String(n).padStart(2, '0');
/** "1:05" for 1 h 5 min. */
const hm = (ms: number) => {
  const p = clockParts(Math.max(0, ms));
  return `${p.days * 24 + p.hours}:${pad(p.minutes)}`;
};
/** "2:10" for 2 min 10 s. */
const ms = (s: number) => `${Math.floor(s / 60)}:${pad(Math.floor(s % 60))}`;

function showProgress(start: number, end: number | null, now: number): NowPlaying['progress'] {
  if (end === null || end <= start) return null;
  const percent = Math.round(Math.min(1, Math.max(0, (now - start) / (end - start))) * 100);
  return { percent, left: `${hm(now - start)} on air`, right: `${hm(end - now)} left` };
}

export function nowPlaying({ status, upcoming, reruns, trackStart, now }: NowInput): NowPlaying {
  const base = { short: '', when: '', sub: '', progress: null, next: '', listen: true };
  if (status.active && status.user === RERUN_USER) {
    const r = reruns.find((x) => Date.parse(x.starts_at) <= now && now < Date.parse(x.ends_at));
    if (!r) return { ...base, kind: 'rerun', tag: 'Replay', title: 'Replay' };
    const first = episodeDay(r.first.date);
    return {
      ...base,
      kind: 'rerun',
      tag: 'Replay',
      title: r.name,
      short: first,
      when: `${r.start_time}–${r.end_time}`,
      sub: `Replay of ${first}`,
      progress: showProgress(Date.parse(r.starts_at), Date.parse(r.ends_at), now),
    };
  }
  if (status.active) {
    const e = upcoming.find((x) => airsAt(x, now));
    if (!e) return { ...base, kind: 'live', tag: 'On air', title: 'Live on moafunk' };
    const window = airWindow(e)!;
    return {
      ...base,
      kind: 'live',
      tag: 'On air',
      title: e.show_name,
      short: hm(now - window.start),
      when: timeRange(e) ?? '',
      sub: hostsOf(e).join(', '),
      progress: showProgress(window.start, window.end, now),
    };
  }
  const p = status.playlist;
  if (p?.state === 'down') {
    return {
      ...base,
      kind: 'down',
      tag: 'Backup track',
      title: 'Backup track',
      short: 'Playlists down',
      sub: 'The backup track plays.',
    };
  }
  if (p?.title) {
    const duration = p.duration ?? 0;
    const elapsed = Math.min(duration, Math.max(0, (now - trackStart) / 1000));
    return {
      ...base,
      kind: 'playlist',
      tag: 'Playlist',
      title: p.title,
      short: p.artist ?? '',
      when: p.playlist ?? '',
      sub: p.artist ?? '',
      progress: duration
        ? {
            percent: Math.round((elapsed / duration) * 100),
            left: ms(elapsed),
            right: ms(duration),
          }
        : null,
      next: p.next ? `Next track: ${trackName(p.next)}` : '',
    };
  }
  const coming = upcoming
    .map((e) => ({ e, start: airWindow(e)?.start }))
    .filter(
      (x): x is { e: UpcomingEpisode; start: number } => x.start !== undefined && x.start > now
    )
    .sort((a, b) => a.start - b.start)[0];
  // "Fr 18:00": the weekday of "Fr 25.12." and the start.
  const at = coming ? `${episodeDay(coming.e.date).split(' ')[0]} ${coming.e.start_time}` : '';
  return {
    ...base,
    kind: 'off',
    tag: 'Off air',
    title: 'Off air',
    short: at && `next ${at}`,
    sub: 'No show and no playlist now.',
    next: coming ? `Next: ${coming.e.show_name} · ${at}` : '',
    listen: false,
  };
}
