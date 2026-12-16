<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from 'vue';
import { onBeforeRouteLeave, useRoute, useRouter } from 'vue-router';
import {
  seriesApi,
  type SeriesDetail,
  type SeriesEpisode,
  type SeriesHost,
  type SeriesSlot,
} from '../api';
import { useAuthStore } from '../stores/auth';
import BoardIcon from '../components/BoardIcon.vue';
import MyShowCard from '../components/my-show/MyShowCard.vue';
import EpisodeRowsCard from '../components/show-page/EpisodeRowsCard.vue';
import ListSwitch from '../components/show-page/ListSwitch.vue';
import OnAirStrip from '../components/show-page/OnAirStrip.vue';
import ScheduleCard from '../components/show-page/ScheduleCard.vue';
import ShowCard from '../components/show-page/ShowCard.vue';
import { scheduleItems, splitEpisodes } from '../components/show-page/showPage';

// Flow screen `show` (#/shows/<slug>, issue 1051, design D1): one Show
// (series) with what is on air, its Show card and one episode card: the
// Schedule (upcoming episodes and, for its owner, the free slots) or, by the
// Upcoming / Past switch at its top right, the past episodes (rev 71). Every
// host may open it: other hosts read it, only the owner books and edits.
// Edit turns the Show card into the Show form in place (flow `show-edit`).

/** Free slots shown; Book another date books any other date. */
const SLOTS_SHOWN = 3;

const route = useRoute();
const router = useRouter();
const auth = useAuthStore();

const series = ref<SeriesDetail | null>(null);
const error = ref<string | null>(null);
const slots = ref<SeriesSlot[]>([]);
const slotsError = ref<string | null>(null);
const now = ref(Date.now());
const clock = setInterval(() => (now.value = Date.now()), 30000);
onUnmounted(() => clearInterval(clock));

const slug = computed(() => String(route.params.slug));
/** The owner or a co-host: books and manages the episodes. Admins add themselves as a host first. */
const canEdit = computed(() => series.value?.can_edit === true);
/** The caller hosts the Show (owner, co-host): it is under their My Shows. */
const hosting = computed(
  () => !!series.value?.hosts?.some((host) => host.user_id === auth.user?.id)
);
/** Edit is for the Show's hosts and for admins. */
const editable = computed(() => hosting.value || auth.isAdmin);
/** The Show card is the Show form; `dirty`: it has unsaved changes. */
const editing = ref(false);
const dirty = ref(false);
const episodes = computed(() => splitEpisodes(series.value?.episodes ?? []));
/** Upcoming episodes and, for whoever may book, the free slots. */
const schedule = computed(() =>
  scheduleItems(episodes.value.upcoming, canEdit.value ? slots.value : [])
);
/** The episode card's list: the Schedule or the past episodes. */
const list = ref<'upcoming' | 'past'>('upcoming');
const listSwitch = ref<InstanceType<typeof ListSwitch> | null>(null);

/** The switch moves into the other card: keep the keyboard focus on it. */
async function pickList(next: 'upcoming' | 'past') {
  list.value = next;
  await nextTick();
  listSwitch.value?.focus();
}

/** Back to Shows when the Show is under My Shows there, else to Dashboard. */
const back = computed(() =>
  hosting.value ? { to: '/shows', label: 'Shows' } : { to: '/dashboard', label: 'Dashboard' }
);

async function loadSlots(found: SeriesDetail) {
  slots.value = [];
  slotsError.value = null;
  if (!found.can_edit || !found.rhythm) return;
  try {
    slots.value = (await seriesApi.slots(found.slug)).slots.slice(0, SLOTS_SHOWN);
  } catch (e) {
    console.error('Failed to load free slots:', e);
    slotsError.value = 'Could not load the free slots.';
  }
}

async function load() {
  error.value = null;
  try {
    const found = await seriesApi.get(slug.value);
    if (!found) {
      // No such show.
      await router.replace('/shows');
      return;
    }
    series.value = found;
    await loadSlots(found);
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the show';
  }
}

