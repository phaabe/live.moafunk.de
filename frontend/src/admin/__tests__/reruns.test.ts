import { describe, expect, it } from 'vitest';
import type { RerunBrief } from '../api';
import { rerunLine, rerunText } from '../reruns';

const brief = (date: string, start_time: string, extra: Partial<RerunBrief> = {}): RerunBrief => ({
  date,
  start_time,
  state: 'planned',
  reason: null,
  ...extra,
});
const line = (reruns?: RerunBrief[]) => {
  const l = rerunLine(reruns);
  return l && [l.lead, ...l.parts.map((p) => (p.missed ? `!${p.text}` : p.text))].join(' | ');
};

describe('rerun line (flow rev 124)', () => {
  it('names planned reruns, then the aired ones, a missed one in orange', () => {
    const planned = [brief('2026-10-26', '13:00'), brief('2026-10-29', '00:00')];
    expect(line(planned)).toBe('Replays | Mo 26.10. 13:00 | Do 29.10. 00:00');
    expect(rerunText(planned)).toBe('Mo 26.10. 13:00 · Do 29.10. 00:00');

    const aired = planned.map((r) => ({ ...r, state: 'aired' as const }));
    expect(line(aired)).toBe('Aired again | Mo 26.10. 13:00 | Do 29.10. 00:00');
    expect(rerunText(aired)).toBe('Aired again Mo 26.10. 13:00 · Do 29.10. 00:00');

    const late = [aired[0], { ...planned[1], state: 'missed' as const, reason: 'late' as const }];
    expect(line(late)).toBe('Aired again | Mo 26.10. 13:00 | !Do 29.10. 00:00 missed');
    // One still ahead: the line still says Replays.
    expect(line([aired[0], planned[1]])).toBe('Replays | Mo 26.10. 13:00 | Do 29.10. 00:00');
  });

  it('says No replays · no recording when every one missed its file, and nothing without reruns', () => {
    const noFile = { state: 'missed' as const, reason: 'no_file' as const };
    expect(line([brief('2026-12-09', '00:00', noFile), brief('2026-12-12', '13:00', noFile)])).toBe(
      'No replays · no recording'
    );
    expect(line([])).toBeNull();
    expect(line(undefined)).toBeNull();
    expect(rerunText([])).toBe('None planned');
  });
});
