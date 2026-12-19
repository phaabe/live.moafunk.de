import { clock } from '../playlists/weekPlan';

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
