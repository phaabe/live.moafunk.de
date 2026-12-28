import { describe, expect, it } from 'vitest';
import {
  aheadHour,
  draftAt,
  dragged,
  firstLength,
  hoursText,
  lengths,
  markParts,
  snapHour,
  spanned,
  spanText,
  timeOf,
  weekMinute,
  whenOf,
} from '../components/timetable/plan';
import { editOff, whenTag } from '../components/timetable/timeCard';
import type { Block } from '../components/playlists/weekPlan';
import { moveWarning } from '../promotion';

describe('Plan this hour helpers', () => {
  it('reads lengths as hours and minutes', () => {
    expect(hoursText(120)).toBe('2 h');
    expect(hoursText(90)).toBe('1 h 30 min');
    expect(hoursText(45)).toBe('45 min');
    expect(spanText(1380, 120)).toBe('23:00–01:00');
  });

  it('snaps a click to the full hour it is in, inside the free time', () => {
    // Free 18:00–24:00, click at 20:40.
    expect(snapHour(1080, 1440, 1240)).toBe(1200);
    // Free 18:30–24:00: a click at 18:40 marks 19:00, the first full hour.
    expect(snapHour(1110, 1440, 1120)).toBe(1140);
    // Free 18:00–20:30: a click at 20:10 marks 20:00, not past the end.
    expect(snapHour(1080, 1230, 1210)).toBe(1200);
    // Free 18:10–18:50 has no full hour: it starts at its own start.
    expect(snapHour(1090, 1130, 1100)).toBe(1090);
  });

  it('plans the first full hour ahead when the clicked hour has begun', () => {
    // Free 17:00–24:00, at 18:06: 17:00 has begun, 19:00 is the first hour ahead.
    expect(aheadHour(1020, 1440, 1086)).toBe(1140);
    // Right on the hour, that hour has not begun yet.
    expect(aheadHour(1020, 1440, 1080)).toBe(1080);
    // An hour still ahead stays.
    expect(aheadHour(1200, 1440, 1086)).toBe(1200);
    // Free until 19:00: no full hour is left, so the hour stays (and is over).
    expect(aheadHour(1020, 1140, 1086)).toBe(1020);
    // Another day: the whole day ahead (now < 0) or over (now past its end).
    expect(aheadHour(0, 1440, -300)).toBe(0);
    expect(aheadHour(0, 1440, 1440 + 300)).toBe(0);
  });

  it('offers full hours up to the free time, or until its end', () => {
    expect(lengths(240)).toEqual([60, 120, 180, 240]);
    expect(lengths(150)).toEqual([60, 120]);
    expect(lengths(150, true)).toEqual([60, 120, 150]);
    expect(lengths(120, true)).toEqual([60, 120]);
    expect(lengths(40)).toEqual([40]);
    expect(firstLength([60, 120, 180])).toBe(120);
    expect(firstLength([60, 90])).toBe(90);
    expect(firstLength([40])).toBe(40);
  });

  it('splits a mark past midnight into one part per day', () => {
    // Do 23:00 for 2 h.
    expect(markParts(3 * 1440 + 1380, 4 * 1440 + 60)).toEqual([
      { day: 3, from: 1380, to: 1440 },
      { day: 4, from: 0, to: 60 },
    ]);
    // Not past Sunday.
    expect(markParts(6 * 1440 + 1380, 7 * 1440 + 60)).toEqual([{ day: 6, from: 1380, to: 1440 }]);
  });

  it('drags a draft by whole days and hours, keeping its minutes', () => {
    // Do 18:30 for 2 h.
    const d = { start: 3 * 1440 + 1110, length: 120 };
    expect(dragged(d, null, 1, 2)).toEqual({ start: 4 * 1440 + 1230, length: 120 });
    // The top edge moves the start, the bottom one the end.
    expect(dragged(d, 'top', 5, -1)).toEqual({ start: 3 * 1440 + 1050, length: 180 });
    expect(dragged(d, 'bottom', 5, 3)).toEqual({ start: 3 * 1440 + 1110, length: 300 });
    // No length left, or out of the week: no move.
    expect(dragged(d, 'top', 0, 2)).toBeNull();
    expect(dragged(d, null, -4, 0)).toBeNull();
    expect(dragged(d, null, 4, 0)).toBeNull();
  });

  it('marks the full hours a drag from a free hour goes over', () => {
    // Down to 20:30 and up to 16:10 from 18:00; the hour itself at least.
    expect(spanned(1080, 1230)).toEqual({ from: 1080, to: 1260 });
    expect(spanned(1080, 970)).toEqual({ from: 960, to: 1140 });
    expect(spanned(1080, 1100)).toEqual({ from: 1080, to: 1140 });
    // Never out of the day.
    expect(spanned(60, -30)).toEqual({ from: 0, to: 120 });
    expect(spanned(1320, 1500)).toEqual({ from: 1320, to: 1440 });
  });

  it('reads week minutes as dates and clocks', () => {
    expect(weekMinute('2026-12-14', '2026-12-17', '18:30')).toBe(3 * 1440 + 1110);
    expect(weekMinute('2026-12-14', '2026-12-13', '23:00')).toBe(-60);
    expect(draftAt('2026-12-14', 3 * 1440 + 1110)).toEqual({ date: '2026-12-17', time: '18:30' });
    expect(draftAt('2026-12-14', -60)).toEqual({ date: '2026-12-13', time: '23:00' });
  });

  it('names the booked post times a move unsets', () => {
    const at = '2026-12-16T17:00:00Z';
    const post = (slot: 'pre' | 'onair' | 'post', state: string, scheduled_at: string | null) =>
      ({ slot, state, scheduled_at, sent_at: null }) as Parameters<typeof moveWarning>[0][0];
    expect(moveWarning([])).toEqual([]);
    // The on-air story and a time not booked stay out.
    expect(
      moveWarning([post('onair', 'armed', at), post('post', 'waiting_soundcloud', null)])
    ).toEqual([]);
    expect(moveWarning([post('pre', 'sent', at), post('post', 'pending_approval', at)])).toEqual([
      'Moving it unsets 1 booked Instagram time: Post-announcement Mi 16.12. · 18:00. The posts stay; book new times on the episode under Instagram.',
      'The pre-announcement already went out with the old date.',
    ]);
  });

  it('knows if an item is ahead, on now or over; a premiere cuts a playlist time', () => {
    const slot = {
      id: 1,
      playlist_id: 1,
      days: [3],
      start: '22:00',
      end: '02:00',
      every: 1 as const,
      week: null,
      cut: false,
      target: 'all' as const,
      variant_ids: [],
    };
    // Mi 22:00–Do 02:00: the part after midnight starts on Wednesday.
    const after: Block = { kind: 'plan', day: 3, from: 0, to: 120, slot };
    expect(timeOf(after, '2026-12-14')).toEqual({ start: 2 * 1440 + 1320, length: 240 });
    // A premiere at 23:00–24:00 cuts the first part to 22:00–23:00.
    const before: Block = { kind: 'plan', day: 2, from: 1320, to: 1380, slot };
    const at2330 = 2 * 1440 + 1410;
    expect(whenOf(before, '2026-12-14', at2330)).toBe('past');
    expect(whenOf(after, '2026-12-14', at2330)).toBe('ahead');
    expect(whenOf(after, '2026-12-14', 3 * 1440 + 30)).toBe('now');
    expect(whenOf(after, '2026-12-14', 3 * 1440 + 120)).toBe('past');
    expect(editOff(before, 'past', true)).toBe('Played. It can no longer be changed.');
    expect(editOff(after, 'now', true)).toBeNull();
    expect(editOff(after, 'ahead', false)).toBe(
      'Only people who may change playlists can change it.'
    );
  });

  it('names how far a time is', () => {
    expect(whenTag('ahead', '2026-12-16', '2026-12-16')).toBe('Today');
    expect(whenTag('ahead', '2026-12-17', '2026-12-16')).toBe('Tomorrow');
    expect(whenTag('ahead', '2026-12-20', '2026-12-16')).toBe('In 4 days');
    expect(whenTag('past', '2026-12-16', '2026-12-16')).toBe('Earlier today');
    expect(whenTag('past', '2026-12-15', '2026-12-16')).toBe('Yesterday');
    expect(whenTag('past', '2026-12-08', '2026-12-16')).toBe('Last week');
    expect(whenTag('past', '2026-11-25', '2026-12-16')).toBe('3 weeks ago');
  });
});
