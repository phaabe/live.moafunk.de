<script setup lang="ts">
import { computed, defineAsyncComponent, onUnmounted, provide, ref, useId, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { BaseButton, BaseModal } from '@shared/components';
import {
  announcementsApi,
  calendarApi,
  rerunsApi,
  seriesApi,
  showsApi,
  streamApi,
  telegramOnAirApi,
  type Announcement,
  type AnnouncementSlot,
  type AnnouncementStatus,
  type EpisodeReruns,
  type ServiceSettings,
  type ShowDetail,
  type TelegramOnAir,
} from '../api';
import { useAuthStore } from '../stores/auth';
import { useTourStore } from '../stores/tour';
import { STEP_TOURS, tourFor } from '../tour/tours';
import {
  liveStreamShowId,
  studioSoundcheckResult,
  useHostFlow,
  type SoundcheckStep,
} from '../composables';
import AnnounceComposer from '../components/AnnounceComposer.vue';
import EpisodeRecordingCard from '../components/EpisodeRecordingCard.vue';
import PromotionCard from '../components/PromotionCard.vue';
import BoardIcon from '../components/BoardIcon.vue';
import CalendarAskDialog from '../components/calendar/CalendarAskDialog.vue';
import EpisodeHeading from '../components/episode/EpisodeHeading.vue';
import EpisodeListen from '../components/episode/EpisodeListen.vue';
import EpisodeTabs from '../components/episode/EpisodeTabs.vue';
import OnAirView from '../components/episode/OnAirView.vue';
import ShowTimeCard from '../components/episode/ShowTimeCard.vue';
import SoundcheckCard from '../components/episode/SoundcheckCard.vue';
import StudioView from '../components/episode/StudioView.vue';
import EpisodeIcon from '../components/episode/EpisodeIcon.vue';
import RerunsCard from '../components/episode/RerunsCard.vue';
import { briefsOf, rerunText } from '../reruns';
import { episodeTimes, TAB } from '../components/episode/phase';
import {
  EPISODE_TABS,
  recordingItems,
  showClock,
  socialItems,
  soundcheckItems,
} from '../components/episode/tabs';
import { useEpisode } from '../components/episode/useEpisode';
import { openReplaceFile } from '../replaceFile';
import { useLiveSession } from '../liveSession';
import { SLOT_NAMES } from '../promotion';

// The one episode page (/shows/<id>), #1052: a heading box with the Instagram
// box, then the three steps as one arrow bar (Soundcheck, On air, Recording;
// flow rev 73) above one main card, in one layout for upcoming, on air and ended episodes.
// The Studio (soundcheck and Go Live) opens inside the page as the Soundcheck
// tab. On air has no soundcheck: it starts the show with the Studio's Go Live, or
// warns and leads to Soundcheck, then shows the live panel. After the show the
// Recording card holds the recording. Another host's
// episode is a page to look at (EpisodeListen): no step bar, no Studio, no cards.
// A live episode's Soundcheck and On air tabs always show the Studio card
// and the live panel: working in the host's own tab, else read-only with what
// the host's browser saved (StudioView, OnAirView).

const FlowLive = defineAsyncComponent(() => import('./flow/FlowLive.vue'));
const StudioOnAir = defineAsyncComponent(() => import('./flow/StudioOnAir.vue'));
provide(EPISODE_TABS, true);

const route = useRoute();
const router = useRouter();
const auth = useAuthStore();
const tourStore = useTourStore();
const hostFlow = useHostFlow();
const { ended: liveEnded, session: liveSession } = useLiveSession();

const show = ref<ShowDetail | null>(null);
const error = ref<string | null>(null);
const busy = ref(false);
/** The host's own announcements; for another host only where each slot is. */
const announcements = ref<(Announcement | AnnouncementStatus)[]>([]);
const paused = ref(false);
/** Admin switches; off reads "temporarily not available". */
const services = ref<ServiceSettings>({ soundcloud: true, instagram: true });
/** The on-air Telegram message (#1056); undefined on another host's episode. */
const telegram = ref<TelegramOnAir | null | undefined>(undefined);
const telegramOff = ref(true);
/** The slot whose post widget is open in the popup. */
const composing = ref<AnnouncementSlot | null>(null);
let poll: ReturnType<typeof setTimeout> | null = null;

const id = computed(() => Number(route.params.id));
/** One of the episode's hosts (#1047): owner, co-host or episode co-host. */
const isMine = computed(() => !!show.value?.can_edit);
/** Who sends the stream while the episode is on air; null when the server cannot say. */
const onAirUser = ref<string | null>(null);
/** This host went live with the episode (maybe in another tab); a co-host who did not gets Listen live. */
const mineOnAir = computed(
  () =>
    isMine.value &&
    !!show.value?.on_air &&
    (onAirUser.value === null || onAirUser.value === auth.user?.username)
);

async function loadOnAirUser() {
  try {
    const status = await streamApi.status();
    onAirUser.value = status.active ? (status.user ?? null) : null;
  } catch {
    onAirUser.value = null;
  }
}
const showName = computed(() => show.value?.series_name ?? show.value?.title ?? '');
const backTo = computed(() =>
  show.value?.series_slug ? `/shows/${show.value.series_slug}` : '/shows'
);
/** The Studio soundcheck passed in this tab for this episode (the Studio does not save it). */
const tested = computed(
  () => !!show.value && hostFlow.showId.value === show.value.id && hostFlow.liveTestPassed.value
);
const { now, phase, recording, segments, step } = useEpisode(show, announcements, tested);
/** Another host's episode is a page to look at in every phase (flow rev 91, rev 110): no step bar, no cards. */
const listening = computed(() => !!show.value && !isMine.value);
/** Another host's episode has its own help tour: before and during the show, or for listening once finished. */
watch(
  () => (!listening.value ? null : phase.value === 'post' ? 'listen' : 'view'),
  (variant) => (tourStore.variant = variant),
  { immediate: true }
);

/** The ? on each step of the bar, for the episode's hosts; an admin may turn a step's tour off. */
const stepHelp = computed(() =>
  STEP_TOURS.map((key) => (isMine.value ? tourFor(key, auth.user?.role, tourStore.texts) : null))
);
/** A step's ? opens that step first, then walks through the parts of its card. */
function openStepHelp(i: number) {
  const tour = stepHelp.value[i];
  if (!tour) return;
  picked.value = i;
  void tourStore.startWhenShown(STEP_TOURS[i], tour);
}

/** End Episode on On Air or in the on-air bar opened this page (flow rev 117). */
function endedOnAir(): boolean {
  const state = router.options.history.state as { episodeEnded?: number } | null;
  return state?.episodeEnded === id.value;
}
/** Start show now on Book Slot opens the new episode on its Soundcheck tab. */
function bookedNow(): boolean {
  const state = router.options.history.state as { episodeSoundcheck?: number } | null;
  return state?.episodeSoundcheck === id.value;
}
/** The episode ended in this tab: Recording shows and the page waits for the file. */
const ended = ref(false);
/** End Episode was sent, the server still has the episode on air: On air stays open (flow rev 117). */
const stopping = ref(false);
/** A new key once the stream stopped: the Recording card opens fresh, on its File row. */
const recordingKey = ref(0);

/** "Save this episode to your calendar?" (flow rev 113): Book on Book Slot opened this episode. */
const askCalendar = ref(false);
async function askAfterBooking() {
  const state = router.options.history.state as { episodeBooked?: number } | null;
  if (state?.episodeBooked !== id.value || !isMine.value) return;
  // Once: a reload of the page does not ask again.
  window.history.replaceState({ ...state, episodeBooked: null }, '');
  try {
    askCalendar.value = (await calendarApi.get()).ask_after_booking;
  } catch {
    // Without the setting the episode just opens; Add to calendar stays in the heading.
  }
}

async function load(reset: boolean) {
  error.value = null;
  try {
    show.value = await showsApi.get(id.value);
    if (show.value.on_air) await loadOnAirUser();
    if (reset) {
      ended.value = stopping.value = endedOnAir();
      picked.value = ended.value ? TAB.onAir : bookedNow() ? TAB.soundcheck : null;
      void askAfterBooking();
    }
    if (stopping.value && !show.value.on_air) {
      stopping.value = false;
      picked.value = TAB.recording;
      recordingKey.value++;
    }
    if (isMine.value) await loadPromotion();
    else await loadSlots();
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the episode';
  }
  schedulePoll();
}

/** When the app plays the episode again (flow rev 124); null when the server cannot say. */
const reruns = ref<EpisodeReruns | null>(null);
async function loadReruns() {
  try {
    reruns.value = await rerunsApi.episode(id.value);
  } catch (e) {
    console.error('Failed to load the reruns:', e);
    reruns.value = null;
  }
}
watch(id, loadReruns, { immediate: true });
const rerunsLine = computed(() => reruns.value && rerunText(briefsOf(reruns.value.reruns)));

/** Another host's episode: where each slot is; no text, image or error. */
async function loadSlots() {
  telegram.value = undefined;
  try {
    announcements.value = await announcementsApi.status(id.value);
  } catch {
    // The Instagram card then reads "Not set up"; the rest still shows.
    announcements.value = [];
  }
}

async function loadPromotion() {
  const [list, meta, onair] = await Promise.all([
    announcementsApi.list(id.value),
    announcementsApi.meta(id.value),
    telegramOnAirApi.get(id.value),
  ]);
  announcements.value = list;
  paused.value = meta.paused;
  services.value = meta.services;
  telegram.value = onair;
  telegramOff.value = !meta.telegram;
}

async function reloadPromotion() {
  try {
    await loadPromotion();
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the announcements';
  }
}

const trackPublic = computed(() => !!show.value?.soundcloud_public);

const openComposer = (slot: AnnouncementSlot) => (composing.value = slot);

/** The post widget saved: close it and show the new state. */
async function composed() {
  composing.value = null;
  await reloadPromotion();
}

// ─── Tabs ───────────────────────────────────────────────────────────────────
const panelId = useId();
/** The tab the host picked (0–3); null follows the current step. */
const picked = ref<number | null>(null);
/** The step to go back to when Instagram closes (flow rev 74). */
const igReturn = ref<number | null>(null);

/** While the recording is processing after the show, look again every 10 s.
 * While another tab sends the episode (or it may start), every 15 s: the
 * read-only live panel shows what the host's browser saved. */
function schedulePoll() {
  if (poll) clearTimeout(poll);
  poll = null;
  const waiting = ended.value || phase.value === 'post';
  if (stopping.value) {
    poll = setTimeout(() => load(false), 1000);
  } else if (waiting && recording.value.state === 'processing') {
    poll = setTimeout(() => load(false), 10000);
  } else if ((show.value?.on_air || phase.value === 'live') && !liveHere.value) {
    poll = setTimeout(() => load(false), 15000);
  }
}

watch(id, () => load(true), { immediate: true });
onUnmounted(() => {
  if (poll) clearTimeout(poll);
  tourStore.variant = null;
});

/** This browser tab sends this episode's stream. `now` makes it look again every second. */
const liveHere = computed(() => {
  void now.value;
  return !!show.value && liveStreamShowId() === show.value.id;
});
/** This browser tab is live with another episode: its Studio stays as it is. */
const otherLive = computed(() => {
  void now.value;
  const live = liveStreamShowId();
  return live !== null && live !== show.value?.id;
});
const onAirNow = computed(() => !!show.value?.on_air || liveHere.value);

const tab = computed(() => {
  if (picked.value !== null) return picked.value;
  if (liveHere.value) return TAB.onAir;
  const i = segments.value.findIndex((s) => s.state === 'now');
  // A finished episode has every step done: open its last one, Recording.
  return i < 0 ? TAB.recording : i;
});

/** The Studio may open on this page: the rules of its own route gate. */
const studioAllowed = computed(() => {
  const s = show.value;
  return (
    !!s &&
    isMine.value &&
    s.stream_mode !== 'prerecorded' &&
    !s.prerecorded_confirmed_at &&
    phase.value !== 'post' &&
    !liveHere.value &&
    !otherLive.value
  );
});
/** The Studio (soundcheck, input, Go Live) is the Soundcheck tab's page, also after the start.
 * On air shows only the live panel; until then its card leads here. */
/** From 30 min before the start, Go Live warns about a missing soundcheck or input. */
const studioOpenNow = computed(() => {
  const openMs = show.value ? episodeTimes(show.value).openMs : null;
  return openMs !== null && now.value >= openMs;
});
/** The Studio opens at once on the Soundcheck tab, also days before the show:
 * the browser then asks for the microphone (flow rev 74). */
const studioTab = computed(() => studioAllowed.value && tab.value === TAB.soundcheck);
/** A soundcheck passed in this browser tab counts for every episode: the Studio then
 * loads behind any tab, so On air has Go Live without a visit to Soundcheck first. */
const studioWanted = computed(
  () =>
    studioTab.value || (studioAllowed.value && !show.value?.on_air && hostFlow.liveTestPassed.value)
);
/** Radio first (flow rev 69): Soundcheck leads on to On air until the show ends. */
const showContinue = computed(
  () => isMine.value && phase.value !== 'post' && tab.value === TAB.soundcheck
);
/** Instagram is open: the step bar hides and the main card shows only Instagram. */
const igOpen = computed(() => tab.value === TAB.instagram);
function openInstagram() {
  rerunsOpen.value = false;
  if (igOpen.value) return;
  igReturn.value = picked.value;
  picked.value = TAB.instagram;
}
/** Done, or another click on the Instagram box: back to the step from before. */
function closeInstagram() {
  picked.value = igReturn.value;
  igReturn.value = null;
}
const toggleInstagram = () => (igOpen.value ? closeInstagram() : openInstagram());
/** Reruns is open like Instagram: no step bar, the main card shows only Reruns. */
const rerunsOpen = ref(false);
function toggleReruns() {
  if (igOpen.value) closeInstagram();
  rerunsOpen.value = !rerunsOpen.value;
}
/** The live panel is the On air page while this browser tab is live. */
const onAirHere = computed(() => liveHere.value && hostFlow.showId.value === show.value?.id);

/** Mounted on first open, then kept: the checks and the audio input survive a tab switch. */
const studioMounted = ref(false);
const studio = ref<{
  checks: SoundcheckStep[] | null;
  canGoLive: boolean;
  goingLive: boolean;
  goLiveError: string | null;
  goLive: () => Promise<void>;
  backOnAir: boolean;
} | null>(null);
/** Flow rev 84: in the open Studio card, Continue sits in its button row. */
const continueInStudio = computed(
  () => studioMounted.value && studioTab.value && !!studio.value && !studio.value.backOnAir
);
watch(
  studioWanted,
  async (want) => {
    if (want && !studioMounted.value && (await selectForStudio())) studioMounted.value = true;
  },
  { immediate: true }
);
// Gone live, ended or closed: the Studio goes, as it did when On Air opened.
watch(studioAllowed, (ok) => {
  if (!ok) studioMounted.value = false;
});

const tabSocial = computed(() => socialItems(announcements.value, trackPublic.value));
const tabSoundcheck = computed(() =>
  show.value
    ? soundcheckItems(
        show.value,
        phase.value,
        tested.value,
        studio.value?.checks ?? show.value.studio_log?.soundcheck?.checks ?? null
      )
    : []
);

/** Another host's episode on air: the public stream. */
const LISTEN = 'https://live.moafunk.de';

// ─── Go Live on the On air tab (the host's own live episode) ─────────────
const prerecorded = computed(() => show.value?.stream_mode === 'prerecorded');
/** Go Live in the live panel's bar: own live episode, not on air, not over. */
const showGoLive = computed(
  () => isMine.value && !prerecorded.value && !show.value?.on_air && phase.value !== 'post'
);
const goLiveWarn = computed(() => {
  if (!showGoLive.value || !studioOpenNow.value) return '';
  if (studio.value?.canGoLive || studio.value?.goingLive) return '';
  if (!tested.value) {
    const { problem, canOverride } = studioSoundcheckResult;
    if (!problem.value) return 'No soundcheck in this browser yet. Do it before you go live.';
    return canOverride.value
      ? `${problem.value} Or press “Confirm anyway” in the Soundcheck tab.`
      : problem.value;
  }
  if (phase.value === 'live') return 'Your audio input is off. Pick it in the Soundcheck tab.';
  return '';
});
const showTimeAlert = computed(() => {
  const failed = showGoLive.value ? studio.value?.goLiveError : null;
  if (failed) return { chip: 'Go Live failed', text: failed };
  return goLiveWarn.value ? { chip: 'Soundcheck', text: goLiveWarn.value } : null;
});
/** When the stream started: this tab's live session, else what the host's tab saved. */
const liveSince = computed(() => {
  const session = liveSession.value;
  if (session && liveHere.value && session.showId === show.value?.id) return session.since;
  const log = show.value?.studio_log?.on_air;
  return log && !log.ended ? log.since : null;
});
const tabClock = computed(() =>
  show.value
    ? showClock(show.value, phase.value, now.value, onAirNow.value, liveSince.value)
    : { kind: 'pre' as const, clock: '', sub: '' }
);
const tabRecording = computed(() =>
  show.value
    ? recordingItems(
        show.value,
        phase.value,
        recording.value,
        onAirNow.value,
        !services.value.soundcloud
      )
    : []
);

/** The step bar and the Instagram box in the heading share their data. */
const tabsProps = computed(() => ({
  segments: segments.value,
  selected: tab.value,
  social: tabSocial.value,
  soundcheck: tabSoundcheck.value,
  clock: tabClock.value,
  recording: tabRecording.value,
  panelId,
}));

/** Select this episode for the Studio, so it uses it even when the host has several. */
async function selectForStudio(): Promise<boolean> {
  if (!show.value) return false;
  try {
    let mine = hostFlow.shows.value.find((s) => s.id === show.value?.id);
    if (!mine) {
      await hostFlow.fetchMyShow();
      mine = hostFlow.shows.value.find((s) => s.id === show.value?.id);
    }
    if (!mine) throw new Error('This episode is not assigned to you');
    hostFlow.selectShow(mine);
    hostFlow.selectMode('live');
    return true;
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not open the Studio';
    return false;
  }
}

/** Go Live worked (Studio or On air tab): On air shows the live panel. */
function wentLive() {
  picked.value = null;
  void load(false);
}

/** End Episode in the live panel or the on-air bar: On air until the server stopped the stream, then Recording. */
async function endedHere() {
  ended.value = stopping.value = true;
  picked.value = TAB.onAir;
  await load(false);
}
watch(liveEnded, (e) => {
  if (e && e.showId === show.value?.id) void endedHere();
});

/** The question names what goes: the date before the start, else the recording too. */
function deleteQuestion(): string {
  if (phase.value === 'pre') return 'Delete this episode? Its date is free again.';
  if (!show.value?.latest_recording) return 'Delete this episode? It has no recording.';
  return 'Delete this episode with its recording and reruns? Sent Instagram posts and the SoundCloud track stay.';
}

async function deleteEpisode() {
  if (!show.value || !window.confirm(deleteQuestion())) return;
  busy.value = true;
  try {
    const result = await seriesApi.cancelBooking(show.value.id);
    await router.push(result.series_slug ? `/shows/${result.series_slug}` : '/shows');
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not delete the episode';
  } finally {
    busy.value = false;
  }
}

function replaceFile() {
  const s = show.value;
  if (!s?.series_slug || !s.start_time || !s.end_time) return;
  openReplaceFile(router, s.series_slug, {
    id: s.id,
    date: s.date,
    start_time: s.start_time,
    end_time: s.end_time,
  });
}
</script>

<template>
  <div v-if="show" class="episode-page host-page">
    <!-- Heading box with the Instagram box, the step bar and one main card -->
    <router-link :to="backTo" class="back-link"
      ><BoardIcon name="back" :size="16" /><span class="sep">&lt; </span>{{ showName }}</router-link
    >
    <EpisodeHeading
      data-tour="episode"
      :show="show"
      :phase="phase"
      :can-edit="isMine"
      @saved="load(true)"
      @hosts="show.hosts = $event"
      @left="router.push('/dashboard')"
    >
      <!-- Delete episode in every phase; greyed while on air (the backend refuses too). -->
      <template v-if="show.can_manage" #danger>
        <BaseButton
          variant="danger"
          class="quiet-danger"
          :disabled="busy || !!show.on_air"
          @click="deleteEpisode"
        >
          <BoardIcon name="close" :size="16" />Delete episode
        </BaseButton>
        <p v-if="show.on_air">End Episode first.</p>
      </template>
      <template v-if="!listening" #side>
        <EpisodeTabs instagram v-bind="tabsProps" @select="toggleInstagram" />
        <button
          v-if="rerunsLine"
          type="button"
          :class="['ep-reruns-box', { sel: rerunsOpen }]"
          aria-label="Reruns"
          :aria-expanded="rerunsOpen"
          @click="toggleReruns"
        >
          <span class="tn"><BoardIcon name="repeat" :size="16" />Reruns</span>
          <span class="tb">{{ rerunsLine }}</span>
        </button>
      </template>
    </EpisodeHeading>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <EpisodeListen
      v-if="listening"
      :show="show"
      :phase="phase"
      :recording="recording"
      :announcements="announcements"
      :reruns="rerunsLine"
    />
    <EpisodeTabs
      v-else-if="!igOpen && !rerunsOpen"
      v-bind="tabsProps"
      :help="stepHelp.map(Boolean)"
      @select="picked = $event"
      @help="openStepHelp"
    />
    <div v-if="rerunsOpen && reruns" class="ep-reruns">
      <RerunsCard :show-id="show.id" :data="reruns" @changed="reruns = $event" />
      <div class="ep-continue">
        <BaseButton @click="rerunsOpen = false">Done</BaseButton>
      </div>
    </div>
    <div
      v-if="!listening"
      v-show="!rerunsOpen"
      :id="panelId"
      class="ep-main"
      :role="igOpen ? 'region' : 'tabpanel'"
      :aria-labelledby="`${panelId}-tab-${tab}`"
    >
      <PromotionCard
        v-show="tab === TAB.instagram"
        :show="show"
        :phase="phase"
        :state="step(TAB.instagram)"
        :announcements="announcements"
        :paused="paused"
        :instagram-off="!services.instagram"
        :read-only="!isMine"
        :telegram="telegram"
        :telegram-off="telegramOff"
        @compose="openComposer"
      />
      <SoundcheckCard
        v-if="prerecorded"
        v-show="tab === TAB.soundcheck"
        :show="show"
        :phase="phase"
        :state="step(TAB.soundcheck)"
        :busy="busy"
        :read-only="!isMine"
        @replace-file="replaceFile"
      />
      <ShowTimeCard
        v-if="prerecorded"
        v-show="tab === TAB.onAir"
        :show="show"
        :phase="phase"
        :state="step(TAB.onAir)"
        :now="now"
        :read-only="!isMine"
      />
      <EpisodeRecordingCard
        v-show="tab === TAB.recording"
        :key="recordingKey"
        :show="show"
        :phase="phase"
        :state="step(TAB.recording)"
        :recording="recording"
        :soundcloud-off="!services.soundcloud"
        :read-only="!isMine"
        @uploaded="load(false)"
        @changed="load(false)"
        @social="openInstagram"
      />
      <section
        v-if="studioMounted"
        v-show="studioTab"
        :class="['ep-embed', step(tab)]"
        aria-label="Studio"
      >
        <FlowLive ref="studio" embedded @live="wentLive">
          <template v-if="showContinue" #next>
            <BaseButton :variant="tested ? 'primary' : 'secondary'" @click="picked = TAB.onAir">
              <BoardIcon name="broadcast" />Continue to On air
            </BaseButton>
          </template>
        </FlowLive>
      </section>
      <section
        v-if="onAirHere"
        v-show="tab === TAB.onAir"
        class="ep-embed now"
        aria-label="Live Panel"
      >
        <StudioOnAir embedded :shown="tab === TAB.onAir" />
      </section>
      <section
        v-if="!prerecorded && !studioAllowed"
        v-show="tab === TAB.soundcheck"
        :class="['ep-embed', step(TAB.soundcheck)]"
        aria-label="Studio"
      >
        <StudioView :show="show" :phase="phase" />
      </section>
      <section
        v-if="!prerecorded && !onAirHere"
        v-show="tab === TAB.onAir"
        :class="['ep-embed', step(TAB.onAir)]"
        aria-label="Live Panel"
      >
        <OnAirView
          :show="show"
          :phase="phase"
          :now="now"
          :alert="showTimeAlert"
          :shown="tab === TAB.onAir"
        >
          <!-- End Episode turns until the server stopped the stream (flow rev 117). -->
          <template v-if="stopping" #end>
            <div class="end">
              <BaseButton variant="danger" class="xl" loading>End Episode</BaseButton>
            </div>
          </template>
          <template v-else-if="show.on_air && !mineOnAir" #end>
            <div class="end">
              <a class="listen" :href="LISTEN" target="_blank" rel="noopener"
                >Listen live<EpisodeIcon name="external"
              /></a>
            </div>
          </template>
          <template v-else-if="isMine && (show.on_air || showGoLive)" #end>
            <div class="end">
              <BaseButton
                v-if="show.on_air"
                class="xl"
                :loading="busy"
                @click="picked = TAB.soundcheck"
              >
                <BoardIcon name="broadcast" />Back to On Air
              </BaseButton>
              <BaseButton
                v-else-if="goLiveWarn"
                variant="secondary"
                class="xl"
                @click="picked = TAB.soundcheck"
              >
                <BoardIcon name="mic" />Go to Soundcheck
              </BaseButton>
              <!-- At the start it blinks until clicked. -->
              <!-- Yellow only while On air is the current step. -->
              <BaseButton
                v-else
                :variant="step(TAB.onAir) === 'now' ? 'primary' : 'secondary'"
                :class="['xl', { blink: studio?.canGoLive && !studio?.goingLive }]"
                :disabled="!studio?.canGoLive"
                :loading="!!studio?.goingLive"
                @click="studio?.goLive()"
              >
                <BoardIcon name="broadcast" />Go Live
              </BaseButton>
            </div>
          </template>
        </OnAirView>
      </section>
    </div>
    <div v-if="showContinue && !continueInStudio" class="ep-continue">
      <BaseButton
        :variant="tab === TAB.soundcheck && tested ? 'primary' : 'secondary'"
        @click="picked = TAB.onAir"
      >
        <BoardIcon name="broadcast" />Continue to On air
      </BaseButton>
    </div>
    <div v-if="igOpen" class="ep-continue">
      <BaseButton variant="secondary" @click="closeInstagram">Done</BaseButton>
    </div>
    <BaseModal
      :open="!!composing"
      :title="composing ? SLOT_NAMES[composing] : ''"
      size="xl"
      @close="composing = null"
    >
      <div v-if="composing" class="host-page">
        <AnnounceComposer
          :show-id="show.id"
          :slot="composing"
          @done="composed"
          @cancel="composing = null"
        />
      </div>
    </BaseModal>
    <!-- Not over a running help tour: on a first visit the tour opens by itself. -->
    <CalendarAskDialog
      v-if="askCalendar && !tourStore.step"
      :show="show"
      @close="askCalendar = false"
    />
  </div>
  <p v-else-if="error" class="field-error" role="alert">{{ error }}</p>
</template>

<style scoped>
.ep-main {
  display: flex;
  flex-direction: column;
}

/* The Reruns box under the Instagram box: the same look. */
.ep-reruns-box {
  display: flex;
  align-items: center;
  gap: 16px;
  margin: 0;
  padding: 10px 14px 12px;
  border: 1.5px solid #34344c;
  border-radius: var(--radius-xl);
  background: #16162e;
  color: #ddd;
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.ep-reruns-box:hover {
  background: #1d1d3a;
}

.ep-reruns-box.sel {
  border-color: #8e8ea4;
  background: #2a2a4c;
}

.ep-reruns-box:focus-visible {
  outline: 3px solid #fff;
  outline-offset: 3px;
}

.ep-reruns-box .tn {
  display: flex;
  align-items: center;
  gap: 8px;
  font: 700 12px var(--font-family);
  letter-spacing: 0.12em;
  text-transform: uppercase;
}

.ep-reruns-box .tn svg {
  color: #8e8ea4;
}

.ep-reruns-box .tb {
  font-size: 14px;
}

.ep-continue {
  display: flex;
  justify-content: flex-end;
  margin-top: var(--spacing-lg);
}

/* The Studio and the live panel in the main card. The frame stays gray: the
   step bar shows the step's colour. */
.ep-embed {
  padding: var(--spacing-lg);
  border: 2px solid #34344c;
  border-radius: var(--radius-xl);
  background: var(--color-surface);
}

/* Listen live: another host's episode on air. */
.listen {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 52px;
  padding: 0 24px;
  border: 1px solid #4a4a60;
  border-radius: var(--radius-lg);
  color: #eee;
  font: 700 15px/1 var(--font-family);
  letter-spacing: 0.06em;
  text-transform: uppercase;
  text-decoration: none;
}

.listen:hover {
  border-color: #fff;
}

/* Go Live in the live panel's bar blinks until clicked. */
.blink {
  animation: go-live-blink 1.2s steps(1, end) infinite;
}

@keyframes go-live-blink {
  50% {
    opacity: 0.35;
  }
}

@media (prefers-reduced-motion: reduce) {
  .blink {
    animation: none;
  }
}

@media (max-width: 640px) {
  .ep-embed {
    padding: var(--spacing-sm);
  }
}
</style>
