import type { AnnouncementStatus, Playlist, PlaylistSlot, Rerun, ShowDetail } from '../../api';
import { episodeDay } from '../../episodeRow';
import { rerunAt, rerunText } from '../../reruns';
import { listText, pickOf, variantsOf } from '../playlists/variants';
import {
  berlinAt,
  clock,
  lengthText,
  sizeText,
  slotDays,
  slotRepeats,
  type Block,
} from '../playlists/weekPlan';
import type { When } from './plan';

/**
 * The words of the Timetable card (flow rev 138): a premiere or rerun like a
 * Show card, a playlist time like a playlist card. Pure, like weekPlan.ts.
 */

const dayNumber = (date: string) => Date.parse(`${date}T00:00:00Z`) / 86_400_000;

/** The cover tag: "Today", "Tomorrow", "In 3 days"; over: "Earlier today", "Yesterday", "2 days ago", "Last week". */
export function whenTag(when: Exclude<When, 'now'>, date: string, today: string): string {
  const days = Math.abs(dayNumber(date) - dayNumber(today));
  if (when === 'ahead') return days === 0 ? 'Today' : days === 1 ? 'Tomorrow' : `In ${days} days`;
  if (days === 0) return 'Earlier today';
  if (days === 1) return 'Yesterday';
  if (days < 7) return `${days} days ago`;
  return days < 14 ? 'Last week' : `${Math.floor(days / 7)} weeks ago`;
}

/** "Do 24.12. · 19:00–21:00" */
export const timeText = (date: string, start: string, end: string | null) =>
  `${episodeDay(date)} · ${end ? `${start}–${end}` : start}`;

/** "Since 18:00 · 1 h 28 min", from week minutes. */
export const sinceText = (start: number, now: number) =>
  `Since ${clock(start)} · ${lengthText(Math.max(60, (now - start) * 60))}`;

/** Why Edit is grey, or null when it may be used. `may`: the person may change this item. */
export function editOff(b: Block, when: When, may: boolean): string | null {
  if (when === 'past') {
    return b.slot ? 'Played. It can no longer be changed.' : 'Aired. It can no longer be changed.';
  }
  // A rerun that started waits for its file: it can no longer move either.
  if ((when === 'now' && !b.slot) || (b.rerun && b.rerun.state !== 'planned')) {
    return 'On air now. It can no longer be changed.';
  }
  if (may) return null;
  if (b.slot) return 'Only people who may change playlists can change it.';
  return b.rerun ? 'Only its hosts can change it.' : 'Only its hosts and admins can change it.';
}

// ---------- premieres and reruns ----------

/** "Live", "Pre-recorded · file uploaded", "Pre-recorded · no file yet". */
export function modeText(mode: 'live' | 'prerecorded' | undefined, d: ShowDetail | null): string {
  if (mode !== 'prerecorded') return 'Live';
  if (!d) return 'Pre-recorded';
  return d.prerecorded_key || d.prerecorded_filename
    ? 'Pre-recorded · file uploaded'
    : 'Pre-recorded · no file yet';
}

/** The file's length in seconds: the edited one, else the recording, else the booked set. */
function fileSeconds(d: ShowDetail): number | null {
  const ms = d.latest_recording?.duration_ms;
  return d.recording_edited_seconds ?? (ms ? ms / 1000 : (d.prerecorded_duration_secs ?? null));
}
const withLength = (text: string, d: ShowDetail) => {
  const s = fileSeconds(d);
  return s ? `${text} · ${lengthText(s)}` : text;
};
const recorded = (d: ShowDetail) => !!(d.latest_recording || d.recording_url || d.prerecorded_key);

/** An aired premiere: "On SoundCloud · 2 h 02 min", "Recorded · not on SoundCloud yet", "No recording". */
export function recordingText(d: ShowDetail): string {
  if (d.soundcloud_url) return withLength('On SoundCloud', d);
  return recorded(d) ? 'Recorded · not on SoundCloud yet' : 'No recording';
}

/** What a rerun plays: the SoundCloud file, else the recording, with its length. */
export function rerunFileText(d: ShowDetail): string {
  if (d.soundcloud_url) return withLength('SoundCloud file', d);
  return recorded(d) ? withLength('Recording', d) : 'No file yet';
}

const shown = (r: Rerun): r is Rerun & { state: Exclude<Rerun['state'], 'removed'> } =>
  r.state !== 'removed';

/** "Fr 25.12. 01:00 · Di 29.12. 14:00", or "None planned". */
export const rerunsText = (list: Rerun[]) => rerunText(list.filter(shown));

/** The rerun card's row about the episode's other reruns. */
export function otherRerun(list: Rerun[], id: number): { label: string; value: string } {
  const others = list.filter((r) => r.id !== id && shown(r));
  if (!others.length) return { label: 'Other replay', value: 'No other replay' };
  if (others.length > 1) return { label: 'Other replays', value: others.map(rerunAt).join(' · ') };
  const [o] = others;
  return { label: `Replay ${o.number}`, value: `${episodeDay(o.date)} · ${o.start_time}` };
}

const POST_NAMES = { pre: 'Story', onair: 'On-air story', post: 'Post' } as const;
const BOOKED = ['pending_approval', 'scheduled', 'armed', 'waiting_soundcloud', 'sent'];

/** The booked Instagram posts: "Story Mi 23.12. 12:00 · Post Fr 25.12. 10:00", or "No post booked". */
export function postsText(list: AnnouncementStatus[]): string {
  const posts = list.flatMap((a) => {
    const at = a.sent_at ?? a.scheduled_at;
    if (!at || !BOOKED.includes(a.state)) return [];
    const { date, time } = berlinAt(at);
    return [`${POST_NAMES[a.slot]} ${episodeDay(date)} ${time}`];
  });
  return posts.join(' · ') || 'No post booked';
}

// ---------- playlist times ----------

/** "Once", "Every week · Do", "Every 2 weeks · Mo, Mi". */
export const repeatsText = (slot: PlaylistSlot) =>
  slot.every === 0 ? 'Once' : `${slotRepeats(slot)} · ${slotDays(slot)}`;

/** What the time plays, with its size: "All tracks · 42 tracks · 3 h 10 min", "Late night · 9 tracks · 41 min". */
export function playsText(slot: PlaylistSlot, p: Playlist, date: string): string {
  if (slot.target === 'all') return `All tracks · ${sizeText(p.tracks, p.seconds)}`;
  const pick = slot.target === 'random' ? pickOf(slot, p, date) : undefined;
  const pool = variantsOf(p, slot.variant_ids);
  if (slot.target === 'random' && !pick) {
    return `Random variant · ${listText(
      pool.map((v) => v.name),
      'or'
    )}`;
  }
  const plays = pick ? [pick] : pool;
  const size = sizeText(
    plays.reduce((n, v) => n + v.tracks, 0),
    plays.reduce((n, v) => n + v.seconds, 0)
  );
  return `${pick ? 'Random: ' : ''}${plays.map((v) => v.name).join(' + ')} · ${size}`;
}

/** All tracks of the playlist: "16 · 1 h 19 min". */
export const tracksText = (p: Playlist) =>
  p.tracks ? `${p.tracks} · ${lengthText(p.seconds)}` : '0';

/** "Fr 25.12. · 20:00–00:00"; while it plays "Now · 20:00–00:00 · 2 h 50 min left". */
export function thisTimeText(slot: PlaylistSlot, date: string, left: number | null): string {
  const time = `${slot.start}–${slot.end}`;
  return left === null
    ? `${episodeDay(date)} · ${time}`
    : `Now · ${time} · ${lengthText(Math.max(60, left * 60))} left`;
}
