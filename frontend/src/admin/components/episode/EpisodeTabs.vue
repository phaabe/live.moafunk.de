<script setup lang="ts">
import { computed } from 'vue';
import BoardIcon from '../BoardIcon.vue';
import EpisodeIcon from './EpisodeIcon.vue';
import { TAB, type Segment } from './phase';
import { BADGE, type TabClock, type TabItem } from './tabs';

// The tabs of the episode page (#1052; flow rev 73: design proposal B). The
// three steps of the show (Soundcheck, On air, Recording) are one arrow bar:
// one icon per item with a badge for its status, On air its clock (while on
// air the show's progress instead, flow rev 116). The step's
// colour is a line under it and its number, not a fill (current yellow, done
// dim yellow, next none).
// Instagram is not a step: with `instagram` this renders its box for the
// heading instead (flow rev 74: it opens and closes the Instagram view). A
// click on a step shows its page in the one main card below.

const props = defineProps<{
  segments: Segment[];
  /** The selected tab, 0–3. */
  selected: number;
  social: TabItem[];
  soundcheck: TabItem[];
  clock: TabClock;
  recording: TabItem[];
  /** The id of the main card (the tab panel). */
  panelId: string;
  /** Render the Instagram box (for the heading) instead of the step bar. */
  instagram?: boolean;
  /** Per step: a small ? that starts the step's help tour. */
  help?: boolean[];
}>();
const emit = defineEmits<{ select: [index: number]; help: [index: number] }>();

const NAMES = ['Soundcheck', 'On air', 'Recording'];

const steps = computed(() => props.segments.slice(0, TAB.instagram));
const tabId = (i: number) => `${props.panelId}-tab-${i}`;
const items = (i: number) =>
  i === TAB.soundcheck ? props.soundcheck : i === TAB.recording ? props.recording : [];

/** Arrow keys move between the three steps, as a tab list does. */
function onKey(e: KeyboardEvent, i: number) {
  const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
  if (!step) return;
  e.preventDefault();
  const next = (i + step + 3) % 3;
  emit('select', next);
  document.getElementById(tabId(next))?.focus();
}
</script>

