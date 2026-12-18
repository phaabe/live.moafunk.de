<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { useAuthStore } from '../stores/auth';
import { useTourStore } from '../stores/tour';
import { place, tourFor, type Box } from './tours';

/**
 * The page help tour on screen: the page is dimmed except for the part the
 * step explains, and a white bubble next to it says what it is. A step with
 * no target (the first, "What this page is for") is a box in the middle.
 * Opens by itself on a user's first visit to a page, later with the "?" in the nav bar.
 */
const tour = useTourStore();
const route = useRoute();
const auth = useAuthStore();

const pop = ref<HTMLElement | null>(null);
const nextButton = ref<HTMLButtonElement | null>(null);
const target = ref<Box | null>(null);
const view = ref({ width: window.innerWidth, height: window.innerHeight });
const size = ref({ width: 360, height: 200 });
let frame = 0;

/** Bigger than a phone: the bubble sits next to the target; on a phone it is a bottom sheet. */
const sheet = computed(() => view.value.width < 560);
/** A step with no target (what the page is for) is a roomy box in the middle, also on phones. */
const center = computed(() => !tour.step?.target);

const PAD = 8;
const hole = computed(() => {
  const t = target.value;
  if (!t) return null;
  const small = t.width <= 40 && t.height <= 40;
  return {
    top: `${t.top - PAD}px`,
    left: `${t.left - PAD}px`,
    width: `${t.width + 2 * PAD}px`,
    height: `${t.height + 2 * PAD}px`,
    borderRadius: small ? '999px' : '14px',
  };
});

const spot = computed(() => {
  const t = target.value;
  if (!t || !tour.step || sheet.value) return null;
  const padded = {
    top: t.top - PAD,
    left: t.left - PAD,
    width: t.width + 2 * PAD,
    height: t.height + 2 * PAD,
  };
  return place(padded, size.value, view.value, tour.step.side);
});

const popStyle = computed(() =>
  spot.value ? { top: `${spot.value.top}px`, left: `${spot.value.left}px` } : undefined
);
const notchStyle = computed(() => {
  const s = spot.value;
  if (!s) return undefined;
  return s.side === 'top' || s.side === 'bottom'
    ? { left: `${s.notch}px` }
    : { top: `${s.notch}px` };
});

const same = (a: object | null, b: object | null) => JSON.stringify(a) === JSON.stringify(b);

/** Follow the target while the page scrolls, resizes or loads. */
function measure() {
  tour.refresh();
  const sel = tour.step?.target;
  const el = sel && document.querySelector(sel);
  if (el) {
    const r = el.getBoundingClientRect();
    const box = { top: r.top, left: r.left, width: r.width, height: r.height };
    if (!same(box, target.value)) target.value = box;
  }
  const v = { width: window.innerWidth, height: window.innerHeight };
  if (!same(v, view.value)) view.value = v;
  if (pop.value) {
    const s = { width: pop.value.offsetWidth, height: pop.value.offsetHeight };
    if (!same(s, size.value)) size.value = s;
  }
  frame = requestAnimationFrame(measure);
}

const reduceMotion = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

async function show() {
  await nextTick();
  const sel = tour.step?.target;
  const el = sel && document.querySelector(sel);
  // Bring the target into view below the sticky nav bar; the nav bar itself is always in view.
  const shell = document.querySelector('.shell-top');
  if (el && !shell?.contains(el)) {
    const top = shell?.getBoundingClientRect().bottom ?? 0;
    const r = el.getBoundingClientRect();
    if (r.top < top || r.bottom > window.innerHeight) {
      el.scrollIntoView({ block: 'center', behavior: reduceMotion() ? 'auto' : 'smooth' });
    }
  }
  nextButton.value?.focus({ preventScroll: true });
}

function helpButton() {
  return document.querySelector<HTMLElement>('[data-tour="help"]');
}

/** The page is blocked while the tour runs, except the "?": it ends the tour. */
function onShield(e: MouseEvent) {
  const r = helpButton()?.getBoundingClientRect();
  if (
    r &&
    e.clientX >= r.left &&
    e.clientX <= r.right &&
    e.clientY >= r.top &&
    e.clientY <= r.bottom
  ) {
    tour.stop();
  }
}

function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape') tour.stop();
  else if (e.key === 'ArrowRight') tour.next();
  else if (e.key === 'ArrowLeft') tour.back();
  else if (e.key === 'Tab' && pop.value) {
    // Keep the focus in the bubble.
    const buttons = [...pop.value.querySelectorAll<HTMLElement>('button')];
    const i = buttons.indexOf(document.activeElement as HTMLElement);
    const to = e.shiftKey ? (i <= 0 ? buttons.length - 1 : i - 1) : (i + 1) % buttons.length;
    buttons[to]?.focus();
  } else return;
  e.preventDefault();
}

