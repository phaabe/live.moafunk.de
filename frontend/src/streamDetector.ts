/**
 * Detects if the current platform is iOS
 */
export function isIOSDevice(): boolean {
  const platform =
    (navigator as Navigator & { userAgentData?: { platform: string } }).userAgentData?.platform ||
    navigator?.platform ||
    'unknown';
  // iPadOS Safari says "MacIntel" like a Mac; only the iPad has a touch screen.
  return (
    /iPhone|iPod|iPad/.test(platform) || (platform === 'MacIntel' && navigator.maxTouchPoints > 1)
  );
}

/**
 * Checks if the stream is currently live by making a HEAD request.
 * Used for the legacy NMS path (HLS mount exists only while broadcasting).
 */
export async function checkStreamStatus(url: string): Promise<boolean> {
  try {
    const response = await fetch(url, { method: 'HEAD' });
    return response.status === 200;
  } catch (error) {
    console.error('Stream status check error:', error);
    return false;
  }
}

/** The answer of `GET /api/stream/status`, as far as the public page needs it. */
export interface StreamStatus {
  /** A show is live. */
  active?: boolean;
  /** Music while no show is live. Down: the backup track plays. Starting: not known yet. */
  playlist?: { state: 'starting' | 'ok' | 'down'; title?: string; artist?: string };
  next_show?: { name: string; date: string; start_time: string };
}

/**
 * Asks the backend's authoritative on-air endpoint what listeners hear.
 * `null`: no answer, so nothing is known (a failed check is not "off air").
 *
 * Required in Icecast mode: the public mount is mksafe-backed and therefore
 * always up (serves silence between shows), so — unlike the NMS HLS mount —
 * its existence can't distinguish "live" from "dead air". The backend knows
 * the real state because the broadcaster streams in over its WebSocket.
 */
export async function fetchStreamStatus(url: string): Promise<StreamStatus | null> {
  try {
    const response = await fetch(url, { method: 'GET' });
    if (!response.ok) return null;
    return (await response.json()) as StreamStatus;
  } catch (error) {
    console.error('Backend stream status check error:', error);
    return null;
  }
}
