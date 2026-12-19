import { describe, expect, it } from 'vitest';
import {
  firstLength,
  hoursText,
  lengths,
  markParts,
  snapHour,
  spanText,
} from '../components/timetable/plan';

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
});
