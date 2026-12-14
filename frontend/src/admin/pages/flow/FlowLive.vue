<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { showsApi, streamApi } from '@admin/api';
import { useAuthStore } from '@admin/stores/auth';
import {
  useHostFlow,
  useAudioCapture,
  useStreamSocket,
  BROWSER_UNSUPPORTED_MESSAGE,
  streamRecordingMimeType,
  type SoundcheckStep,
} from '@admin/composables';
import LiveSetupTest from '@admin/components/LiveSetupTest.vue';
import BoardIcon from '@admin/components/BoardIcon.vue';
import { startLiveSession } from '@admin/liveSession';
import { inputName, saveSoundcheck } from '@admin/studioLog';
import { episodeDay } from '@admin/episodeRow';

/**
 * The Studio (/stream/live, flow screen `studio`): soundcheck, then a manual
 * Go Live. Nothing goes live by itself. The Studio is open for soundchecks
 * at any time before the end. At the start time the countdown turns into Go
 * Live, which blinks until clicked once the soundcheck is confirmed. Every
 * show is recorded.
 *
 * Studio · Back on air (`studio-backonair`): the episode is still on air but
 * no tab sends audio, e.g. after a reload. The server keeps it on air for
 * 10 minutes after a drop. Going back on air needs only an input: the show
 * passed its soundcheck before.
 *
 * `embedded`: the Studio as a tab of the host's episode page (#1052). It has
 * no back link, title or countdown pill (flow rev 74), and going live tells
 * the page instead of opening On Air.
 */
const props = defineProps<{ embedded?: boolean }>();
const emit = defineEmits<{ live: [] }>();
const router = useRouter();
const flow = useHostFlow();
const audioCapture = useAudioCapture();

const show = computed(() => flow.show.value);
const episodePath = computed(() => (show.value ? `/shows/${show.value.id}` : '/shows'));

const now = ref(Date.now());
const clock = setInterval(() => (now.value = Date.now()), 1000);

const secondsToStart = computed(() => {
  const s = show.value;
  if (!s?.start_time) return 0;
  return Math.ceil((flow.berlinToUtcDate(s.date, s.start_time).getTime() - now.value) / 1000);
});

/**
 * The pill: "Soundcheck · show starts in 18:42" (or 2:18:42), the clock drawn
 * big. A day or more before, it reads "show starts So 25.10. · 12:00". Null at the start.
 */
const countdown = computed(() => {
  const left = secondsToStart.value;
  if (left <= 0) return null;
  const s = show.value;
  if (s?.start_time && left >= 24 * 3600) {
    return { label: 'Soundcheck · show starts ', clock: `${episodeDay(s.date)} · ${s.start_time}` };
  }
  const h = Math.floor(left / 3600);
  const mm = String(Math.floor((left % 3600) / 60)).padStart(2, '0');
  const ss = String(left % 60).padStart(2, '0');
  return { label: 'Soundcheck · show starts in ', clock: h ? `${h}:${mm}:${ss}` : `${mm}:${ss}` };
});

// The soundcheck card. Its test broadcast uses the socket that Go Live needs.
const soundcheck = ref<{ stopTest?: () => void; steps?: SoundcheckStep[] } | null>(null);

const goingLive = ref(false);
const wentLive = ref(false);
const goLiveError = ref<string | null>(null);

// The router opens On Air when this tab is live, so on air here means this tab
// does not send: a reload, a closed tab or a lost connection. (If another tab
// of the host is live, going back on air takes over, as Go Live does.)
const backOnAir = ref(false);

/** Is the episode on air? Null when the server cannot say. */
async function onAirNow(showId: number): Promise<boolean | null> {
  try {
    return (await showsApi.get(showId)).on_air === true;
  } catch {
    return null;
  }
}

/** Another host who is on air now, e.g. a co-host of this episode (#1047); null when none or unknown. */
async function otherOnAir(): Promise<string | null> {
  try {
    const status = await streamApi.status();
    const user = status.active ? status.user : undefined;
    return user && user !== useAuthStore().user?.username ? user : null;
  } catch {
    return null;
  }
}

onMounted(async () => {
  if (!show.value) return;
  const [onAir, other] = await Promise.all([onAirNow(show.value.id), otherOnAir()]);
  // A co-host's broadcast is not this host's to go back to.
  backOnAir.value = onAir === true && !other;
});

