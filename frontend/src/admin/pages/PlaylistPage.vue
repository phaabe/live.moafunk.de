<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { conflictUses, playlistsApi, seriesApi, type BookedTime, type Use } from '../api';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import ConfirmDialog from '../components/playlists/ConfirmDialog.vue';
import JingleDialog from '../components/playlists/JingleDialog.vue';
import NameDialog from '../components/playlists/NameDialog.vue';
import PatternCover from '../components/playlists/PatternCover.vue';
import PlaylistDialog from '../components/playlists/PlaylistDialog.vue';
import PlaySetting from '../components/playlists/PlaySetting.vue';
import SlotDialog, { type SlotDraft } from '../components/playlists/SlotDialog.vue';
import PlaylistTracks from '../components/playlists/PlaylistTracks.vue';
import PlaylistWhen from '../components/playlists/PlaylistWhen.vue';
import TakenDialog from '../components/playlists/TakenDialog.vue';
import { linksInto, listText, targetText } from '../components/playlists/variants';
import {
  DAYS,
  addDays,
  clock,
  countText,
  dateText,
  jingleText,
  mondayOf,
  nextOnAir,
  sizeText,
  timesIn,
  type Block,
} from '../components/playlists/weekPlan';

// Flow screens `playlist` and `playlist-when` (rev 123, 132): one playlist.
// The info card on top has Shuffle and Jingles; Manage jingles opens the
// jingles popup. Under it two tabs: Tracks with the variants, links and who
// links it, and When it plays with its week. From a Playlists card, ?add=tracks
// opens Add tracks and ?book=time opens Add to the week.

const route = useRoute();
const router = useRouter();
const id = Number(route.params.id);
const when = route.name === 'playlist-when';
const startAdding = !when && route.query.add === 'tracks';
const startBooking = when && route.query.book === 'time';
// Only once: a reload or Back does not open the popup again.
if (route.query.add || route.query.book) void router.replace({ query: {} });
const { info, error, change, berlin, plan, canChange } = usePlaylists();

const playlist = computed(() => info.value?.playlists.find((p) => p.id === id));
const standard = computed(() => info.value?.playlists.find((p) => p.standard));
const slots = computed(() => info.value?.slots.filter((s) => s.playlist_id === id) ?? []);
const playing = computed(
  () =>
    !!playlist.value &&
    info.value?.state === 'ok' &&
    !info.value.live &&
    info.value.now?.playlist === playlist.value.name
);
/** " · until 22:00", when the plan says it. */
const until = computed(() =>
  plan.value.playlist?.id === id && plan.value.next ? ` · until ${plan.value.next.from}` : ''
);

const open = ref<'edit' | 'delete' | 'jingles' | null>(null);
/** Add to the week, Book Dub here? or Change this Dub time. */
const slotOpen = ref<{
  draft: SlotDraft;
  mode?: 'book' | 'change';
  free?: { from: string; to: string };
} | null>(null);
/** Taken by: a grey block of the week was clicked. */
const taken = ref<{ block: Block; date: string } | null>(null);
const busy = ref(false);

async function run(what: () => Promise<unknown>) {
  busy.value = true;
  const ok = await change(what);
  busy.value = false;
  if (ok) open.value = slotOpen.value = taken.value = null;
  return ok;
}

// ---------- the week ----------
const thisWeek = computed(() => mondayOf(berlin.value.date));
const weeks = ref(0);
const monday = computed(() => addDays(thisWeek.value, weeks.value * 7));
/** Booked shows: of the next 9 weeks (Next on air) and of the shown week and 8 more (the next free date). */
const shows = ref<BookedTime[]>([]);
const showsError = ref(false);
/** The API answers at most 62 days and adds the day before `from` (a show can end after midnight). */
const SHOW_DAYS = 62;
watch(
  () => `${thisWeek.value} ${monday.value}`,
  async (range) => {
    const starts = weeks.value === 0 ? [thisWeek.value] : [thisWeek.value, monday.value];
    try {
      const parts = await Promise.all(
        starts.map((from) => seriesApi.bookedTimes(from, addDays(from, SHOW_DAYS)))
      );
      if (range !== `${thisWeek.value} ${monday.value}`) return;
      const seen = new Set<string>();
      shows.value = parts
        .flatMap((p) => p.times)
        .filter((t) => {
          const key = `${t.id} ${t.date} ${t.start_time}`;
          return !seen.has(key) && !!seen.add(key);
        });
      showsError.value = false;
    } catch (e) {
      console.error('Failed to load the booked shows:', e);
      showsError.value = true;
    }
  },
  { immediate: true }
);
function moveWeek(by: number | null) {
  weeks.value = by === null ? 0 : weeks.value + by;
}

