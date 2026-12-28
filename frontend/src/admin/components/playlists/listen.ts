import { ref } from 'vue';
import { playlistsApi } from '../../api';

// The listen buttons of tracks and jingles: one file at a time, in this
// browser only. The stream does not change.

/** The id of the track that plays here, or null. */
export const hearing = ref<number | null>(null);
let audio: HTMLAudioElement | null = null;

export function stopListening() {
  audio?.pause();
  audio = null;
  hearing.value = null;
}

/** Plays this track, or stops it when it already plays. */
export function listen(track: number) {
  const again = hearing.value === track;
  stopListening();
  if (again) return;
  const file = new Audio(playlistsApi.audioUrl(track));
  const done = () => {
    if (audio === file) stopListening();
  };
  file.addEventListener('ended', done);
  file.addEventListener('error', done);
  audio = file;
  hearing.value = track;
  file.play().catch(done);
}
