import type { BookedTime, Playlist, PlaylistSlot, WeekRerun } from '../../api';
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

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** "Mo 21 Dec" */
export const dateText = (date: string) =>
  `${DAYS[(dayNumber(date) + 3) % 7]} ${Number(date.slice(8))} ${MONTHS[Number(date.slice(5, 7)) - 1]}`;

/** The clock in Berlin: the date, and the minutes from Monday 00:00. */
export function berlinNow(ms: number): { date: string; minute: number } {
  const [date, time] = new Date(ms)
    .toLocaleString('sv-SE', { timeZone: 'Europe/Berlin' })
    .split(' ');
  return { date, minute: (dayNumber(date) - dayNumber(mondayOf(date))) * DAY + minutes(time) };
}

/** The Berlin date and clock of a UTC time: RFC 3339, or SQLite's "2026-12-15 23:30:00". */
export function berlinAt(at: string): { date: string; time: string } {
  const ms = Date.parse(at.includes('T') ? at : `${at.replace(' ', 'T')}Z`);
  const [date, time] = new Date(ms)
    .toLocaleString('sv-SE', { timeZone: 'Europe/Berlin' })
    .split(' ');
  return { date, time: time.slice(0, 5) };
}

/** "Today, 08:12", "Yesterday, 21:40", "5 days ago", "3 weeks ago", "2 months ago". */
export function agoText(at: string, now: number): string {
  const { date, time } = berlinAt(at);
  const days = dayNumber(berlinNow(now).date) - dayNumber(date);
  if (days < 1) return `Today, ${time}`;
  if (days === 1) return `Yesterday, ${time}`;
  if (days < 14) return `${days} days ago`;
  if (days < 61) return `${Math.floor(days / 7)} weeks ago`;
  return `${Math.floor(days / 30)} months ago`;
}

interface Window {
  slot: PlaylistSlot;
  day: number;
  start: number;
  end: number;
}

// ---------- how often a time plays ----------

/** A rarer time goes first: once, then every 4 weeks, every 2 weeks, every week. */
const RANK: Record<PlaylistSlot['every'], number> = { 0: 0, 4: 1, 2: 2, 1: 3 };

/** Does `slot` play in the week of `monday`? */
export function playsInWeek(slot: Pick<PlaylistSlot, 'every' | 'week'>, monday: string): boolean {
  if (slot.every === 1) return true;
  if (!slot.week) return false;
  const weeks = (dayNumber(monday) - dayNumber(slot.week)) / 7;
  return slot.every === 0 ? weeks === 0 : weeks >= 0 && weeks % slot.every === 0;
}

/** Where windows meet, the rarer time plays, then the one that started first. */
const first = (a: Window, b: Window) =>
  RANK[a.slot.every] - RANK[b.slot.every] || a.start - b.start || a.slot.id - b.slot.id;

/** Minutes from `start` to `end`; an end at or before the start is on the next day. */
export const lengthOf = (start: string, end: string) =>
  (minutes(end) - minutes(start) + DAY) % DAY || DAY;

function windowsOf(slot: PlaylistSlot): Window[] {
  return slot.days.map((day) => {
    const start = (day - 1) * DAY + minutes(slot.start);
    return { slot, day, start, end: start + lengthOf(slot.start, slot.end) };
  });
}

/** The windows that touch the week of `monday`, also one that began the Sunday before. */
function windowsIn(monday: string, slots: PlaylistSlot[]): Window[] {
  return slots
    .flatMap((slot) =>
      [0, -1].flatMap((w) =>
        playsInWeek(slot, addDays(monday, w * 7))
          ? windowsOf(slot).map((x) => ({ ...x, start: x.start + w * WEEK, end: x.end + w * WEEK }))
          : []
      )
    )
    .filter((w) => w.end > 0 && w.start < WEEK)
    .sort((a, b) => a.start - b.start);
}

export interface Block {
  /** show: a premiere (an episode's first play). */
  kind: 'plan' | 'standard' | 'show' | 'rerun';
  /** 0 = Monday. */
  day: number;
  /** Minutes of its day, 0 to 1440. */
  from: number;
  to: number;
  slot?: PlaylistSlot;
  show?: BookedTime;
  rerun?: WeekRerun;
}

export const blockKey = (b: Block) => `${b.day}-${b.from}-${b.kind}`;
export const blockTime = (b: Block) => `${clock(b.from)}–${clock(b.to)}`;