const canGoLive = computed(
  () =>
    !!show.value &&
    (backOnAir.value || flow.liveTestPassed.value) &&
    audioCapture.isCapturing.value &&
    secondsToStart.value <= 0
);

const goLiveName = computed(() =>
  goingLive.value ? 'Going live…' : backOnAir.value ? 'Go back on air' : 'Go Live'
);

/** The line above Go Live once the countdown is over. */
const goLiveLabel = computed(() => {
  return canGoLive.value
    ? 'It is air time · start your show'
    : 'It is air time · confirm the soundcheck first';
});

function failGoLive(message: string) {
  goLiveError.value = message;
  goingLive.value = false;
  audioCapture.stopRecording();
}

async function goLive() {
  if (!show.value || !canGoLive.value || goingLive.value) return;
  const showId = show.value.id;
  // Back on air keeps the soundcheck saved at the first Go Live.
  const firstGoLive = !backOnAir.value;
  goingLive.value = true;
  goLiveError.value = null;
  // The server refuses a second broadcast; say who is on air instead.
  const other = await otherOnAir();
  if (other) {
    failGoLive(`${other} is on air from another device.`);
    return;
  }
  if (backOnAir.value) {
    // This click is a user gesture: resume audio before the request.
    audioCapture.resumeAudioContext();
    // The 10 minutes ran out: the normal soundcheck. If the server cannot say, go on.
    if ((await onAirNow(showId)) === false) {
      backOnAir.value = false;
      goingLive.value = false;
      return;
    }
  }
  // A test broadcast the host still listens to: connect() would reuse its socket.
  soundcheck.value?.stopTest?.();
  // Take over the socket's callbacks from the soundcheck: this connection is
  // the broadcast. Once live, the live session takes them.
  const socket = useStreamSocket({
    onLive: () => {
      wentLive.value = true;
      // The input and the checks this show went live with, for the episode page.
      if (firstGoLive) {
        void saveSoundcheck(showId, inputName(audioCapture), soundcheck.value?.steps ?? []);
      }
      startLiveSession(
        showId,
        props.embedded ? `/shows/${showId}` : `/stream/on-air?show=${showId}`
      );
      if (props.embedded) emit('live');
      else void router.push({ path: '/stream/on-air', query: { show: String(showId) } });
    },
    onError: (message) => {
      socket.stopStream();
      failGoLive(message);
    },
    onDisconnected: () => {
      if (goingLive.value && !wentLive.value) failGoLive('Could not go live. Try again.');
    },
  });
  try {
    // A socket without audio looks live while listeners hear silence.
    if (!streamRecordingMimeType()) throw new Error(BROWSER_UNSUPPORTED_MESSAGE);
    // This click is a user gesture: start a suspended audio context.
    audioCapture.resumeAudioContext();
    audioCapture.setOnError((message) => {
      goLiveError.value = message;
    });
    flow.setShowStarted();
    // Every show is recorded.
    await socket.connect(false, showId, false, true);
    audioCapture.setOnData((data, first) => socket.send(data, first));
    if (!audioCapture.startRecording()) {
      socket.stopStream();
      throw new Error(audioCapture.error.value ?? 'Failed to start audio');
    }
  } catch (err) {
    failGoLive(err instanceof Error ? err.message : 'Failed to go live');
  }
}

// The episode page's On air tab starts the show with these too.
// `backOnAir`: the card has no row for the page's Continue to On air then.
defineExpose({
  checks: computed(() => soundcheck.value?.steps ?? null),
  backOnAir,
  canGoLive,
  goingLive,
  goLiveError,
  goLive,
});

onUnmounted(() => {
  clearInterval(clock);
  // Left the Studio while Go Live was still connecting: do not leave a
  // broadcast running without its On Air screen.
  if (goingLive.value && !wentLive.value) {
    useStreamSocket().stopStream();
    audioCapture.stopRecording();
  }
});
</script>