/** "Fr 20:00–00:00 · Late night + Peak time", or with the date when it is a week or more ahead. */
const nextText = computed(() => {
  const next = info.value && nextOnAir(id, berlin.value, info.value.slots, shows.value);
  if (!next || !playlist.value) return 'Not planned';
  const s = next.block.slot!;
  const soon = next.date < addDays(berlin.value.date, 7);
  const day = soon ? `${DAYS[next.block.day]} ` : `${dateText(next.date)}, `;
  return `Next on air: ${day}${s.start}–${s.end} · ${targetText(s, playlist.value)}`;
});
const timesNow = computed(() => (info.value ? timesIn(thisWeek.value, info.value.slots, id) : 0));
/** "29 tracks · 2 h 25 min · 3 variants" */
const sizeLine = computed(() => {
  const p = playlist.value!;
  const size = sizeText(p.tracks, p.seconds);
  return p.variants.length ? `${size} · ${countText(p.variants.length, 'variant')}` : size;
});

const weekday = (date: string) => (Date.parse(date) - Date.parse(mondayOf(date))) / 86_400_000 + 1;
function addTime() {
  slotOpen.value = { draft: { playlist_id: id } };
}
if (startBooking) addTime();
function changeTime(slot: SlotDraft, date: string) {
  slotOpen.value = { draft: { ...slot, date }, mode: 'change' };
}
function bookHere(date: string, from: number, to: number, free: { from: number; to: number }) {
  slotOpen.value = {
    draft: { playlist_id: id, days: [weekday(date)], start: clock(from), end: clock(to), date },
    mode: 'book',
    free: { from: clock(free.from), to: clock(free.to) },
  };
}

function toggle(key: 'shuffle' | 'jingles') {
  const p = playlist.value!;
  const on = !p[key];
  void change(
    () => playlistsApi.update(id, { [key]: on }),
    () => (p[key] = on)
  );
}

/** Other playlists that link this one or one of its variants. */
const linkedInto = computed(() =>
  playlist.value && info.value ? linksInto(playlist.value, info.value.playlists) : []
);
/** "Dub can't be deleted. Groove links Dub · Late night. Remove that link first." */
const deleteBlocked = ref<string | null>(null);
/** From the links this page knows; on a 409 from the server's uses (link, standard). */
function blockedText(uses: Use[]) {
  const name = playlist.value!.name;
  if (uses.some((u) => u.kind === 'standard'))
    return `${name} can't be deleted. It is the standard playlist. An admin must make another playlist the standard first.`;
  const names = uses.filter((u) => u.kind === 'link').map((u) => u.name);
  const links = linkedInto.value.map(({ by, link }) => `${by.name} links ${link.name}`);
  const why = links.length
    ? listText(links)
    : `${listText(names)} ${names.length === 1 ? 'links' : 'link'} it`;
  const one = (links.length || names.length) === 1;
  return `${name} can't be deleted. ${why}. Remove ${one ? 'that link' : 'those links'} first.`;
}
function askDelete() {
  deleteBlocked.value = linkedInto.value.length ? blockedText([]) : null;
  open.value = 'delete';
}

async function remove() {
  let uses: Use[] | null = null;
  const ok = await run(async () => {
    try {
      await playlistsApi.remove(id);
    } catch (e) {
      uses = conflictUses(e);
      if (!uses) throw e;
    }
  });
  if (uses) {
    open.value = 'delete';
    deleteBlocked.value = blockedText(uses);
  } else if (ok) void router.push({ name: 'playlists' });
}

/** "Its 3 variants and its 3 times on the Timetable are deleted. …" */
const deleteText = computed(() => {
  const variants = playlist.value?.variants.length ?? 0;
  const times = slots.value.length;
  const what = [
    variants && `its ${countText(variants, 'variant')}`,
    times && `its ${countText(times, 'time')} on the Timetable`,
  ].filter(Boolean);
  const text = what.join(' and ');
  return [
    text &&
      `${text[0].toUpperCase()}${text.slice(1)} ${variants + times === 1 ? 'is' : 'are'} deleted.`,
    'Its tracks stay in the track library.',
    'This cannot be undone.',
    times &&
      standard.value?.id !== id &&
      `${standard.value?.name ?? 'Nothing'} plays at those times.`,
  ]
    .filter(Boolean)
    .join(' ');
});

