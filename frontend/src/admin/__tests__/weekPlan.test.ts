import { describe, expect, it } from 'vitest';
import type { Playlist, PlaylistSlot, RerunTime, WeekRerun } from '../api';
import {
  agoText,
  berlinNow,
  blockTime,
  dateText,
  isFree,
  lengthText,
  mondayOf,
  nextDate,
  nextFree,
  nextOnAir,
  planAt,
  playsInWeek,
  playsLine,
  playsTimes,
  slotRepeats,
  takenBy,
  timesIn,
  weekBlocks,
} from '../components/playlists/weekPlan';

const MONDAY = '2026-12-14';
const slot = (id: number, playlist_id: number, days: number[], start: string, end: string) =>
  ({ id, playlist_id, days, start, end, every: 1, week: null, cut: false }) as PlaylistSlot;
/** The same time with a rhythm: once (0) or every 2 or 4 weeks from the week of `week`. */
const every = (s: PlaylistSlot, n: 0 | 2 | 4, week: string): PlaylistSlot => ({
  ...s,
  every: n,
  week,
});
const playlist = (id: number, name: string, extra: Partial<Playlist> = {}) =>
  ({ id, name, tracks: 5, standard: false, ...extra }) as Playlist;

const DUB = playlist(1, 'Dub');
const HOUSE = playlist(2, 'House', { standard: true });
const at = (day: number, time: string) => {
  const [h, m] = time.split(':').map(Number);
  return { date: `2026-12-${13 + day}`, minute: (day - 1) * 1440 + h * 60 + m };
};
/** "plan 18:00–22:00" per block of a day. */
const day = (blocks: ReturnType<typeof weekBlocks>, i: number) =>
  blocks[i].map((b) => `${b.kind} ${blockTime(b)}`);

