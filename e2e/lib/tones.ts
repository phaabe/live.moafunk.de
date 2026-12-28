// Which tone a recording has, second by second. A test show that plays another
// tone in each stretch can prove what a file holds, and in which order.
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

const RATE = 8000;
/** 16-bit full scale is 32768: quieter than this is no tone (about -50 dB). */
const SILENCE = 100;
/** The measured tone may be this far off. */
const TOLERANCE_HZ = 10;

/** The tone of each second of mono 16-bit samples in Hz, 0 for silence. */
export function toneOfEachSecond(samples: Int16Array): number[] {
  const tones: number[] = [];
  for (let from = 0; from + RATE <= samples.length; from += RATE) {
    const second = samples.subarray(from, from + RATE);
    const loudness = Math.sqrt(second.reduce((sum, s) => sum + s * s, 0) / RATE);
    let rises = 0;
    for (let i = 1; i < RATE; i++) if (second[i - 1] < 0 && second[i] >= 0) rises++;
    tones.push(loudness < SILENCE ? 0 : rises);
  }
  return tones;
}

export interface Stretch {
  hz: number;
  seconds: number;
}

/**
 * The runs of the same tone, in order. A second that has none of the tones in
 * `expected` (silence, a crossfade, a cut) gets `hz` 0.
 */
export function stretches(tones: number[], expected: number[]): Stretch[] {
  const runs: Stretch[] = [];
  for (const tone of tones) {
    const hz = expected.find((e) => Math.abs(e - tone) <= TOLERANCE_HZ) ?? 0;
    const last = runs.at(-1);
    if (last?.hz === hz) last.seconds++;
    else runs.push({ hz, seconds: 1 });
  }
  return runs;
}

/** The runs of tones in the whole file at `url`. */
export async function hearFile(url: string, expected: number[]): Promise<Stretch[]> {
  const { stdout, stderr } = await promisify(execFile)(
    'ffmpeg',
    ['-hide_banner', '-loglevel', 'error', '-i', url].concat([
      '-ac',
      '1',
      '-ar',
      String(RATE),
      '-f',
      's16le',
      '-',
    ]),
    { encoding: 'buffer', maxBuffer: 256 * 1024 * 1024, timeout: 120_000 }
  );
  // A file that breaks in the middle still ends with exit code 0.
  if (stderr.length) throw new Error(`ffmpeg: ${stderr.toString().slice(0, 500)}`);
  const samples = new Int16Array(new Uint8Array(stdout).buffer);
  return stretches(toneOfEachSecond(samples), expected);
}