const shuffleText = computed(() => {
  const { shuffle, jingles } = playlist.value!;
  const what = jingles ? 'Tracks and jingles' : 'Tracks';
  return shuffle
    ? `${what} are mixed. Each track plays once before it starts again.`
    : `${what} play from top to bottom. Drag a track to move it.`;
});
</script>

<template>
  <div class="host-page">
    <router-link :to="{ name: 'playlists' }" class="back-link"
      ><BoardIcon name="back" :size="16" />Playlists</router-link
    >
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <p v-else-if="info && !playlist" class="empty">This playlist does not exist.</p>
    <template v-if="info && playlist">
      <section class="board-card pl-info" :aria-label="playlist.name">
        <div class="pl-top">
          <PatternCover :name="playlist.name" class="cover" />
          <div class="pl-top-text">
            <h1 class="page-title">{{ playlist.name }}</h1>
            <p>{{ sizeLine }}</p>
            <span v-if="playing" class="pl-tag playing"
              ><BoardIcon name="music" :size="12" />Playing now{{ until }}</span
            >
          </div>
          <BaseButton variant="secondary" :disabled="!canChange" @click="open = 'edit'"
            ><BoardIcon name="pencil" :size="16" />Edit</BaseButton
          >
        </div>
        <div class="pl-how" data-tour="pl-how">
          <PlaySetting
            icon="shuffle"
            title="Shuffle"
            :on="playlist.shuffle"
            :disabled="!canChange"
            @toggle="toggle('shuffle')"
            >{{ shuffleText }}</PlaySetting
          >
          <div class="pl-rule"></div>
          <PlaySetting
            icon="jingle"
            title="Jingles"
            :on="playlist.jingles"
            :disabled="!canChange"
            @toggle="toggle('jingles')"
            >{{
              playlist.jingles
                ? `${jingleText(playlist)}.`
                : 'No jingles while this playlist plays.'
            }}
            <button type="button" class="change" :disabled="!canChange" @click="open = 'jingles'">
              Manage jingles
            </button></PlaySetting
          >
        </div>
      </section>

      <div class="pl-tabs-row">
        <nav class="pl-tabs" aria-label="Tracks and times" data-tour="pl-tabs">
          <router-link :to="{ name: 'playlist', params: { id } }" :class="{ on: !when }"
            >Tracks · {{ playlist.tracks }}</router-link
          >
          <router-link :to="{ name: 'playlist-when', params: { id } }" :class="{ on: when }"
            >When it plays{{ timesNow ? ` · ${timesNow}× a week` : '' }}</router-link
          >
        </nav>
        <p class="next">{{ nextText }}</p>
      </div>

      <PlaylistWhen
        v-if="when"
        :playlist="playlist"
        :playlists="info.playlists"
        :slots="info.slots"
        :shows="shows"
        :shows-error="showsError"
        :monday="monday"
        :this-week="thisWeek"
        :berlin="berlin"
        :can-change="canChange"
        @week="moveWeek"
        @add="addTime"
        @change="changeTime"
        @book="bookHere"
        @taken="(block, date) => (taken = { block, date })"
      />
      <template v-else>
        <PlaylistTracks
          :playlist="playlist"
          :playlists="info.playlists"
          :slots="info.slots"
          :standard-variants="info.standard_variants ?? []"
          :can-change="canChange"
          :sortable="!playlist.shuffle"
          :start-adding="startAdding"
          :playing="playing && !info.now?.jingle ? info.now?.song_id : null"
          :change="change"
        >
          <template #empty
            >It is skipped until it has tracks.<template v-if="standard && standard.id !== id">
              {{ standard.name }} plays in its place.</template
            ></template
          >
        </PlaylistTracks>
        <section v-if="linkedInto.length" class="board-card">
          <div class="board-card-head">
            <h2 class="board-card-title"><BoardIcon name="link" :size="16" />Linked into</h2>
          </div>
          <p class="pl-col pl-text">
            {{ linkedInto.map(({ by, link }) => `${by.name} links ${link.name}.`).join(' ') }}
            Changes here show up there.
          </p>
        </section>
      </template>

      <NameDialog
        v-if="open === 'edit'"
        :playlist="playlist"
        :playlists="info.playlists"
        :busy="busy"
        @close="open = null"
        @save="(name) => run(() => playlistsApi.update(id, { name }))"
        @remove="askDelete"
      />
      <JingleDialog
        v-else-if="open === 'jingles'"
        :playlist="playlist"
        :busy="busy"
        :can-change="canChange"
        :change="change"
        @close="open = null"
        @save="(jingle_set) => run(() => playlistsApi.update(id, { jingle_set }))"
      />
      <PlaylistDialog
        v-else-if="open === 'delete' && deleteBlocked"
        :title="`Delete ${playlist.name}?`"
        @close="open = null"
      >
        <p>{{ deleteBlocked }}</p>
        <div class="pl-actions">
          <BaseButton data-focus @click="open = null">OK</BaseButton>
        </div>
      </PlaylistDialog>
      <ConfirmDialog
        v-else-if="open === 'delete'"
        :title="`Delete ${playlist.name}?`"
        action="Delete"
        :busy="busy"
        @close="open = null"
        @confirm="remove"
        >{{ deleteText }}</ConfirmDialog
      >
      <SlotDialog
        v-else-if="slotOpen"
        :draft="slotOpen.draft"
        :mode="slotOpen.mode"
        :free="slotOpen.free"
        :playlists="info.playlists"
        :slots="info.slots"
        :week="monday"
        :now="berlin"
        :busy="busy"
        @close="slotOpen = null"
        @save="(slot) => run(() => playlistsApi.saveSlot(slot))"
        @remove="(slotId) => run(() => playlistsApi.removeSlot(slotId))"
      />
      <TakenDialog
        v-else-if="taken"
        :block="taken.block"
        :date="taken.date"
        :playlist="playlist"
        :playlists="info.playlists"
        :slots="info.slots"
        :shows="shows"
        :now="berlin"
        :busy="busy"
        @close="taken = null"
        @share="(slotId, share) => run(() => playlistsApi.shareSlot(slotId, share))"
        @book="(slot) => run(() => playlistsApi.saveSlot(slot))"
      />
    </template>
  </div>