<template>
  <div :class="['studio', 'host-page', { embedded }]">
    <template v-if="!embedded">
      <router-link :to="episodePath" class="back-link"
        ><BoardIcon name="back" :size="16" /><span class="sep">&lt; </span>Episode</router-link
      >
      <h1 class="page-title">Studio</h1>
    </template>
    <p
      v-if="countdown && !embedded && !backOnAir"
      data-tour="go-live"
      class="pill status-banner warn countdown"
    >
      <span class="countdown-label"
        ><span class="dot" aria-hidden="true"></span>{{ countdown.label }}</span
      ><span class="countdown-clock">{{ countdown.clock }}</span>
    </p>
    <!-- At the start the countdown turns into Go Live; it blinks until clicked. -->
    <button
      v-if="!backOnAir && !countdown"
      data-tour="go-live"
      type="button"
      :class="['status-banner', 'warn', 'countdown', 'go-live', { ready: canGoLive && !goingLive }]"
      :disabled="!canGoLive || goingLive"
      :aria-label="goLiveName"
      aria-describedby="go-live-label"
      @click="goLive"
    >
      <span id="go-live-label" class="countdown-label"
        ><span class="dot" aria-hidden="true"></span>{{ goLiveLabel }}</span
      ><span class="countdown-clock"
        ><BoardIcon name="broadcast" :size="36" />{{ goLiveName }}</span
      >
    </button>
    <p v-if="goLiveError && !backOnAir" class="field-error" role="alert">{{ goLiveError }}</p>
    <!-- Back on air: one card with the status, the input and the button. -->
    <LiveSetupTest ref="soundcheck" studio :input-only="backOnAir">
      <template v-if="backOnAir" #lead>
        <div class="back-head">
          <p class="pill back-status">
            <span class="dot" aria-hidden="true"></span>Still on air · no audio
          </p>
          <p class="back-text" role="alert">
            Listeners hear silence. Pick your input, then go back on air.
          </p>
        </div>
      </template>
      <template v-if="backOnAir" #default>
        <button type="button" class="back-go" :disabled="!canGoLive || goingLive" @click="goLive">
          <BoardIcon name="broadcast" :size="22" />{{ goLiveName }}
        </button>
        <p v-if="goLiveError" class="field-error" role="alert">{{ goLiveError }}</p>
      </template>
      <template v-if="!backOnAir" #next><slot name="next" /></template>
    </LiveSetupTest>
  </div>
</template>

<style scoped>
.countdown {
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
}

.countdown-label {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font: 700 12px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #fde7b0;
}

.countdown-clock {
  font: 700 3rem/1 var(--font-family);
  font-variant-numeric: tabular-nums;
  color: #fff;
}

/* Back on air: the card's status line and its button. */
.back-head {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.back-status {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  font: 700 12px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #ff8a80;
}

.back-status .dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--color-error);
}

.back-text {
  margin: 0;
  color: #e8e8f0;
  font-size: var(--font-size-md);
}

.back-go {
  align-self: flex-start;
  display: inline-flex;
  align-items: center;
  gap: 10px;
  min-height: 48px;
  padding: 0 22px;
  border: 0;
  border-radius: var(--radius-lg);
  background: var(--color-primary);
  color: #0f0f23;
  font: 700 var(--font-size-md) var(--font-family);
  cursor: pointer;
}

.back-go:disabled {
  background: #2a2a3e;
  color: #8e8ea4;
  cursor: not-allowed;
}

.back-go:focus-visible {
  outline: 3px solid #fff;
  outline-offset: 2px;
}

/* The countdown as Go Live: a button the width of the page. */
.go-live {
  width: 100%;
  color: #fff;
  font: inherit;
  font-weight: var(--font-weight-bold);
  text-align: left;
  cursor: pointer;
}

.go-live .countdown-label,
.go-live .countdown-clock {
  display: inline-flex;
  align-items: center;
  gap: 12px;
  color: inherit;
}

.go-live:disabled {
  cursor: not-allowed;
}

.go-live:disabled .countdown-clock {
  color: #8e8ea4;
}

.go-live:focus-visible {
  outline: 3px solid #fff;
  outline-offset: 2px;
}

/* Ready: it blinks until the host clicks it. */
.go-live.ready {
  border-color: var(--color-primary);
  border-left-color: var(--color-primary);
  animation: go-live-blink 1.2s steps(1, end) infinite;
}

@keyframes go-live-blink {
  50% {
    background-color: var(--color-primary);
    color: #0f0f23;
  }
}

@media (prefers-reduced-motion: reduce) {
  .go-live.ready {
    animation: none;
    background-color: var(--color-primary);
    color: #0f0f23;
  }
}

@media (max-width: 640px) {
  .go-live .countdown-clock {
    font-size: 2.25rem;
  }
}
</style>