watch(
  () => tour.step,
  (step, before) => {
    if (step && !before) {
      window.addEventListener('keydown', onKey);
      document.body.classList.add('tour-running');
      frame = requestAnimationFrame(measure);
    }
    if (!step && before) {
      window.removeEventListener('keydown', onKey);
      document.body.classList.remove('tour-running');
      cancelAnimationFrame(frame);
      target.value = null;
      helpButton()?.focus();
    }
    // The box in the middle lights no part.
    if (step && !step.target) target.value = null;
    if (step) void show();
  },
  // Also when the overlay mounts during a tour (hot reload).
  { immediate: true }
);

// Another page has its own tour.
watch(
  () => route.fullPath,
  () => tour.stop()
);

// Hosts and admins get the tours: load the admin's text edits and the user's seen list once per user.
watch(
  () => auth.user?.id,
  () => {
    if (auth.user && auth.user.role !== 'guest') void tour.loadTexts(auth.user.id);
  },
  { immediate: true }
);

// The first visit to a page opens its tour, unless the admin turned it off. On
// the Dashboard the welcome box comes first; after "Not now" the next visit opens the tour.
watch(
  () => [route.fullPath, tour.keyFor(route.name), auth.user?.id, tour.textsReady],
  () => {
    // A tour that still waits for the page before (or for its other variant) is off.
    if (!tour.step) tour.stop();
    const user = auth.user;
    if (!user || !tour.textsReady) return;
    const key = tour.keyFor(route.name);
    const page = tourFor(key, user.role, tour.texts);
    if (!page) return;
    if (key === 'dashboard') tour.welcome(user.username, key, page);
    void tour.startOnFirstVisit(key, page);
  },
  { immediate: true }
);

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKey);
  document.body.classList.remove('tour-running');
  cancelAnimationFrame(frame);
});
</script>

<template>
  <div v-if="tour.step" class="tour">
    <div :class="['shield', { dim: !hole }]" @click="onShield"></div>
    <div v-if="hole" class="hole" :style="hole" aria-hidden="true"></div>
    <div
      ref="pop"
      :class="['pop', center ? 'center' : sheet ? 'sheet' : `side-${spot?.side ?? 'bottom'}`]"
      :style="popStyle"
      role="dialog"
      aria-modal="true"
      aria-labelledby="tour-title"
      aria-describedby="tour-text"
    >
      <span v-if="spot" class="notch" :style="notchStyle" aria-hidden="true"></span>
      <div class="head">
        <span class="badge" aria-hidden="true">{{ tour.step.emoji ?? '?' }}</span>
        <div class="who">
          <b>{{ tour.step.welcome ? 'Welcome' : 'Help' }}</b>
          <span v-if="!tour.step.welcome"
            >{{ tour.page }} · step {{ tour.index + 1 }} of {{ tour.steps.length }}</span
          >
        </div>
        <button
          type="button"
          class="close"
          :aria-label="tour.step.welcome ? 'Close' : 'Skip tour'"
          @click="tour.stop()"
        >
          ×
        </button>
      </div>
      <div aria-live="polite">
        <h2 id="tour-title" class="title">{{ tour.step.title }}</h2>
        <p id="tour-text" class="text">{{ tour.step.text }}</p>
      </div>
      <div class="foot">
        <span v-if="!tour.step.welcome" class="dots" aria-hidden="true">
          <i
            v-for="(_, i) in tour.steps"
            :key="i"
            :class="{ now: i === tour.index, done: i < tour.index }"
          ></i>
        </span>
        <span class="actions">
          <button v-if="tour.step.welcome" type="button" class="back" @click="tour.stop()">
            Not now
          </button>
          <button v-else-if="tour.index > 0" type="button" class="back" @click="tour.back()">
            Back
          </button>
          <button ref="nextButton" type="button" class="next" @click="tour.next()">
            {{ tour.step.welcome ? 'Show me around →' : tour.last ? 'Done' : 'Next →' }}
          </button>
        </span>
      </div>
    </div>
  </div>
</template>

<style>
/* The Feedback widget (BugDrop, in <body>) stacks above everything: hide it during the tour. */
body.tour-running #bugdrop-host {
  visibility: hidden;
}
</style>

<style scoped>
/* Above the sticky nav bar (it has --z-dropdown), below the flash toast. */
.tour {
  position: fixed;
  inset: 0;
  z-index: var(--z-modal);
}

.shield {
  position: absolute;
  inset: 0;
}

.shield.dim {
  background: rgba(0, 0, 0, 0.74);
}

/* No frame around the target: only the page around it is dark. */
.hole {
  position: fixed;
  box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.74);
  pointer-events: none;
  transition:
    top 0.25s ease,
    left 0.25s ease,
    width 0.25s ease,
    height 0.25s ease;
}

