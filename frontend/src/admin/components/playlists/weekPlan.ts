import type { BookedTime, Playlist, PlaylistSlot } from '../../api';
import { episodeDay } from '../../episodeRow';

/**
 * The week plan: which playlist plays when. Pure, so the pages stay small.
 * Times are minutes from Monday 00:00 in Berlin. The backend has the same
 * rules (backend/src/playlists.rs); it decides, the pages only show.
 */

export const DAYS = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So'];
const DAY = 24 * 60;
const WEEK = 7 * DAY;

const pad = (n: number) => String(n).padStart(2, '0');

export function minutes(time: string): number {
  const [h, m] = time.split(':').map(Number);
  return h * 60 + m;
}

/** "22:00"; the end of a day is "00:00". */
export const clock = (minute: number) =>
  `${pad(Math.floor(minute / 60) % 24)}:${pad(Math.floor(minute) % 60)}`;

const dayNumber = (date: string) => Date.parse(`${date}T00:00:00Z`) / 86_400_000;

export const addDays = (date: string, days: number) =>
  new Date((dayNumber(date) + days) * 86_400_000).toISOString().slice(0, 10);

/** The Monday of the week of `date`. 1970-01-01 was a Thursday. */
export const mondayOf = (date: string) => addDays(date, -((dayNumber(date) + 3) % 7));

/** The clock in Berlin: the date, and the minutes from Monday 00:00. */
export function berlinNow(ms: number): { date: string; minute: number } {
  const [date, time] = new Date(ms)
    .toLocaleString('sv-SE', { timeZone: 'Europe/Berlin' })
    .split(' ');
  return { date, minute: (dayNumber(date) - dayNumber(mondayOf(date))) * DAY + minutes(time) };
}

interface Window {
  slot: PlaylistSlot;
  day: number;
  start: number;
  end: number;
}

const lengthOf = (start: string, end: string) => (minutes(end) - minutes(start) + DAY) % DAY || DAY;

function windowsOf(slot: PlaylistSlot): Window[] {
  return slot.days.map((day) => {
    const start = (day - 1) * DAY + minutes(slot.start);
    return { slot, day, start, end: start + lengthOf(slot.start, slot.end) };
  });
}

/** The windows that touch the week of `monday`, also one that began the Sunday before. */
function windowsIn(monday: string, slots: PlaylistSlot[]): Window[] {
  return slots
    .flatMap((slot) => {
      const weeks = slot.week === null ? [0, -1] : [(dayNumber(slot.week) - dayNumber(monday)) / 7];
      return weeks.flatMap((w) =>
        windowsOf(slot).map((x) => ({ ...x, start: x.start + w * WEEK, end: x.end + w * WEEK }))
      );
    })
    .filter((w) => w.end > 0 && w.start < WEEK)
    .sort((a, b) => a.start - b.start);
}

export interface Block {
  kind: 'plan' | 'standard' | 'show';
  /** 0 = Monday. */
  day: number;
  /** Minutes of its day, 0 to 1440. */
  from: number;
  to: number;
  slot?: PlaylistSlot;
  show?: BookedTime;
}

export const blockKey = (b: Block) => `${b.day}-${b.from}-${b.kind}`;
export const blockTime = (b: Block) => `${clock(b.from)}–${clock(b.to)}`;

/**
 * Every day of the week without gaps. A booked show goes first, so it cuts
 * the planned playlist; the standard playlist fills the rest.
 */
export function weekBlocks(monday: string, slots: PlaylistSlot[], shows: BookedTime[]): Block[][] {
  const aired = shows
    .map((show) => {
      const start = (dayNumber(show.date) - dayNumber(monday)) * DAY + minutes(show.start_time);
      return {
        show,
        start,
        end: start + (show.end_time ? lengthOf(show.start_time, show.end_time) : 60),
      };
    })
    .sort((a, b) => a.start - b.start);
  const planned = windowsIn(monday, slots);

  return DAYS.map((_, day) => {
    const base = day * DAY;
    const blocks: Block[] = [];
    /** Fill `from` to `to` with the planned playlists and the standard one between them. */
    const fill = (from: number, to: number) => {
      let at = from;
      for (const w of planned) {
        const start = Math.max(w.start - base, at);
        const end = Math.min(w.end - base, to);
        if (end <= start) continue;
        if (start > at) blocks.push({ kind: 'standard', day, from: at, to: start });
        blocks.push({ kind: 'plan', day, from: start, to: end, slot: w.slot });
        at = end;
      }
      if (at < to) blocks.push({ kind: 'standard', day, from: at, to });
    };
    let at = 0;
    for (const s of aired) {
      const start = Math.max(s.start - base, at);
      const end = Math.min(s.end - base, DAY);
      if (end <= start) continue;
      fill(at, start);
      blocks.push({ kind: 'show', day, from: start, to: end, show: s.show });
      at = end;
    }
    fill(at, DAY);
    return blocks;
  });
}

/** The week plan entry that runs now, and the Berlin date its time started. */
export function slotNow(
  now: { date: string; minute: number },
  slots: PlaylistSlot[]
): { slot: PlaylistSlot; date: string } | null {
  const monday = mondayOf(now.date);
  const w = windowsIn(monday, slots).find((x) => x.start <= now.minute && now.minute < x.end);
  return w ? { slot: w.slot, date: addDays(monday, Math.floor(w.start / DAY)) } : null;
}