<template>
  <button
    v-if="instagram"
    :id="tabId(TAB.instagram)"
    type="button"
    :data-tour="`episode-tab-${TAB.instagram}`"
    :class="[
      'ep-step',
      'ep-ig',
      segments[TAB.instagram]?.state,
      { sel: selected === TAB.instagram },
    ]"
    :aria-expanded="selected === TAB.instagram"
    :aria-controls="panelId"
    @click="emit('select', TAB.instagram)"
  >
    <span class="tn"><EpisodeIcon name="instagram" :size="16" />Instagram</span>
    <span class="tb">
      <span
        v-for="(it, k) in social"
        :key="k"
        :class="['ico', { todo: it.badge === 'todo' }]"
        role="img"
        :aria-label="it.label"
        :title="it.label"
      >
        <EpisodeIcon :name="it.icon" :size="18" />
        <span :class="['bdg', it.badge]" aria-hidden="true"
          ><svg
            v-if="BADGE[it.badge].d"
            viewBox="0 0 24 24"
            :fill="BADGE[it.badge].fill ? 'currentColor' : 'none'"
            stroke="currentColor"
            stroke-width="3.5"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path :d="BADGE[it.badge].d" /></svg
        ></span>
      </span>
    </span>
  </button>
  <div v-else class="ep-tabs" role="tablist" aria-label="Episode steps">
    <div
      v-for="(seg, i) in steps"
      :key="seg.name"
      :class="['seg', seg.state, { sel: selected === i }]"
    >
      <button
        :id="tabId(i)"
        type="button"
        role="tab"
        :data-tour="`episode-tab-${i}`"
        :class="['ep-step', 'ep-tab', seg.state, { sel: selected === i }]"
        :aria-selected="selected === i"
        :aria-controls="panelId"
        :tabindex="selected === i ? 0 : -1"
        @click="emit('select', i)"
        @keydown="onKey($event, i)"
      >
        <span class="tn"
          ><b>{{ i + 1 }}</b
          ><span class="sep"> · </span>{{ NAMES[i]
          }}<span v-if="seg.state === 'done'" class="sep"> (done)</span></span
        >
        <span v-if="i === TAB.onAir && clock.progress" class="tb clock prog">
          <span
            class="pbar"
            role="img"
            :aria-label="`On air · show progress ${clock.progress.fill} percent, ${clock.progress.from} to ${clock.progress.to}`"
          >
            <i :style="{ width: `${clock.progress.fill}%` }"></i>
            <b :style="{ left: `${clock.progress.fill}%` }"></b>
          </span>
          <span class="ends"
            ><span>{{ clock.progress.from }}</span
            ><span class="sep"> – </span><span>{{ clock.progress.to }}</span></span
          >
        </span>
        <span v-else-if="i === TAB.onAir" class="tb clock">
          <span :class="['n', clock.kind]">
            <span v-if="clock.kind === 'live'" class="dot" role="img" aria-label="On air"></span>
            <span v-else-if="clock.kind === 'post'" class="mark" role="img" aria-label="Aired"
              ><BoardIcon name="check" :size="20"
            /></span>
            <span v-else class="mark" role="img" aria-label="Starts in"
              ><EpisodeIcon name="timer" :size="20"
            /></span>
            <span class="sep"> · </span>{{ clock.clock }}
          </span>
          <span v-if="clock.sub" class="s"><span class="sep"> · </span>{{ clock.sub }}</span>
        </span>
        <span v-else class="tb">
          <span
            v-for="(it, k) in items(i)"
            :key="k"
            :class="['ico', { todo: it.badge === 'todo' }]"
            role="img"
            :aria-label="it.label"
            :title="it.label"
          >
            <EpisodeIcon :name="it.icon" :size="20" />
            <span :class="['bdg', it.badge]" aria-hidden="true"
              ><svg
                v-if="BADGE[it.badge].d"
                viewBox="0 0 24 24"
                :fill="BADGE[it.badge].fill ? 'currentColor' : 'none'"
                stroke="currentColor"
                stroke-width="3.5"
                stroke-linecap="round"
                stroke-linejoin="round"
              >
                <path :d="BADGE[it.badge].d" /></svg
            ></span>
          </span>
        </span>
      </button>
      <!-- Next to the tab, not in it: a button cannot hold another button. -->
      <button
        v-if="help?.[i]"
        type="button"
        class="step-help"
        :aria-label="`Help for ${NAMES[i]}`"
        :title="`Help for ${NAMES[i]}`"
        @click="emit('help', i)"
      >
        ?
      </button>
    </div>
  </div>
</template>

<style scoped>
/* ─── The step bar: three arrow segments ─────────────────────────────────── */
.ep-tabs {
  display: flex;
  align-items: stretch;
}

/* The wrapper is not clipped, so it carries the notch and the focus ring. */
.seg {
  --bg: #15152c;
  --line: transparent;
  position: relative;
  display: flex;
  flex: 1 1 0;
  min-width: 0;
}

/* Each arrow overlaps the one before; the cut leaves a 6 px gap. */
.seg + .seg {
  margin-left: -16px;
}

.seg.sel {
  --bg: #2a2a4c;
}

.seg.done {
  --line: #8f8536;
}

.seg.now {
  --line: var(--color-primary);
}

.seg:hover:not(.sel) {
  --bg: #1d1d3a;
}

/* The selected step: a notch towards the main card. */
.seg.sel::after {
  content: '';
  position: absolute;
  left: 50%;
  bottom: -14px;
  margin-left: -11px;
  border-style: solid;
  border-width: 12px 11px 0;
  border-color: var(--bg) transparent transparent;
}

.seg.sel.now::after,
.seg.sel.done::after {
  border-top-color: var(--line);
}

.seg:has(.ep-tab:focus-visible) {
  outline: 3px solid #fff;
  outline-offset: 3px;
  border-radius: var(--radius-xl);
}