</template>

<style scoped>
.back-link {
  text-decoration: none;
}

.host-page .pl-info {
  display: flex;
  flex-wrap: wrap;
  border-color: #43357f;
}

.pl-top {
  flex: 1 1 340px;
  min-width: 0;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px 20px;
  padding: 20px;
}

.pl-how {
  flex: 1 1 340px;
  min-width: 0;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 10px;
  /* The line sits on top when it wraps, on the left when side by side. */
  margin: -1px 0 0 -1px;
  padding: 14px 20px;
  border-top: 1px solid #2a2a42;
  border-left: 1px solid #2a2a42;
}

.change {
  min-height: 24px;
  padding: 0 4px;
  border: 0;
  background: none;
  color: var(--color-playlist-text);
  font: inherit;
  font-weight: 600;
  text-decoration: underline;
  cursor: pointer;
}

.cover {
  width: 96px;
  height: 96px;
  border-radius: 12px;
}

.pl-top-text {
  flex: 1 1 180px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
}

.pl-top-text h1 {
  max-width: 100%;
  overflow-wrap: anywhere;
}

.pl-top-text p {
  margin: 0;
  color: #c8c8d4;
  font-size: 15px;
  font-weight: 600;
}

.pl-top-text p span {
  white-space: nowrap;
}

.pl-tabs-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 20px;
}

.pl-tabs {
  display: flex;
  gap: 4px;
  border-bottom: 1px solid #2a2a42;
}

.pl-tabs a {
  display: inline-flex;
  align-items: center;
  min-height: 44px;
  padding: 0 16px;
  border-bottom: 3px solid transparent;
  color: #c8c8d4;
  font: 700 15px var(--font-ui);
  text-decoration: none;
  white-space: nowrap;
}

.pl-tabs a:hover {
  color: #fff;
}

.pl-tabs a.on {
  border-bottom-color: var(--color-primary);
  color: #fff;
}

.next {
  margin: 0;
  color: #c8c8d4;
  font-size: 14px;
}
</style>
