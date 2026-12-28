// Unit tests of the tone check: generated samples, no browser and no staging.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { stretches, toneOfEachSecond } from './tones.ts';

const play = (...parts: [hz: number, seconds: number][]) =>
  Int16Array.from(
    parts.flatMap(([hz, seconds]) =>
      Array.from(
        { length: seconds * 8000 },
        (_, i) => 4000 * Math.sin((2 * Math.PI * hz * i) / 8000)
      )
    )
  );
const TONES = [440, 660, 880];

test('names the tones in the order they play', () => {
  const heard = stretches(toneOfEachSecond(play([440, 3], [660, 2], [880, 4])), TONES);
  assert.deepEqual(heard, [
    { hz: 440, seconds: 3 },
    { hz: 660, seconds: 2 },
    { hz: 880, seconds: 4 },
  ]);
});

test('silence and another tone are no expected tone', () => {
  const heard = stretches(toneOfEachSecond(play([440, 2], [0, 3], [500, 1], [440, 1])), TONES);
  assert.deepEqual(heard, [
    { hz: 440, seconds: 2 },
    { hz: 0, seconds: 4 },
    { hz: 440, seconds: 1 },
  ]);
});
