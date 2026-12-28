import { computed, onMounted, onUnmounted, ref } from 'vue';
import { playlistsApi, type PlaylistsInfo } from '../api';
import { berlinNow, planAt } from '../components/playlists/weekPlan';
import { useFlash } from './useFlash';

const POLL_MS = 5000;

/** What the Playlists pages show: loaded again every few seconds and after every change.
 * Without `enabled` (no playlists on the server) only the Berlin clock runs. */
export function usePlaylists({ enabled = true } = {}) {
  const flash = useFlash();
  const info = ref<PlaylistsInfo | null>(null);
  const error = ref<string | null>(null);
  const now = ref(Date.now());
  let loadedAt = Date.now();
  let changes = 0;
  /** Only the answer of the latest request counts: an older one would undo a switch. */
  let latest = 0;

  async function load() {
    const mine = ++latest;
    try {
      const next = await playlistsApi.info();
      if (mine !== latest) return;
      info.value = next;
      loadedAt = now.value = Date.now();
      error.value = null;
    } catch (e) {
      if (mine !== latest) return;
      console.error('Failed to load the playlists:', e);
      // With a list on the page the next request may work again.
      if (!info.value) error.value = 'Could not load the playlists.';
    }
  }

  /** Run a change; `show` shows it at once. True when it worked. */
  async function change(run: () => Promise<unknown>, show?: () => void): Promise<boolean> {
    changes++;
    latest++;
    show?.();
    try {
      await run();
      return true;
    } catch (e) {
      flash.error(e instanceof Error ? e.message : 'That did not work.', 8000);
      return false;
    } finally {
      changes--;
      if (!changes) await load();
    }
  }

  const berlin = computed(() => berlinNow(now.value));
  const plan = computed(() =>
    info.value
      ? planAt(berlin.value, info.value.slots, info.value.playlists)
      : { playlist: null, next: null }
  );
  /** Seconds into the track. */
  const elapsed = computed(() => {
    const track = info.value?.now;
    return track
      ? Math.min(track.duration, track.elapsed + Math.floor((now.value - loadedAt) / 1000))
      : 0;
  });
  /** False while the playlists are down: everything that changes something is grey. */
  const canChange = computed(() => info.value?.state === 'ok');

  let poll: ReturnType<typeof setInterval>;
  let tick: ReturnType<typeof setInterval>;
  onMounted(() => {
    if (enabled) {
      void load();
      poll = setInterval(() => {
        if (!changes && !document.hidden) void load();
      }, POLL_MS);
    }
    tick = setInterval(() => (now.value = Date.now()), 1000);
  });
  onUnmounted(() => {
    clearInterval(poll);
    clearInterval(tick);
  });

  return { info, error, load, change, berlin, plan, elapsed, canChange };
}