export interface Planned {
  /** The playlist for now, null = none has tracks. */
  playlist: Playlist | null;
  /** The next other playlist within a day. */
  next: { playlist: Playlist; from: string } | null;
}

/** What the plan says for now, and what comes after. An empty playlist is skipped. */
export function planAt(
  now: { date: string; minute: number },
  slots: PlaylistSlot[],
  playlists: Playlist[]
): Planned {
  const monday = mondayOf(now.date);
  const full = playlists.filter((p) => p.tracks > 0);
  const windows = [
    ...windowsIn(monday, slots),
    ...windowsIn(addDays(monday, 7), slots).map((w) => ({
      ...w,
      start: w.start + WEEK,
      end: w.end + WEEK,
    })),
  ];
  const at = (minute: number) => {
    const running = windows
      .filter((w) => w.start <= minute && minute < w.end)
      .map((w) => full.find((p) => p.id === w.slot.playlist_id))
      .find(Boolean);
    return running ?? full.find((p) => p.standard) ?? null;
  };
  const playlist = at(now.minute);
  const change = windows
    .flatMap((w) => [w.start, w.end])
    .filter((m) => m > now.minute && m <= now.minute + DAY)
    .sort((a, b) => a - b)
    .map((m) => ({ playlist: at(m), from: clock(m % DAY) }))
    .find((c) => c.playlist?.id !== playlist?.id);
  return {
    playlist,
    next: change?.playlist ? { playlist: change.playlist, from: change.from } : null,
  };
}

/** "Mi 18:00–22:00", the time in the plan that `draft` would overlap; null = free. */
export function takenBy(
  draft: Omit<PlaylistSlot, 'id'> & { id?: number },
  slots: PlaylistSlot[]
): { slot: PlaylistSlot; when: string } | null {
  for (const slot of slots) {
    if (slot.id === draft.id) continue;
    const shift =
      draft.week !== null && slot.week !== null
        ? [((dayNumber(slot.week) - dayNumber(draft.week)) / 7) * WEEK]
        : [-WEEK, 0, WEEK];
    for (const a of windowsOf({ ...draft, id: 0 })) {
      for (const b of windowsOf(slot)) {
        if (shift.some((s) => a.start < b.end + s && b.start + s < a.end)) {
          return { slot, when: `${DAYS[b.day - 1]} ${slot.start}–${slot.end}` };
        }
      }
    }
  }
  return null;
}

// ---------- texts ----------

export const slotDays = (slot: Pick<PlaylistSlot, 'days'>) =>
  slot.days.length === 7 ? 'Every day' : slot.days.map((d) => DAYS[d - 1]).join(', ');

export function slotRepeats(slot: PlaylistSlot): string {
  return slot.week ? `Only once, week of ${episodeDay(slot.week)}` : 'Every week';
}

const ownSlots = (p: Playlist, slots: PlaylistSlot[]) =>
  slots
    .filter((s) => s.playlist_id === p.id)
    .sort((a, b) => a.days[0] - b.days[0] || a.start.localeCompare(b.start));

const unplanned = (p: Playlist) => (p.standard ? 'When nothing is planned' : 'Not planned');

/** A card's Plays: "Mi 18:00, Fr 20:00", "Every day 00:00", "When nothing is planned", "Not planned". */
export function playsLine(p: Playlist, slots: PlaylistSlot[]): string {
  const starts = ownSlots(p, slots).flatMap((s) =>
    s.days.length === 7 ? [`Every day ${s.start}`] : s.days.map((d) => `${DAYS[d - 1]} ${s.start}`)
  );
  return starts.join(', ') || unplanned(p);
}

/** Under a playlist's name: ["Mi 18:00–22:00", "Fr 20:00–00:00"]. */
export function playsTimes(p: Playlist, slots: PlaylistSlot[]): string[] {
  const times = ownSlots(p, slots).map((s) => `${slotDays(s)} ${s.start}–${s.end}`);
  return times.length ? times : [unplanned(p)];
}

/** "2 h 05 min", "48 min", "56 s" */
export function lengthText(seconds: number): string {
  const total = Math.round(seconds);
  if (total < 60) return `${total} s`;
  const min = Math.round(total / 60);
  return min < 60 ? `${min} min` : `${Math.floor(min / 60)} h ${pad(min % 60)} min`;
}

export const countText = (n: number, noun: string) => `${n} ${noun}${n === 1 ? '' : 's'}`;

/** "25 tracks · 2 h 05 min", "0 tracks" */
export const sizeText = (tracks: number, seconds: number, noun = 'track') =>
  tracks ? `${countText(tracks, noun)} · ${lengthText(seconds)}` : countText(0, noun);

export const trackName = (t: { title: string; artist: string }) =>
  t.artist ? `${t.title} – ${t.artist}` : t.title;

/** "After 20+ minutes · 3 jingles", or "… · all jingles". */
export const jingleText = (p: Pick<Playlist, 'jingle_minutes' | 'jingle_picks'>) =>
  `After ${p.jingle_minutes}+ minutes · ${p.jingle_picks ? countText(p.jingle_picks.length, 'jingle') : 'all jingles'}`;
