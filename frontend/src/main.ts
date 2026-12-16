import { config } from './config';
import { checkStreamStatus, fetchStreamStatus, type StreamStatus } from './streamDetector';
import { updateLiveStatus, destroyPlayer, restartPlayer } from './player';
import { startVersionWatcher } from './versionWatcher';

// Pull stale clients onto the latest deploy without a manual refresh, but never
// reload while audio is actively playing (would cut a live show). Runs on every
// public page load.
const isAudioPlaying = (): boolean =>
  ['player', 'videoElement'].some((id) => {
    const el = document.getElementById(id) as HTMLMediaElement | null;
    return !!el && !el.paused && !el.ended && el.readyState > 2;
  });
startVersionWatcher({ isPlaying: isAudioPlaying });

// What listeners hear: in Icecast mode the mount is always up (mksafe), so ask
// the backend's authoritative on-air endpoint; otherwise HEAD-poll the NMS HLS mount.
const getStatus = async (): Promise<StreamStatus | null> =>
  config.stream.statusUrl
    ? fetchStreamStatus(config.stream.statusUrl)
    : { active: await checkStreamStatus(config.stream.hls) };

// Only initialize if we're on a page with a player
const hasPlayer = document.getElementById('player') || document.getElementById('videoElement');

if (hasPlayer) {
  // A show and the playlist come from the same stream, so the player keeps
  // running when one follows the other.
  let wasOn = false;

  const apply = (status: StreamStatus) => {
    const on = !!status.active || !!status.playlist;
    updateLiveStatus(status);
    if (on && !wasOn) restartPlayer();
    if (!on && wasOn) destroyPlayer();
    wasOn = on;
  };

  // No answer, or the server just started: leave the listener's audio alone.
  const known = (status: StreamStatus | null): status is StreamStatus =>
    !!status && (!!status.active || status.playlist?.state !== 'starting');

  getStatus().then((status) => apply(known(status) ? status : {}));

  // Poll stream status every 8 seconds to detect on-air and track changes
  setInterval(async () => {
    const status = await getStatus();
    if (known(status)) apply(status);
  }, 8000);
}

// Emoji explosion effect for logo
function getRandomEmoji(): string {
  const random = Math.random();
  if (random < 0.7) return '💕'; // 70% pink hearts
  if (random < 0.75) return '❤️'; // 5% red heart
  return '🛸'; // 25% UFO
}

function createFlyingEmoji(x: number, y: number) {
  const emoji = document.createElement('div');
  emoji.textContent = getRandomEmoji();
  emoji.style.position = 'fixed';
  emoji.style.left = `${x}px`;
  emoji.style.top = `${y}px`;
  emoji.style.fontSize = '24px';
  emoji.style.pointerEvents = 'none';
  emoji.style.zIndex = '9999';
  emoji.style.userSelect = 'none';

  document.body.appendChild(emoji);

  // Random direction and distance
  const angle = Math.random() * Math.PI * 2;
  const distance = 100 + Math.random() * 150;
  const endX = x + Math.cos(angle) * distance;
  const endY = y + Math.sin(angle) * distance;

  // Animate
  const duration = 1000 + Math.random() * 500;
  emoji.animate(
    [
      { transform: 'translate(0, 0) scale(1)', opacity: 1 },
      { transform: `translate(${endX - x}px, ${endY - y}px) scale(0.5)`, opacity: 0 },
    ],
    {
      duration,
      easing: 'cubic-bezier(0.25, 0.46, 0.45, 0.94)',
    }
  ).onfinish = () => emoji.remove();
}

// Add click handler to logo
const logo = document.querySelector('.logo') as HTMLElement;
if (logo) {
  logo.style.cursor = 'pointer';
  logo.addEventListener('click', (_e) => {
    const rect = logo.getBoundingClientRect();
    const centerX = rect.left + rect.width / 2;
    const centerY = rect.top + rect.height / 2;

    // Create multiple emojis
    const count = 5 + Math.floor(Math.random() * 6); // 5-10 emojis
    for (let i = 0; i < count; i++) {
      setTimeout(() => createFlyingEmoji(centerX, centerY), i * 50);
    }
  });
}