.ep-tab {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  margin: 0;
  padding: 12px 34px 14px 38px;
  border: 0;
  background: var(--bg);
  box-shadow: inset 0 -3px 0 var(--line);
  color: #ddd;
  font: inherit;
  text-align: left;
  cursor: pointer;
  outline: none;
  clip-path: polygon(0 0, calc(100% - 22px) 0, 100% 50%, calc(100% - 22px) 100%, 0 100%, 22px 50%);
}

.seg:first-child .ep-tab {
  padding-left: 18px;
  border-radius: var(--radius-xl) 0 0 var(--radius-xl);
  clip-path: polygon(0 0, calc(100% - 22px) 0, 100% 50%, calc(100% - 22px) 100%, 0 100%);
}

.seg:last-child .ep-tab {
  padding-right: 18px;
  border-radius: 0 var(--radius-xl) var(--radius-xl) 0;
  clip-path: polygon(0 0, 100% 0, 100% 100%, 0 100%, 22px 50%);
}

/* The step's help: a small yellow ? at the top right, level with the name. */
.step-help {
  position: absolute;
  top: 14px;
  right: 34px;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: var(--color-primary);
  color: #000;
  font: 700 12px/1 var(--font-family);
  cursor: pointer;
}

.seg:last-child .step-help {
  right: 18px;
}

.step-help:hover {
  box-shadow: 0 0 0 3px rgba(255, 236, 68, 0.3);
}

.step-help:focus-visible {
  outline: 3px solid #fff;
  outline-offset: 2px;
}

.tn {
  display: flex;
  align-items: center;
  gap: 8px;
  font: 700 12px var(--font-family);
  letter-spacing: 0.12em;
  text-transform: uppercase;
}

/* The step number in a circle. */
.tn b {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border: 2px solid #55556a;
  border-radius: 50%;
  box-sizing: border-box;
  color: #a8a8bc;
  letter-spacing: 0;
}

.seg.now .tn {
  color: var(--color-primary);
}

.seg.now .tn b {
  border-color: var(--color-primary);
  color: var(--color-primary);
}

.seg.done .tn b {
  border-color: #8f8536;
  background: #8f8536;
  color: #000;
}

.tb {
  display: flex;
  flex: 1;
  align-items: center;
  gap: 8px;
  min-height: 46px;
}

.ico {
  position: relative;
  display: flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 40px;
  height: 40px;
  border: 1.5px solid #34344c;
  border-radius: 10px;
  background: #16162e;
  color: #e6e6ef;
  box-sizing: border-box;
}

.ico.todo {
  border-style: dashed;
  border-color: #55556a;
  background: transparent;
  color: #8e8ea4;
}

.bdg {
  position: absolute;
  right: -7px;
  bottom: -7px;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border-radius: 50%;
  box-shadow: 0 0 0 3px var(--bg);
  color: #000;
}

.bdg svg {
  width: 11px;
  height: 11px;
}

/* Yellow as an outline, not a fill. */
.bdg.todo,
.bdg.run {
  border: 1.5px solid var(--color-primary);
  background: var(--bg);
  color: var(--color-primary);
}
.bdg.sched {
  background: #3478f6;
}
.bdg.approve,
.bdg.warn {
  background: #f59e0b;
}
.bdg.lock {
  background: #ff7a2f;
}
.bdg.ok {
  background: #34c759;
}
.bdg.fail {
  background: #ef4444;
}
.bdg.off {
  background: #8e8ea4;
}
.bdg.rec {
  background: #ef4444;
  color: #fff;
}
.bdg.wait {
  border: 1.5px dashed #55556a;
  background: var(--bg);
}

.clock {
  flex-direction: column;
  align-items: flex-start;
  justify-content: center;
  gap: 4px;
}

.clock .n {
  display: flex;
  align-items: center;
  gap: 8px;
  font: 700 24px/1 var(--font-family);
  font-variant-numeric: tabular-nums;
  color: #fff;
}

.clock .s {
  font: 700 12px var(--font-family);
  color: #a8a8bc;
}

/* On air: the show's progress, from the stream start to the slot end. */
.clock.prog {
  align-items: stretch;
  gap: 9px;
  min-width: 0;
}