/** Leaving the form with unsaved changes asks once. */
const mayLeave = () => !dirty.value || window.confirm('Discard changes?');

function stopEditing() {
  editing.value = false;
  dirty.value = false;
}

function cancelEdit() {
  if (mayLeave()) stopEditing();
}

/** Saved: the card shows the new details; a new rhythm changes the free slots. */
async function onSaved() {
  stopEditing();
  await load();
}

/** Only hosts book (API `can_edit`): an admin who adds themselves may book at once. */
function onHosts(hosts: SeriesHost[]) {
  if (!series.value) return;
  const canEditNow = hosts.some((host) => host.user_id === auth.user?.id);
  const changed = canEditNow !== canEdit.value;
  series.value = { ...series.value, hosts, can_edit: canEditNow };
  if (changed) void loadSlots(series.value);
}

/** Delete show, or a co-host left: the Show is no longer the host's. */
function onLeft() {
  stopEditing();
  void router.push('/shows');
}

onBeforeRouteLeave(() => mayLeave());

/** A reload or a closed tab with unsaved changes asks too (the browser's own prompt). */
function onBeforeUnload(event: BeforeUnloadEvent) {
  if (!dirty.value) return;
  event.preventDefault();
  event.returnValue = '';
}
window.addEventListener('beforeunload', onBeforeUnload);
onUnmounted(() => window.removeEventListener('beforeunload', onBeforeUnload));

function openEpisode(episode: SeriesEpisode) {
  router.push(`/shows/${episode.id}`);
}

/** Book a free slot, or (null) any date. */
function book(slot: SeriesSlot | null) {
  if (!series.value) return;
  router.push({
    path: `/shows/${series.value.slug}/book`,
    query: slot ? { date: slot.date } : {},
  });
}

watch(
  slug,
  async () => {
    stopEditing();
    await load();
    // A visitor (not a host, not an admin) of a Show with nothing upcoming sees its past episodes.
    const visitor = !canEdit.value && !editable.value;
    list.value = visitor && episodes.value.upcoming.length === 0 ? 'past' : 'upcoming';
  },
  { immediate: true }
);
</script>

<template>
  <div class="show-series-page host-page">
    <router-link :to="back.to" class="back-link"
      ><BoardIcon name="back" :size="16" /><span class="sep">&lt; </span
      >{{ back.label }}</router-link
    >
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <template v-if="series">
      <OnAirStrip data-tour="on-air-strip" :series="series" :owner="canEdit" />
      <MyShowCard
        v-if="editing"
        v-model:dirty="dirty"
        :show="series"
        editing
        @cancel="cancelEdit"
        @saved="onSaved"
        @hosts="onHosts"
        @left="onLeft"
      />
      <ShowCard
        v-else
        data-tour="show-head"
        :series="series"
        :editable="editable"
        @edit="editing = true"
      />

      <ScheduleCard
        v-if="list === 'upcoming'"
        data-tour="schedule"
        :items="schedule"
        :mine="canEdit"
        :now="now"
        :error="slotsError"
        :no-rhythm="!series.rhythm"
        @open="openEpisode"
        @book="book"
      >
        <template #switch
          ><ListSwitch
            ref="listSwitch"
            data-tour="list-switch"
            :model-value="list"
            @update:model-value="pickList"
        /></template>
      </ScheduleCard>
      <EpisodeRowsCard
        v-else
        title="Past episodes"
        kind="past"
        :episodes="episodes.past"
        :mine="canEdit"
        :cover-url="series.cover_url"
        :cover-srcset="series.cover_srcset"
        empty="No past episodes yet."
      >
        <template #switch
          ><ListSwitch
            ref="listSwitch"
            data-tour="list-switch"
            :model-value="list"
            @update:model-value="pickList"
        /></template>
      </EpisodeRowsCard>
    </template>
  </div>
</template>
