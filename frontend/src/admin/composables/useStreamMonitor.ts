import { ref, shallowRef, onUnmounted, watch } from 'vue';
import { useSpectrum } from './useSpectrum';

/** On Air tries a failed stream again after this long. */
export const MONITOR_RETRY_MS = 5000;

export interface StreamMonitorOptions {
  /**
   * Start at once and muted (On Air): the spectrum shows what listeners hear,
   * nothing is heard until unmute. A failed stream is tried again.
   */
  autoStart?: boolean;
}

/**
 * Broadcaster self-monitoring (#175) + stream spectrum (#274): plays an
 * Icecast mount through a Web-Audio graph so the host can hear AND see what
 * listeners receive. StreamPreviewPlayer (the `/test` mount) plays only on a
 * click. On Air's audio card (the public mount, #1053) starts it muted.
 *
 * Graph: element → analyser → output gain → speakers. The output gain does
 * the monitor volume and mute, after the analyser, so a muted stream still
 * has a spectrum.
 *
 * CORS: reading spectrum data from a cross-origin stream requires
 * `Access-Control-Allow-Origin` on the mount. We try CORS mode first
 * (crossorigin=anonymous + MediaElementSource). If the mount lacks the header
 * the CORS load errors out, and we rebuild a plain element without the graph
 * — audible preview, flat spectrum, visible hint. (A MediaElementSource is
 * permanent for its element, so the fallback needs a fresh element — that's
 * why the <audio> is created programmatically.)
 */
export function useStreamMonitor(
  src: () => string,
  initialVolume = 70,
  options: StreamMonitorOptions = {}
) {
  const playing = ref(false);
  const starting = ref(false);
  /** Monitor volume in % — what the host hears only; listeners are unaffected. */
  const monitorVolume = ref(initialVolume);
  /** Plays without sound; the spectrum still shows. */
  const muted = ref(!!options.autoStart);
  /** True when CORS mode failed and we fell back to plain (no-spectrum) playback. */
  const corsBlocked = ref(false);
  const playError = ref<string | null>(null);

  const analyser = shallowRef<AnalyserNode | null>(null);
  const { bands } = useSpectrum(analyser);

  let el: HTMLAudioElement | null = null;
  let audioContext: AudioContext | null = null;
  let sourceNode: MediaElementAudioSourceNode | null = null;
  let output: GainNode | null = null;
  let retry: ReturnType<typeof setTimeout> | null = null;
  let disposed = false;

  function applyVolume() {
    if (output) output.gain.value = muted.value ? 0 : monitorVolume.value / 100;
    else if (el) {
      el.volume = monitorVolume.value / 100;
      el.muted = muted.value;
    }
  }

  function teardownElement() {
    if (el) {
      el.onerror = null;
      el.onended = null;
      el.pause();
      el.removeAttribute('src');
      el.load();
      el = null;
    }
    for (const node of [sourceNode, analyser.value, output]) node?.disconnect();
    sourceNode = null;
    analyser.value = null;
    output = null;
  }

  /** On Air: the stream failed or ended; try again in a moment. */
  function retryLater() {
    if (!options.autoStart || disposed || retry) return;
    retry = setTimeout(() => {
      retry = null;
      if (!playing.value) void toggle();
    }, MONITOR_RETRY_MS);
  }

  function failed() {
    playError.value = 'Could not play the relay stream.';
    playing.value = false;
    retryLater();
  }

  async function startPlayback(withCors: boolean): Promise<void> {
    teardownElement();
    playError.value = null;

    const url = src();
    const audio = new Audio();
    el = audio;
    audio.preload = 'none';
    if (withCors) audio.crossOrigin = 'anonymous';
    // Cache-bust so a stop→start rejoins the live edge instead of a stale buffer.
    audio.src = url + (url.includes('?') ? '&' : '?') + '_=' + Date.now();

    audio.onerror = () => {
      if (withCors) {
        // Most likely a missing Access-Control-Allow-Origin on the mount.
        console.warn('[StreamPreview] CORS load failed — falling back to plain playback');
        corsBlocked.value = true;
        startPlayback(false).catch(failed);
      } else {
        failed();
      }
    };
    audio.onended = failed;

    if (withCors) {
      try {
        audioContext = audioContext ?? new AudioContext();
        if (audioContext.state === 'suspended') await audioContext.resume();
        sourceNode = audioContext.createMediaElementSource(audio);
        const node = audioContext.createAnalyser();
        node.fftSize = 2048;
        node.smoothingTimeConstant = 0.75;
        output = audioContext.createGain();
        sourceNode.connect(node);
        node.connect(output);
        output.connect(audioContext.destination);
        analyser.value = node;
      } catch (e) {
        console.warn('[StreamPreview] Web-Audio graph failed, plain playback only:', e);
        corsBlocked.value = true;
      }
    }

    applyVolume();
    await audio.play();
    playing.value = true;
    // Clear any error a raced CORS attempt set before this (fallback) play won.
    playError.value = null;
  }

  async function toggle() {
    if (starting.value) return;
    if (playing.value) {
      teardownElement();
      playing.value = false;
      playError.value = null;
      return;
    }
    starting.value = true;
    try {
      await startPlayback(!corsBlocked.value);
    } catch (e) {
      if (options.autoStart && e instanceof DOMException && e.name === 'NotAllowedError') {
        // The browser plays only after a click on the page (a reload, for example).
        teardownElement();
        startOnGesture();
      } else if (!playing.value && !corsBlocked.value) {
        // A CORS failure usually surfaces via onerror (handled above); anything
        // else lands here.
        playError.value = e instanceof Error ? e.message : 'Could not play the relay stream.';
        retryLater();
      }
    } finally {
      starting.value = false;
    }
  }

  let stopWaiting: (() => void) | null = null;
  function startOnGesture() {
    if (stopWaiting) return;
    const go = () => {
      stopWaiting?.();
      if (!disposed && !playing.value) void toggle();
    };
    stopWaiting = () => {
      window.removeEventListener('pointerdown', go, true);
      window.removeEventListener('keydown', go, true);
      stopWaiting = null;
    };
    window.addEventListener('pointerdown', go, true);
    window.addEventListener('keydown', go, true);
  }

  watch([monitorVolume, muted], applyVolume);

  if (options.autoStart) {
    // Firefox before 120 has no userActivation: just try (toggle waits for a click if refused).
    if (navigator.userActivation?.hasBeenActive ?? true) void toggle();
    else startOnGesture();
  }

  onUnmounted(() => {
    disposed = true;
    stopWaiting?.();
    if (retry) clearTimeout(retry);
    teardownElement();
    if (audioContext) {
      audioContext.close();
      audioContext = null;
    }
  });

  return { playing, starting, monitorVolume, muted, corsBlocked, playError, bands, toggle };
}