.pbar {
  position: relative;
  height: 8px;
  border-radius: 4px;
  background: #3d3d64;
}

.pbar i {
  position: absolute;
  inset: 0 auto 0 0;
  border-radius: 4px;
  background: #ef4444;
}

.pbar b {
  position: absolute;
  top: 50%;
  width: 14px;
  height: 14px;
  margin: -7px 0 0 -7px;
  box-sizing: border-box;
  border: 3px solid #ef4444;
  border-radius: 50%;
  background: #fff;
}

.ends {
  display: flex;
  justify-content: space-between;
  font: 700 12px/1 var(--font-family);
  color: #c9c9d6;
  font-variant-numeric: tabular-nums;
}

.mark {
  display: flex;
  color: #8e8ea4;
}

.post .mark {
  color: #6ee79a;
}

.dot {
  flex: none;
  width: 12px;
  height: 12px;
  border-radius: 50%;
  background: #ef4444;
  box-shadow: 0 0 0 4px rgba(239, 68, 68, 0.25);
}

/* ─── The Instagram box in the heading ───────────────────────────────────── */
.ep-ig {
  --bg: #16162e;
  display: flex;
  align-items: center;
  gap: 16px;
  margin: 0;
  padding: 10px 14px 12px;
  border: 1.5px solid #34344c;
  border-radius: var(--radius-xl);
  background: var(--bg);
  color: #ddd;
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.ep-ig:hover {
  --bg: #1d1d3a;
}

.ep-ig.sel {
  --bg: #2a2a4c;
  border-color: #8e8ea4;
}

.ep-ig:focus-visible {
  outline: 3px solid #fff;
  outline-offset: 3px;
}

.ep-ig .tn svg {
  color: #8e8ea4;
}

.ep-ig .tb {
  flex: none;
  gap: 10px;
  min-height: 0;
}

.ep-ig .ico {
  width: 34px;
  height: 34px;
  border-radius: 9px;
}

.ep-ig .bdg {
  right: -6px;
  bottom: -6px;
  width: 16px;
  height: 16px;
  box-shadow: 0 0 0 2px var(--bg);
}

.ep-ig .bdg svg {
  width: 9px;
  height: 9px;
}

@media (max-width: 1000px) {
  .tb {
    gap: 6px;
  }

  .ico {
    width: 32px;
    height: 32px;
    border-radius: 8px;
  }

  .ico :deep(svg) {
    width: 16px;
    height: 16px;
  }

  .bdg {
    right: -5px;
    bottom: -5px;
    width: 16px;
    height: 16px;
    box-shadow: 0 0 0 2px var(--bg);
  }

  .bdg svg {
    width: 9px;
    height: 9px;
  }
}

/* On a phone the bar stacks as three rows: name left, items right. */
@media (max-width: 640px) {
  .ep-tabs {
    flex-direction: column;
    gap: 6px;
  }

  .seg + .seg {
    margin-left: 0;
  }

  .seg.sel::after {
    display: none;
  }

  .ep-tab,
  .seg:first-child .ep-tab,
  .seg:last-child .ep-tab {
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    min-height: 56px;
    padding: 8px 12px;
    border-radius: 10px;
    clip-path: none;
  }

  .seg.sel .ep-tab {
    box-shadow:
      inset 4px 0 0 #fff,
      inset 0 -3px 0 var(--line);
  }

  /* The ? sits at the right end of the row; the items make room for it. */
  .seg:has(.step-help) .ep-tab {
    padding-right: 42px;
  }

  .step-help,
  .seg:last-child .step-help {
    top: 50%;
    right: 12px;
    margin-top: -10px;
  }

  .tb {
    flex: none;
    justify-content: flex-end;
    min-height: 0;
    padding-right: 4px;
  }

  .clock {
    align-items: flex-end;
  }

  .clock.prog {
    align-items: stretch;
    width: 45%;
  }

  .clock .n {
    gap: 6px;
    font-size: 18px;
  }

  .ep-ig {
    justify-content: space-between;
    width: 100%;
  }
}
</style>