/* A white bubble in a plain sans font, so it does not look like a part of the page. */
.pop {
  position: fixed;
  width: 360px;
  box-sizing: border-box;
  padding: 16px 20px;
  background: #fff;
  color: #15151c;
  border-radius: 20px;
  box-shadow: 0 20px 50px rgba(0, 0, 0, 0.5);
  font-family:
    Inter,
    system-ui,
    -apple-system,
    'Segoe UI',
    Roboto,
    sans-serif;
}

.pop.center {
  top: 50%;
  left: 50%;
  transform: translate(-50%, -50%);
  width: min(520px, calc(100vw - 32px));
  padding: 40px 44px 36px;
  border-radius: 28px;
  text-align: center;
  animation: tour-welcome 0.3s ease-out;
}

@keyframes tour-welcome {
  from {
    opacity: 0;
    transform: translate(-50%, -46%) scale(0.97);
  }
}

.pop.center .head {
  flex-direction: column;
  gap: 12px;
}

.pop.center .badge {
  width: 64px;
  height: 64px;
  font-size: 32px;
}

.pop.center .who {
  align-items: center;
  gap: 2px;
}

.pop.center .who b {
  font-size: 15px;
}

.pop.center .who span {
  font-size: 13px;
}

.pop.center .close {
  position: absolute;
  top: -20px;
  right: -24px;
}

.pop.center .title {
  margin: 24px 0 12px;
  font-size: 28px;
  line-height: 34px;
}

.pop.center .text {
  max-width: 400px;
  margin: 0 auto;
  font-size: 17px;
  line-height: 28px;
}

.pop.center .foot {
  flex-direction: column;
  gap: 20px;
  margin-top: 32px;
}

.pop.center .actions {
  margin-left: 0;
}

.pop.center .dots {
  flex: none;
}

.pop.center .back,
.pop.center .next {
  height: 48px;
  padding: 0 28px;
  font-size: 16px;
}

.pop.sheet {
  left: 12px;
  right: 12px;
  bottom: 12px;
  width: auto;
}

.notch {
  position: absolute;
  width: 18px;
  height: 18px;
  background: #fff;
  transform: translate(-50%, -50%) rotate(45deg);
}

.side-bottom .notch {
  top: 0;
}

.side-top .notch {
  top: 100%;
}

.side-right .notch {
  left: 0;
}

.side-left .notch {
  left: 100%;
}

.head {
  display: flex;
  align-items: center;
  gap: 10px;
  position: relative;
}

.badge {
  flex: none;
  width: 36px;
  height: 36px;
  border-radius: 50%;
  background: #ffec44;
  color: #000;
  font-size: 19px;
  font-weight: 700;
  display: flex;
  align-items: center;
  justify-content: center;
}

.who {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
}

.who b {
  font-size: 14px;
  font-weight: 700;
}

.who span {
  font-size: 12px;
  color: #5f5f6c;
}

.close {
  flex: none;
  width: 32px;
  height: 32px;
  border: none;
  border-radius: 50%;
  background: #f0f0f4;
  color: #44444f;
  font: inherit;
  font-size: 18px;
  line-height: 1;
  cursor: pointer;
}

.title {
  margin: 14px 0 6px;
  font-size: 19px;
  line-height: 24px;
  font-weight: 700;
  color: #15151c;
}

.text {
  margin: 0;
  font-size: 15px;
  line-height: 22px;
  color: #3d3d4a;
}

.foot {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 16px;
}

.dots {
  display: flex;
  gap: 6px;
  flex: 1;
}

.actions {
  display: flex;
  gap: 8px;
  margin-left: auto;
}

.dots i {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #dcdce4;
}

.dots i.done {
  background: #9a9aa6;
}

.dots i.now {
  background: #15151c;
}

.back,
.next {
  height: 40px;
  padding: 0 18px;
  border-radius: 999px;
  font: inherit;
  font-size: 14px;
  font-weight: 600;
  cursor: pointer;
}

.back {
  background: #fff;
  color: #15151c;
  border: 1.5px solid #dcdce4;
}

.next {
  background: #15151c;
  color: #fff;
  border: 1.5px solid #15151c;
}

.close:focus-visible,
.back:focus-visible,
.next:focus-visible {
  outline: 2px solid #15151c;
  outline-offset: 2px;
}

@media (max-width: 559px) {
  .pop.center {
    padding: 36px 24px 28px;
  }

  .pop.center .close {
    top: -16px;
    right: -8px;
  }

  .pop.center .title {
    font-size: 24px;
    line-height: 30px;
  }

  /* two buttons do not fit side by side: stack them, main button on top */
  .pop.center .actions {
    flex-direction: column-reverse;
    align-self: stretch;
  }
}

@media (prefers-reduced-motion: reduce) {
  .hole {
    transition: none;
  }

  .pop.center {
    animation: none;
  }
}
</style>
