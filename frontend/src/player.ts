import flvjs from 'flv.js';
import { config } from './config';
import { episodeDay } from './admin/episodeRow';
import { isIOSDevice, type StreamStatus } from './streamDetector';

let video: HTMLMediaElement | null = null;
let btn: HTMLElement | null = null;
/** Something plays: a show or the playlist. */
let isOn = false;
let flvPlayer: ReturnType<typeof flvjs.createPlayer> | null = null;
/** HLS failed once: use MP3 until the page is loaded again. */
let hlsFailed = false;

/**
 * Initializes the appropriate video player based on platform
 */
export function initializePlayer(): void {
  if (config.stream.icecast) {
    // Icecast mode (#176): one MP3 mount via native <audio> on every platform.
    // iPhones and iPads get HLS instead when it is set: iOS sometimes stops a
    // long MP3 download. On an HLS error they switch to MP3 for this session.
    const audio = document.getElementById('player') as HTMLMediaElement | null;
    video = audio;
    if (!audio) return;
    const hls =
      !hlsFailed &&
      !!config.stream.hlsLive &&
      isIOSDevice() &&
      audio.canPlayType('application/vnd.apple.mpegurl') !== '';
    console.log(`Icecast mode - using native <audio> ${hls ? 'HLS' : 'MP3'} player`);
    audio.onerror = () => {
      if (!hls || hlsFailed) {
        console.log('Icecast stream error - stream may be offline');
        return;
      }
      console.log('HLS stream error - switching to MP3');
      hlsFailed = true;
      // The play button, not audio.paused: an error does not pause the element.
      const wasPlaying = !!document.getElementById('btn-play')?.className.includes('btn-pause');
      audio.src = config.stream.icecast;
      if (wasPlaying) void audio.play();
    };
    audio.src = hls ? config.stream.hlsLive : config.stream.icecast;
    return;
  }

  if (isIOSDevice()) {
    console.log('Detected iOS - using native HLS player');
    video = document.getElementById('player') as HTMLMediaElement;

    // Add error handler for iOS HLS
    if (video) {
      video.addEventListener('error', () => {
        console.log('HLS stream error - stream may be offline');
      });
      // Set the HLS source explicitly (re-applies on restart)
      video.src = config.stream.hls;
    }
  } else if (flvjs.isSupported()) {
    console.log('flv.js is supported - using FLV player');
    const videoElement = document.getElementById('videoElement') as HTMLMediaElement;
    video = videoElement;

    try {
      flvPlayer = flvjs.createPlayer({
        type: 'flv',
        url: config.stream.flv,
      });

      // Add error handlers
      flvPlayer.on('error', (...args: unknown[]) => {
        console.log('FLV player error:', args);
        console.log('Stream may be offline - this is normal when not broadcasting');
      });

      flvPlayer.attachMediaElement(videoElement);
      flvPlayer.load();
    } catch (error) {
      console.log('Error initializing FLV player:', error);
    }
  } else {
    console.log(`Platform ${navigator.platform} not supported for streaming!`);
  }
}

/**
 * Destroy the current player instance to free resources.
 * Call before restartPlayer() on live→offline transitions.
 */
export function destroyPlayer(): void {
  // Reset play button
  btn = document.getElementById('btn-play');
  if (btn) btn.className = 'btn';

  if (flvPlayer) {
    try {
      flvPlayer.pause();
      flvPlayer.unload();
      flvPlayer.destroy();
    } catch (e) {
      console.log('Error destroying FLV player:', e);
    }
    flvPlayer = null;
  }

  if (video) {
    video.pause();
    // For HLS (iOS) and Icecast (<audio>), clear the source so we don't hold
    // the connection / play dead air after the show ends.
    if (isIOSDevice() || config.stream.icecast) {
      video.removeAttribute('src');
      video.load();
    }
  }
}

/**
 * Create a fresh player instance. Use on offline→live transitions
 * to avoid stale FLV.js buffer state.
 */
export function restartPlayer(): void {
  destroyPlayer();
  initializePlayer();
}

/** One line of the small text under the status. */
function line(text: string, tag: 'span' | 'b' = 'span'): Node[] {
  const el = document.createElement(tag);
  el.textContent = text;
  return [el, document.createElement('br')];
}

/**
 * Updates the status text: live, playlist (track and next show) or off air.
 * Track and show names come from uploads and forms, so they are set as text.
 */
export function updateLiveStatus({ active, playlist, next_show }: StreamStatus): void {
  isOn = !!active || !!playlist;
  const statusElement = document.querySelector('#status');
  if (!statusElement) return;

  if (active) {
    statusElement.textContent = 'Live now';
  } else if (playlist) {
    const small = document.createElement('span');
    small.style.fontSize = '13pt';
    if (playlist.title) small.append(...line(playlist.title, 'b'));
    if (playlist.artist) small.append(...line(playlist.artist));
    if (next_show) {
      small.append(
        document.createElement('br'),
        ...line('Next live show:'),
        ...line(next_show.name),
        ...line(`${episodeDay(next_show.date)} ${next_show.start_time}`)
      );
    }
    statusElement.replaceChildren('Playlist', document.createElement('br'), small);
  } else {
    statusElement.innerHTML =
      'Off air<br/><span style="font-size:13pt;">(we announce shows via Tele- and Instagram)</span>';
  }
}

/**
 * Toggles play/pause state
 */
export function play(): void {
  btn = document.getElementById('btn-play');
  if (!btn || !video) return;

  const playing = btn.className.includes('btn-pause');

  if (playing) {
    video.pause();
    btn.className = 'btn';
  } else {
    if (isOn) {
      video.play();
      btn.className = 'btn btn-pause';
    }
  }
}

// Make play function globally available for onclick handler
(window as unknown as Window & { play: typeof play }).play = play;
