import { watch, type Ref } from 'vue';

/**
 * Upload quality ladder + auto stepping (#276).
 *
 * Auto starts at the top (320 kbps): the relay and the server recording get
 * the best source the line can carry. It steps down fast when the upload
 * falls behind and steps up patiently. Each step down doubles the wait before
 * the next try up, so a line that only carries 192 does not bounce off 320
 * every half minute.
 */

/** Selectable encoder targets, highest first (kbps). */
export const QUALITY_STEPS_KBPS = [320, 192, 128, 96] as const;
/** Buffer depth that counts as congestion (matches the "tight" verdict). */
export const STEP_DOWN_BUFFER_S = 0.5;
/** Consecutive congested ticks (≈ seconds) before stepping down a notch. */
export const STEP_DOWN_TICKS = 3;
/** Consecutive clean ticks (≈ seconds) before the first try one notch up. */
export const STEP_UP_TICKS = 30;
/** Each step down doubles the wait before the next try up, up to this (10 min). */
export const STEP_UP_MAX_TICKS = 600;
/**
 * Ticks skipped after every switch. bufferSeconds is relative to the target,
 * so a step-down makes the same backlog read as MORE seconds against a lower
 * bar — without a settle window one congestion event could cascade two
 * notches before the buffer had a chance to drain at the new rate.
 */
export const STEP_SETTLE_TICKS = 5;

/** 'auto' or a fixed kbps value from QUALITY_STEPS_KBPS. */
export type UploadQualityMode = 'auto' | number;

export interface AutoBitrateState {
  congestedTicks: number;
  stableTicks: number;
  /** Remaining post-switch ticks during which no decision is made. */
  settleTicks: number;
  /** Clean ticks needed before the next step up. */
  upTicks: number;
}

export function initialAutoState(): AutoBitrateState {
  return { congestedTicks: 0, stableTicks: 0, settleTicks: 0, upTicks: STEP_UP_TICKS };
}

function afterStep(upTicks: number): AutoBitrateState {
  return { congestedTicks: 0, stableTicks: 0, settleTicks: STEP_SETTLE_TICKS, upTicks };
}

/**
 * One auto-mode decision per telemetry tick. Pure — unit tested.
 * Returns the kbps to switch to (or null to stay) plus the carried state;
 * any step starts a settle window so switches can't cascade.
 */
export function decideBitrate(
  currentKbps: number,
  bufferSeconds: number,
  state: AutoBitrateState
): { nextKbps: number | null; state: AutoBitrateState } {
  if (state.settleTicks > 0) {
    return { nextKbps: null, state: { ...state, settleTicks: state.settleTicks - 1 } };
  }

  if (bufferSeconds > STEP_DOWN_BUFFER_S) {
    const congestedTicks = state.congestedTicks + 1;
    if (congestedTicks >= STEP_DOWN_TICKS) {
      // Ladder is sorted high→low, so the first smaller entry is one notch down.
      const lower = QUALITY_STEPS_KBPS.find((k) => k < currentKbps);
      return lower === undefined
        ? { nextKbps: null, state: { ...state, congestedTicks: 0, stableTicks: 0 } }
        : { nextKbps: lower, state: afterStep(Math.min(state.upTicks * 2, STEP_UP_MAX_TICKS)) };
    }
    return { nextKbps: null, state: { ...state, congestedTicks, stableTicks: 0 } };
  }

  const stableTicks = state.stableTicks + 1;
  if (stableTicks >= state.upTicks) {
    const higher = [...QUALITY_STEPS_KBPS].reverse().find((k) => k > currentKbps);
    if (higher !== undefined) return { nextKbps: higher, state: afterStep(state.upTicks) };
  }
  return { nextKbps: null, state: { ...state, congestedTicks: 0, stableTicks } };
}

/**
 * Drive auto bitrate off the upload-health telemetry: evaluates one decision
 * per completed tick while `mode` is 'auto', and calls `onChange` with the new
 * kbps when a step is due. Counters reset whenever the mode flips (manual →
 * auto starts a fresh observation window).
 */
export function useAutoBitrate(opts: {
  mode: Ref<UploadQualityMode>;
  currentKbps: Ref<number>;
  bufferSeconds: Ref<number>;
  /** Tick counter from useUploadHealth — one decision per increment. */
  ticks: Ref<number>;
  onChange: (kbps: number) => void;
}): void {
  let state = initialAutoState();

  watch(opts.mode, () => {
    state = initialAutoState();
  });

  watch(opts.ticks, () => {
    if (opts.mode.value !== 'auto') return;
    const decision = decideBitrate(opts.currentKbps.value, opts.bufferSeconds.value, state);
    state = decision.state;
    if (decision.nextKbps !== null) opts.onChange(decision.nextKbps);
  });
}
