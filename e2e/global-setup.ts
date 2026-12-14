// Before the run: make the fake mic's tone, the uploaded set and a Show cover, and hold
// staging so no deploy lands mid-show (a hold someone else set stays theirs).
import { execFileSync } from 'node:child_process';
import { COVER_PNG, RUN, SET_MP3, TONE_WAV, staging } from './lib/staging';

export function tone(frequency: number, seconds: number, out: string, codec: string[]): void {
  execFileSync('ffmpeg', [
    ...['-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi'],
    ...['-i', `sine=frequency=${frequency}:sample_rate=48000:duration=${seconds}`],
    ...['-ac', '2', ...codec, out],
  ]);
}

export default function globalSetup(): void {
  // Chromium loops the file as its fake microphone.
  tone(440, 10, TONE_WAV, []);
  tone(440, 70, SET_MP3, ['-c:a', 'libmp3lame', '-b:a', '128k']);
  execFileSync('ffmpeg', [
    ...['-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi'],
    ...['-i', 'color=c=0x7ea2ff:s=600x600', '-frames:v', '1', COVER_PNG],
  ]);
  console.log(staging(`e2e-hold ${RUN}`));
}