/**
 * Every day of the week without gaps. A booked show or a rerun goes first, so
 * it cuts the planned playlist; where two times meet the rarer one plays; the
 * standard playlist fills the rest.
 */
export function weekBlocks(
  monday: string,
  slots: PlaylistSlot[],
  shows: BookedTime[],
  reruns: WeekRerun[] = []
): Block[][] {
  const at = (date: string, time: string) =>
    (dayNumber(date) - dayNumber(monday)) * DAY + minutes(time);
  const aired = [
    ...shows.map((show) => {
      const start = at(show.date, show.start_time);
      const end = start + (show.end_time ? lengthOf(show.start_time, show.end_time) : 60);
      return { show, rerun: undefined, start, end };
    }),
    ...reruns.map((rerun) => {
      const start = at(rerun.date, rerun.start_time);
      return {
        show: undefined,
        rerun,
        start,
        end: start + lengthOf(rerun.start_time, rerun.end_time),
      };
    }),
  ].sort((a, b) => a.start - b.start);
  const planned = windowsIn(monday, slots);

  return DAYS.map((_, day) => {
    const base = day * DAY;
    const blocks: Block[] = [];
    /** Fill `from` to `to`: each part gets the time that goes first, else the standard playlist. */
    const fill = (from: number, to: number) => {
      const here = planned.filter((w) => w.start - base < to && w.end - base > from);
      const cuts = [...new Set([from, to, ...here.flatMap((w) => [w.start - base, w.end - base])])]
        .filter((m) => m >= from && m <= to)
        .sort((a, b) => a - b);
      let last: Window | undefined;
      for (let i = 1; i < cuts.length; i++) {
        const [a, b] = [cuts[i - 1], cuts[i]];
        const w = here.filter((x) => x.start - base <= a && b <= x.end - base).sort(first)[0];
        if (i > 1 && w === last) blocks[blocks.length - 1].to = b;
        else
          blocks.push(
            w
              ? { kind: 'plan', day, from: a, to: b, slot: w.slot }
              : { kind: 'standard', day, from: a, to: b }
          );
        last = w;
      }
    };
    let done = 0;
    for (const s of aired) {
      const start = Math.max(s.start - base, done);
      const end = Math.min(s.end - base, DAY);
      if (end <= start) continue;
      fill(done, start);
      blocks.push(
        s.rerun
          ? { kind: 'rerun', day, from: start, to: end, rerun: s.rerun }
          : { kind: 'show', day, from: start, to: end, show: s.show }
      );
      done = end;
    }
    fill(done, DAY);
    return blocks;
  });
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
      .sort(first)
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

type Rhythm = Pick<PlaylistSlot, 'every' | 'week'>;

/** The weeks `b` is moved by against `a` where both play. Only the same rhythm counts: a rarer time goes first. */
function sameWeeks(a: Rhythm, b: Rhythm): number[] {
  if (a.every !== b.every) return [];
  if (a.every === 1) return [-1, 0, 1];
  const d = (dayNumber(b.week!) - dayNumber(a.week!)) / 7;
  const e = a.every;
  return [-1, 0, 1].filter((s) => (e === 0 ? s === d : (((s - d) % e) + e) % e === 0));
}

/** "Mi 18:00–22:00", the time with the same rhythm that `draft` would overlap on a date; null = free. */
export function takenBy(
  draft: Omit<PlaylistSlot, 'id'> & { id?: number },
  slots: PlaylistSlot[]
): { slot: PlaylistSlot; when: string } | null {
  for (const slot of slots) {
    if (slot.id === draft.id) continue;
    const weeks = sameWeeks(draft, slot);
    for (const a of windowsOf({ ...draft, id: 0 })) {
      for (const b of windowsOf(slot)) {
        if (weeks.some((w) => a.start < b.end + w * WEEK && b.start + w * WEEK < a.end)) {
          return { slot, when: `${DAYS[b.day - 1]} ${slot.start}–${slot.end}` };
        }
      }
    }
  }
  return null;
}

/** How many times `id` starts in the week of `monday`: once per day of each of its times. */
export const timesIn = (monday: string, slots: PlaylistSlot[], id: number) =>
  slots
    .filter((s) => s.playlist_id === id && playsInWeek(s, monday))
    .reduce((n, s) => n + s.days.length, 0);

type Now = { date: string; minute: number };

/** The next date on `day` (1 = Monday) whose `start` (minutes of the day) is not before `now`. */
export function nextDate(day: number, start: number, now: Now): string {
  const ahead = (day - 1 - ((dayNumber(now.date) + 3) % 7) + 7) % 7;
  const date = addDays(now.date, ahead);
  return ahead === 0 && start < now.minute % DAY ? addDays(date, 7) : date;
}

/** Is `date` from `start` for `length` minutes free: no playlist time (its own too) and no show then? */
export function isFree(
  date: string,
  start: number,
  length: number,
  slots: PlaylistSlot[],
  shows: BookedTime[]
): boolean {
  const monday = mondayOf(date);
  const from = (dayNumber(date) - dayNumber(monday)) * DAY + start;
  const to = from + length;
  // A time past Sunday midnight goes on in the next week.
  return [0, 1].every(
    (w) =>
      w * WEEK >= to ||
      weekBlocks(addDays(monday, w * 7), slots, shows)
        .flat()
        .every((b) => {
          const at = w * WEEK + b.day * DAY;
          return at + b.to <= from || at + b.from >= to || b.kind === 'standard';
        })
  );
}

/** The first of the next 8 dates on `day` from now on where the time is free for `id`; null = none. */
export function nextFree(
  day: number,
  start: number,
  length: number,
  slots: PlaylistSlot[],
  shows: BookedTime[],
  now: Now
): string | null {
  const date = nextDate(day, start, now);
  for (let w = 0; w < 8; w++) {
    const d = addDays(date, w * 7);
    if (isFree(d, start, length, slots, shows)) return d;
  }
  return null;
}

/** The next block of `id` that starts after now, within 9 weeks: its date and block. */
export function nextOnAir(
  id: number,
  now: Now,
  slots: PlaylistSlot[],
  shows: BookedTime[]
): { date: string; block: Block } | null {
  const monday = mondayOf(now.date);
  for (let w = 0; w < 9; w++) {
    const week = addDays(monday, w * 7);
    for (const b of weekBlocks(week, slots, shows).flat()) {
      if (b.slot?.playlist_id !== id || (!w && b.day * DAY + b.from <= now.minute)) continue;
      // The part after midnight of a time that began the day before is no new start.
      const { start, end } = b.slot;
      if (b.from === 0 && minutes(end) <= minutes(start) && minutes(start) > 0) continue;
      return { date: addDays(week, b.day), block: b };
    }
  }
  return null;
}

// ---------- texts ----------

export const slotDays = (slot: Pick<PlaylistSlot, 'days'>) =>
  slot.days.length === 7 ? 'Every day' : slot.days.map((d) => DAYS[d - 1]).join(', ');

const RHYTHM = { 1: 'Every week', 2: 'Every 2 weeks', 4: 'Every 4 weeks' } as const;

export function slotRepeats(slot: Rhythm): string {
  return slot.every === 0 ? `Only once, week of ${episodeDay(slot.week!)}` : RHYTHM[slot.every];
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

/** A card's This week: "3 times · 9 h", "1 time · 1 h 30 min", "Not this week". */
/** How often and how many minutes playlist `id` plays in the week of `monday`. */
export function weekMinutes(monday: string, slots: PlaylistSlot[], id: number) {
  const mine = slots.filter((s) => s.playlist_id === id && playsInWeek(s, monday));
  return {
    times: mine.reduce((n, s) => n + s.days.length, 0),
    min: mine.reduce((n, s) => n + s.days.length * lengthOf(s.start, s.end), 0),
  };
}

export function weekText(monday: string, slots: PlaylistSlot[], id: number): string {
  const { times, min } = weekMinutes(monday, slots, id);
  if (!times) return 'Not this week';
  const hours = `${Math.floor(min / 60)} h${min % 60 ? ` ${pad(min % 60)} min` : ''}`;
  return `${countText(times, 'time')} · ${min < 60 ? `${min} min` : hours}`;
}

/** A card's How it plays: "Shuffle · jingles every 20 min", "In order · no jingles". */
export const howText = (p: Pick<Playlist, 'shuffle' | 'jingles' | 'jingle_minutes'>) =>
  `${p.shuffle ? 'Shuffle' : 'In order'} · ${
    p.jingles ? `jingles every ${p.jingle_minutes} min` : 'no jingles'
  }`;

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