describe('weekPlan', () => {
  it('knows the week and the clock in Berlin', () => {
    expect(mondayOf('2026-12-16')).toBe(MONDAY);
    expect(mondayOf(MONDAY)).toBe(MONDAY);
    expect(mondayOf('2026-12-20')).toBe(MONDAY);
    // 23:30 UTC on Sunday is Monday 00:30 in Berlin.
    expect(berlinNow(Date.parse('2026-12-13T23:30:00Z'))).toEqual({ date: MONDAY, minute: 30 });
  });

  it('fills every day without gaps and shows a time after midnight on both days', () => {
    const week = weekBlocks(
      MONDAY,
      [slot(1, 1, [3], '18:00', '22:00'), slot(2, 1, [7], '22:00', '02:00')],
      []
    );
    expect(day(week, 1)).toEqual(['standard 00:00–00:00']);
    expect(day(week, 2)).toEqual([
      'standard 00:00–18:00',
      'plan 18:00–22:00',
      'standard 22:00–00:00',
    ]);
    // Sunday night goes on in the first hours of Monday.
    expect(day(week, 6)).toEqual(['standard 00:00–22:00', 'plan 22:00–00:00']);
    expect(day(week, 0)).toEqual(['plan 00:00–02:00', 'standard 02:00–00:00']);
  });

  it('plans a time for one week only in that week', () => {
    const once = every(slot(1, 1, [7], '23:00', '01:00'), 0, MONDAY);
    expect(day(weekBlocks(MONDAY, [once], []), 6)).toEqual([
      'standard 00:00–23:00',
      'plan 23:00–00:00',
    ]);
    expect(day(weekBlocks('2026-12-21', [once], []), 0)).toEqual([
      'plan 00:00–01:00',
      'standard 01:00–00:00',
    ]);
    expect(day(weekBlocks('2026-12-21', [once], []), 6)).toEqual(['standard 00:00–00:00']);
  });

  it('puts a rerun before a playlist, and a rerun time where no playlist is planned', () => {
    const rerun = { date: '2026-12-15', start_time: '14:00', end_time: '16:00' } as WeekRerun;
    const times = [
      { id: 1, days: [1, 2, 3, 4, 5, 6, 7], start: '13:00', end: '17:00', kind: 'day' },
      { id: 2, days: [7], start: '23:00', end: '02:00', kind: 'night' },
    ] as RerunTime[];
    const week = weekBlocks(MONDAY, [slot(1, 1, [2], '12:00', '15:00')], [], [rerun], times);
    expect(day(week, 1)).toEqual([
      'standard 00:00–12:00',
      'plan 12:00–14:00',
      'rerun 14:00–16:00',
      'rerunTime 16:00–17:00',
      'standard 17:00–00:00',
    ]);
    // Sunday's night rerun time goes on in the first hours of Monday.
    expect(day(week, 0)).toEqual([
      'rerunTime 00:00–02:00',
      'standard 02:00–13:00',
      'rerunTime 13:00–17:00',
      'standard 17:00–00:00',
    ]);
  });

  it('puts a booked show first: the playlist goes on after it', () => {
    const shows = [
      { date: '2026-12-16', start_time: '19:00', end_time: '20:00', name: 'WLB' },
      { date: '2026-12-13', start_time: '23:00', end_time: '01:00', name: 'Night' },
    ];
    const week = weekBlocks(MONDAY, [slot(1, 1, [3], '18:00', '22:00')], shows);
    expect(day(week, 2)).toEqual([
      'standard 00:00–18:00',
      'plan 18:00–19:00',
      'show 19:00–20:00',
      'plan 20:00–22:00',
      'standard 22:00–00:00',
    ]);
    expect(day(week, 0)).toEqual(['show 00:00–01:00', 'standard 01:00–00:00']);
  });

  it('says what plays now and which playlist is next', () => {
    const slots = [slot(1, 1, [3], '18:00', '22:00'), slot(2, 1, [1], '00:00', '08:00')];
    const now = planAt(at(3, '20:24'), slots, [DUB, HOUSE]);
    expect(now.playlist?.name).toBe('Dub');
    expect(now.next).toEqual({ playlist: HOUSE, from: '22:00' });
    expect(planAt(at(3, '23:00'), slots, [DUB, HOUSE])).toEqual({ playlist: HOUSE, next: null });
    // Sunday evening looks into the next week.
    expect(planAt(at(7, '20:00'), slots, [DUB, HOUSE]).next).toEqual({
      playlist: DUB,
      from: '00:00',
    });
    // A playlist without tracks is skipped.
    const empty = planAt(at(3, '20:24'), slots, [{ ...DUB, tracks: 0 }, HOUSE]);
    expect(empty).toEqual({ playlist: HOUSE, next: null });
    expect(planAt(at(3, '20:24'), slots, [])).toEqual({ playlist: null, next: null });
  });

  it('finds times that overlap, also over midnight and over the end of the week', () => {
    const slots = [slot(1, 1, [3], '18:00', '22:00'), slot(2, 2, [7], '22:00', '02:00')];
    const free = (d: PlaylistSlot) => takenBy(d, slots)?.when ?? null;
    expect(free(slot(0, 2, [2, 3], '21:00', '23:00'))).toBe('Mi 18:00–22:00');
    expect(free(slot(0, 2, [3], '22:00', '23:00'))).toBeNull();
    expect(free(slot(0, 1, [1], '01:00', '03:00'))).toBe('So 22:00–02:00');
    expect(free(slot(0, 1, [2], '20:00', '20:00'))).toBe('Mi 18:00–22:00');
    // Itself does not count, and two single weeks only clash when they touch.
    expect(free(slot(1, 1, [3], '17:00', '23:00'))).toBeNull();
    const once = (week: string) => every(slot(9, 1, [4], '10:00', '12:00'), 0, week);
    expect(takenBy({ ...once(MONDAY), id: 0 }, [once(MONDAY)])?.when).toBe('Do 10:00–12:00');
    expect(takenBy({ ...once(MONDAY), id: 0 }, [once('2026-12-21')])).toBeNull();
  });

  it('plays a time with a rhythm only in its weeks, from its first week on', () => {
    const two = every(slot(1, 1, [1], '10:00', '12:00'), 2, '2026-12-21');
    const weeks = ['2026-12-14', '2026-12-21', '2026-12-28', '2027-01-04', '2027-01-18'];
    expect(weeks.map((w) => playsInWeek(two, w))).toEqual([false, true, false, true, true]);
    const four = every(two, 4, '2026-12-21');
    expect(weeks.map((w) => playsInWeek(four, w))).toEqual([false, true, false, false, true]);
    expect(day(weekBlocks('2026-12-28', [two], []), 0)).toEqual(['standard 00:00–00:00']);
    expect(timesIn('2026-12-21', [two, slot(2, 1, [3, 5], '18:00', '22:00')], 1)).toBe(3);
    expect(timesIn('2026-12-28', [two], 1)).toBe(0);
  });

  it('plays the rarer time first: the other one plays before and after it', () => {
    const weekly = slot(1, 1, [1], '10:00', '16:00');
    const two = every(slot(2, 2, [1], '12:00', '14:00'), 2, MONDAY);
    const once = every(slot(3, 3, [1], '13:00', '15:00'), 0, MONDAY);
    const names = (week: string, slots: PlaylistSlot[]) =>
      weekBlocks(week, slots, [])[0].map((b) => `${b.slot?.id ?? '-'} ${blockTime(b)}`);
    expect(names(MONDAY, [weekly, two])).toEqual([
      '- 00:00–10:00',
      '1 10:00–12:00',
      '2 12:00–14:00',
      '1 14:00–16:00',
      '- 16:00–00:00',
    ]);
    // Once goes before every 2 weeks, every 2 weeks before every week.
    expect(names(MONDAY, [weekly, two, once])).toEqual([
      '- 00:00–10:00',
      '1 10:00–12:00',
      '2 12:00–13:00',
      '3 13:00–15:00',
      '1 15:00–16:00',
      '- 16:00–00:00',
    ]);
    // In the weeks between, the weekly time plays whole.
    expect(names('2026-12-21', [weekly, two, once])).toEqual([
      '- 00:00–10:00',
      '1 10:00–16:00',
      '- 16:00–00:00',
    ]);
    const lists = [DUB, playlist(3, 'Jazz'), HOUSE];
    expect(planAt(at(1, '12:30'), [weekly, two], lists).playlist?.name).toBe('House');
    expect(planAt(at(1, '13:30'), [weekly, two, once], lists).playlist?.name).toBe('Jazz');
  });

  it('only clashes with a time of the same rhythm on the same date', () => {
    const weekly = slot(1, 1, [1], '10:00', '12:00');
    const clash = (d: PlaylistSlot, slots: PlaylistSlot[]) => takenBy(d, slots)?.when ?? null;
    // A rarer time is no clash.
    expect(clash(every(slot(0, 2, [1], '11:00', '13:00'), 2, MONDAY), [weekly])).toBeNull();
    expect(clash(every(slot(0, 2, [1], '11:00', '13:00'), 0, MONDAY), [weekly])).toBeNull();
    // Every 2 weeks: the same weeks clash, the weeks between do not.
    const two = every(slot(2, 2, [1], '10:00', '12:00'), 2, MONDAY);
    const other = (week: string) => every(slot(0, 3, [1], '11:00', '12:00'), 2, week);
    expect(clash(other('2026-12-28'), [two])).toBe('Mo 10:00–12:00');
    expect(clash(other('2026-12-21'), [two])).toBeNull();
    // Every 4 weeks: 8 weeks later is the same date.
    const four = { ...two, every: 4 as const };
    expect(clash({ ...other('2027-02-08'), every: 4 }, [four])).toBe('Mo 10:00–12:00');
    expect(clash({ ...other('2026-12-28'), every: 4 }, [four])).toBeNull();
    // Sunday night into Monday, every 2 weeks: the next week's Monday.
    const night = every(slot(4, 2, [7], '23:00', '02:00'), 2, MONDAY);
    expect(clash(every(slot(0, 3, [1], '01:00', '03:00'), 2, '2026-12-21'), [night])).toBe(
      'So 23:00–02:00'
    );
    expect(clash(every(slot(0, 3, [1], '01:00', '03:00'), 2, MONDAY), [night])).toBeNull();
  });

  it('finds the next free date of a time, after the rarer times and the shows', () => {
    const now = at(3, '20:24'); // Mi 16 Dec
    expect(nextDate(1, 12 * 60, now)).toBe('2026-12-21');
    expect(nextDate(3, 21 * 60, now)).toBe('2026-12-16');
    expect(nextDate(3, 20 * 60, now)).toBe('2026-12-23');
    // From the start of a clicked day: a time at 00:00 is that day.
    expect(nextDate(6, 0, { date: '2026-12-19', minute: 0 })).toBe('2026-12-19');
    const jazz = every(slot(1, 2, [1], '12:00', '15:00'), 2, '2026-12-21');
    const shows = [{ date: '2026-12-28', start_time: '14:00', end_time: '16:00', name: 'Show' }];
    // 21 Dec Jazz, 28 Dec a show, 4 Jan Jazz, 11 Jan free.
    expect(nextFree(1, 12 * 60, 180, [jazz], shows, now)).toBe('2027-01-11');
    // Its own time is not free: it plays there already.
    expect(isFree('2026-12-21', 12 * 60, 180, [jazz], [])).toBe(false);
    // Every week: nothing free in the next 8 weeks.
    expect(nextFree(1, 12 * 60, 180, [{ ...jazz, every: 1, week: null }], [], now)).toBeNull();
    // A time past midnight on Sunday looks into Monday.
    const monday = slot(2, 2, [1], '00:00', '01:00');
    expect(isFree('2026-12-20', 23 * 60, 120, [monday], [])).toBe(false);
  });

  it('says when a playlist plays next, not the part after midnight', () => {
    const slots = [slot(1, 1, [3], '22:00', '02:00'), slot(2, 1, [5], '20:00', '00:00')];
    const next = nextOnAir(1, at(3, '22:30'), slots, []);
    expect(next && `${next.date} ${blockTime(next.block)}`).toBe('2026-12-18 20:00–00:00');
    const once = [every(slot(3, 1, [2], '10:00', '12:00'), 0, '2027-01-04')];
    expect(nextOnAir(1, at(3, '22:30'), once, [])?.date).toBe('2027-01-05');
    expect(nextOnAir(1, at(3, '22:30'), [], [])).toBeNull();
  });

  it('writes the texts of the cards', () => {
    const slots = [slot(2, 1, [5], '20:00', '00:00'), slot(1, 1, [3], '18:00', '22:00')];
    expect(playsLine(DUB, slots)).toBe('Mi 18:00, Fr 20:00');
    expect(playsTimes(DUB, slots)).toEqual(['Mi 18:00–22:00', 'Fr 20:00–00:00']);
    expect(playsLine(DUB, [slot(3, 1, [1, 2, 3, 4, 5, 6, 7], '00:00', '08:00')])).toBe(
      'Every day 00:00'
    );
    expect(playsLine(HOUSE, slots)).toBe('When nothing is planned');
    expect(playsLine(DUB, [])).toBe('Not planned');
    expect(slotRepeats(every(slots[0], 0, MONDAY))).toBe('Only once, week of Mo 14.12.');
    expect(slotRepeats(every(slots[0], 4, MONDAY))).toBe('Every 4 weeks');
    expect(dateText('2026-12-21')).toBe('Mo 21 Dec');
    expect(dateText('2027-01-03')).toBe('So 3 Jan');
    expect([56, 59.7, 2880, 7500, 7199].map(lengthText)).toEqual([
      '56 s',
      '1 min',
      '48 min',
      '2 h 05 min',
      '2 h 00 min',
    ]);
  });

  it('says when a track played, in Berlin time', () => {
    const now = Date.parse('2026-12-16T19:24:00Z');
    expect(agoText('2026-12-16T07:12:00Z', now)).toBe('Today, 08:12');
    // SQLite's UTC text, as added_at comes.
    expect(agoText('2026-12-15 10:00:00', now)).toBe('Yesterday, 11:00');
    expect(agoText('2026-12-11T20:00:00Z', now)).toBe('5 days ago');
    expect(agoText('2026-11-20T20:00:00Z', now)).toBe('3 weeks ago');
    expect(agoText('2026-09-01T10:00:00Z', now)).toBe('3 months ago');
  });
});
