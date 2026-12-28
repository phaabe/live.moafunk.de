import { lengthBetween } from '../../bookSlot';
import { addDays, clock, minutes, type Block } from '../playlists/weekPlan';

/** The three things a free hour can get (flow rev 131). */
export type PlanKind = 'premiere' | 'rerun' | 'playlist';

/** A free hour that was clicked: its day in the week, its start and the end of its free time (minutes of the day). */
export interface PlanHour {
  day: number;
  date: string;
  from: number;
  until: number;
}

/** "2 h", "90 min", "5 h 30 min" */
export function hoursText(min: number): string {
  const h = Math.floor(min / 60);
  const m = min % 60;
  if (!h) return `${m} min`;
  return m ? `${h} h ${m} min` : `${h} h`;
}

/** "18:00–20:00"; past midnight the end reads as the next day's clock. */
export const spanText = (from: number, length: number) => `${clock(from)}–${clock(from + length)}`;

/**
 * The full hour a click at `at` marks in a free time from `from` to `to`:
 * the hour it is in, but never before the free time starts. A free time
 * without a full hour in it starts at its own start.
 */
export function snapHour(from: number, to: number, at: number): number {
  const first = Math.ceil(from / 60) * 60;
  if (first >= to) return from;
  return Math.min(Math.max(Math.floor(at / 60) * 60, first), Math.floor((to - 1) / 60) * 60);
}

/**
 * The hour to plan instead of `from` when it has begun at `now` (minutes of
 * the day) in a free time that is still on until `to`: the first full hour
 * ahead, so its Time and Length can still change. `from` when it has not
 * begun, or when the free time has no full hour ahead (the card then says
 * the hour is over).
 */
export function aheadHour(from: number, to: number, now: number): number {
  if (from >= now) return from;
  const next = Math.ceil(now / 60) * 60;
  return next < to ? next : from;
}

/**
 * Lengths a form offers: full hours from 1 h up to the free time. With
 * `until` the free time itself is the top step ("Until 00:00"). A free time
 * under 1 h offers only itself.
 */
export function lengths(free: number, until = false): number[] {
  const out: number[] = [];
  for (let h = 60; h < free || (!until && h === free); h += 60) out.push(h);
  if (until || !out.length) out.push(free);
  return out;
}

/** The first step: 2 h, or the longest under it when the free time is shorter. */
export const firstLength = (steps: number[]) =>
  [...steps].reverse().find((s) => s <= 120) ?? steps[0];

/** The parts of a mark from `start` to `end` (minutes of the week), one per day. */
export function markParts(start: number, end: number): { day: number; from: number; to: number }[] {
  const out = [];
  for (let day = Math.floor(start / 1440); day < 7 && day * 1440 < end; day++) {
    const from = Math.max(start - day * 1440, 0);
    const to = Math.min(end - day * 1440, 1440);
    if (to > from) out.push({ day, from, to });
  }
  return out;
}

/** Edit mode (flow rev 134): where the edited item will be, in minutes from this Monday 00:00, and how long. */
export interface Draft {
  start: number;
  length: number;
}

/** Which part of the item a drag holds: the edges change the start or the end. */
export type Edge = 'top' | 'bottom' | null;

const WEEK = 7 * 1440;

/**
 * The draft after a drag of whole `days` and `hours`: the item moves and keeps
 * its minutes (18:30 becomes 19:30); an edge moves only the start or the end.
 * Null when the start leaves the week or the item would have no length.
 */
export function dragged(d: Draft, edge: Edge, days: number, hours: number): Draft | null {
  const by = hours * 60;
  const next =
    edge === 'top'
      ? { start: d.start + by, length: d.length - by }
      : edge === 'bottom'
        ? { start: d.start, length: d.length + by }
        : { start: d.start + days * 1440 + by, length: d.length };
  return next.start >= 0 && next.start < WEEK && next.length > 0 ? next : null;
}

/**
 * A drag over free hours from the marked hour `from` to the minute `to` of
 * the same day: from the earlier hour to the end of the later one, 1 h at least.
 */
export function spanned(from: number, to: number): { from: number; to: number } {
  const at = Math.min(Math.max(Math.floor(to / 60) * 60, 0), 1380);
  return { from: Math.min(from, at), to: Math.max(from, at) + 60 };
}

/** Minutes from `monday` 00:00 to `date` at `time` ("HH:MM"). */
export const weekMinute = (monday: string, date: string, time: string) =>
  Math.round((Date.parse(date) - Date.parse(monday)) / 86_400_000) * 1440 + minutes(time);

/** The Berlin date and clock of a week minute. */
export const draftAt = (monday: string, start: number) => ({
  date: addDays(monday, Math.floor(start / 1440)),
  time: clock(((start % 1440) + 1440) % 1440),
});

const span = (start: string, end: string | null) =>
  end ? lengthBetween(minutes(start), minutes(end)) : 60;

/** An item's whole time, in minutes from `monday` 00:00: a block can be one day of it. */
export function timeOf(b: Block, monday: string): Draft {
  if (b.show) {
    const s = b.show;
    return {
      start: weekMinute(monday, s.date, s.start_time),
      length: span(s.start_time, s.end_time),
    };
  }
  if (b.rerun) {
    const r = b.rerun;
    return {
      start: weekMinute(monday, r.date, r.start_time),
      length: span(r.start_time, r.end_time),
    };
  }
  const s = b.slot!;
  const from = minutes(s.start);
  // The part after midnight starts the day before; a premiere can cut the start.
  const day = b.from < from ? b.day - 1 : b.day;
  return { start: day * 1440 + from, length: span(s.start, s.end) || 1440 };
}

/** Where an item is at the week minute `now`: still to come, on now, or over. */
export type When = 'ahead' | 'now' | 'past';

export function whenOf(b: Block, monday: string, now: number): When {
  const t = timeOf(b, monday);
  if (t.start + t.length <= now) return 'past';
  if (t.start > now) return 'ahead';
  if (!b.slot) return 'now';
  // A premiere can cut a playlist time: it plays now only in the block of now.
  const day = b.day * 1440;
  return day + b.to <= now ? 'past' : day + b.from > now ? 'ahead' : 'now';
}
