<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import {
  conflictUses,
  playlistsApi,
  seriesApi,
  type BookedTime,
  type PlaylistSlot,
  type Use,
} from '../api';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import ConfirmDialog from '../components/playlists/ConfirmDialog.vue';
import NameDialog from '../components/playlists/NameDialog.vue';
import PatternCover from '../components/playlists/PatternCover.vue';
import PlaylistDialog from '../components/playlists/PlaylistDialog.vue';
import PlaylistJingles from '../components/playlists/PlaylistJingles.vue';
import PlaylistTracks from '../components/playlists/PlaylistTracks.vue';
import TakenDialog from '../components/playlists/TakenDialog.vue';
import { linksInto, listText, pickOf, targetText } from '../components/playlists/variants';
import {
  DAYS,
  addDays,
  agoText,
  countText,
  dateText,
  lengthText,
  mondayOf,
  nextOnAir,
  playsLine,
  weekBlocks,
  weekMinutes,
  type Block,
} from '../components/playlists/weekPlan';
import { hoursText } from '../components/timetable/plan';
import SchedulePage from './SchedulePage.vue';

// Flow screens `playlist`, `playlist-when` and `playlist-jingles` (rev 149):
// one playlist. A small row names it; under it one card whose head is three
// tabs with their facts: Tracks with the variants (each with its own Shuffle),
// links and who links it, When it plays with the week and the plan card of
// the Timetable, and Jingles. From a Playlists card, ?add=tracks opens Add
// tracks and ?book=time opens the card for a new time.

const route = useRoute();
const router = useRouter();
const id = Number(route.params.id);
const when = route.name === 'playlist-when';
const jingleTab = route.name === 'playlist-jingles';
const startAdding = route.name === 'playlist' && route.query.add === 'tracks';
const startBooking = when && route.query.book === 'time';
// Only once: a reload or Back does not open the popup again.
if (route.query.add || route.query.book) void router.replace({ query: {} });
const store = usePlaylists();
const { info, error, change, berlin, plan, canChange } = store;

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
const open = ref<'edit' | 'delete' | null>(null);
/** Taken by: a time of another playlist or a show was clicked in the week. */
const taken = ref<{ block: Block; date: string } | null>(null);
const busy = ref(false);

async function run(what: () => Promise<unknown>) {
  busy.value = true;
  const ok = await change(what);
  busy.value = false;
  if (ok) open.value = taken.value = null;
  return ok;
}

// ---------- when it plays ----------
const thisWeek = computed(() => mondayOf(berlin.value.date));
/** Booked shows of the next 9 weeks (what plays next), and of 9 weeks from a clicked time on (the next free date). */
const shows = ref<BookedTime[]>([]);
const showsError = ref(false);
/** The API answers at most 62 days and adds the day before `from` (a show can end after midnight). */
const SHOW_DAYS = 62;
async function loadShows(from: string) {
  try {
    const { times } = await seriesApi.bookedTimes(from, addDays(from, SHOW_DAYS));
    const key = (t: BookedTime) => `${t.id} ${t.date} ${t.start_time}`;
    shows.value = [...new Map([...shows.value, ...times].map((t) => [key(t), t])).values()];
    showsError.value = false;
  } catch (e) {
    console.error('Failed to load the booked shows:', e);
    showsError.value = true;
  }
}
watch(thisWeek, loadShows, { immediate: true });
async function openTaken(block: Block, date: string) {
  if (date > addDays(thisWeek.value, 6)) await loadShows(mondayOf(date));
  taken.value = { block, date };
}

/** This week: how often and how long. */
const week = computed(() => weekMinutes(thisWeek.value, info.value?.slots ?? [], id));
/** "All tracks", "Late night + Peak time", or for random the pick of that date. */
const whatPlays = (s: PlaylistSlot, date: string) =>
  pickOf(s, playlist.value, date)?.name ?? targetText(s, playlist.value);
/** "Next Fr 20:00–00:00 · Late night + Peak time", or with the date when it is a week or more ahead. */
const nextText = computed(() => {
  if (playing.value) {
    // On air: until when and what, if the plan says it.
    const { date, minute } = berlin.value;
    const slot = weekBlocks(mondayOf(date), info.value!.slots, shows.value)
      .flat()
      .find((b) => b.day * 1440 + b.from <= minute && minute < b.day * 1440 + b.to)?.slot;
    const until = plan.value.playlist?.id === id && plan.value.next;
    const what = slot?.playlist_id === id && whatPlays(slot, date);
    return `On air ${until ? `until ${until.from}` : 'now'}${what ? ` · ${what}` : ''}`;
  }
  const next = info.value && nextOnAir(id, berlin.value, info.value.slots, shows.value);
  if (!next || !playlist.value) return '';
  const s = next.block.slot!;
  const soon = next.date < addDays(berlin.value.date, 7);
  const day = soon ? `${DAYS[next.block.day]} ` : `${dateText(next.date)}, `;
  return `Next ${day}${s.start}–${s.end} · ${whatPlays(s, next.date)}`;
});
/** "Updated today, 08:12" */
const updated = computed(() => {
  const ago = agoText(playlist.value!.updated_at, Date.now());
  return `Updated ${ago[0].toLowerCase()}${ago.slice(1)}`;
});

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

/** "3 of 5", "Off" or "No jingles yet". */
const jingleCount = computed(() => {
  const p = playlist.value!;
  const all = info.value?.jingles.tracks ?? 0;
  if (!p.jingles) return 'Off';
  return all ? `${Math.min(p.jingle_picks?.length ?? all, all)} of ${all}` : 'No jingles yet';
});
</script>

<template>
  <div class="host-page">
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <template v-else-if="info && !playlist">
      <router-link :to="{ name: 'playlists' }" class="back-link"
        ><BoardIcon name="back" :size="16" />Playlists</router-link
      >
      <p class="empty">This playlist does not exist.</p>
    </template>
    <template v-if="info && playlist">
      <header class="pl-head">
        <router-link :to="{ name: 'playlists' }" class="pl-back"
          ><BoardIcon name="back" :size="20" /><span class="sep">Playlists</span></router-link
        >
        <PatternCover :id="id" :name="playlist.name" class="cover" />
        <div class="pl-name">
          <div>
            <h1 class="page-title" :title="playlist.name">{{ playlist.name }}</h1>
            <span v-if="playing" class="pl-tag playing"
              ><BoardIcon name="music" :size="12" />Playing now</span
            >
            <span v-else-if="playlist.standard" class="pl-tag">Standard</span>
          </div>
          <p>{{ updated }}</p>
        </div>
        <BaseButton variant="secondary" class="edit" :disabled="!canChange" @click="open = 'edit'"
          ><BoardIcon name="pencil" :size="16" /><span>Edit</span></BaseButton
        >
      </header>
      <p v-if="showsError" class="field-error">Could not load the booked shows.</p>

      <section class="board-card" :aria-label="playlist.name">
        <!-- The dots between the facts are for screen readers, and for phones, which have no icons. -->
        <nav class="pl-tabs" aria-label="Tracks, times and jingles" data-tour="pl-tabs">
          <router-link
            :to="{ name: 'playlist', params: { id } }"
            :class="{ on: !when && !jingleTab }"
            ><b>Tracks</b
            ><span class="facts"
              ><span
                ><i class="sep"> · </i><BoardIcon name="music" :size="16" />{{
                  playlist.tracks || 'No tracks yet'
                }}</span
              ><template v-if="playlist.tracks"
                ><span
                  ><i class="sep"> · </i><BoardIcon name="clock" :size="16" />{{
                    lengthText(playlist.seconds)
                  }}</span
                ><span v-if="playlist.variants.length" class="wide"
                  ><i class="sep"> · </i><BoardIcon name="grid" :size="16" />{{
                    countText(playlist.variants.length, 'variant')
                  }}</span
                ><span class="wide"
                  ><i class="sep"> · </i
                  ><BoardIcon :name="playlist.shuffle ? 'shuffle' : 'list'" :size="16" />{{
                    playlist.shuffle ? 'Shuffle' : 'In order'
                  }}</span
                ></template
              ></span
            ></router-link
          >
          <router-link :to="{ name: 'playlist-when', params: { id } }" :class="{ on: when }"
            ><b>When it plays</b
            ><span class="facts"
              ><span
                ><i class="sep"> · </i><BoardIcon name="calendar" :size="16" /><span
                  v-if="week.times"
                  >{{ week.times }}×<span class="wide"> a week</span> ·
                  {{ hoursText(week.min) }}</span
                ><template v-else>{{
                  slots.length ? 'Not this week' : playsLine(playlist, [])
                }}</template></span
              ><span v-if="nextText" class="next wide"
                ><i class="sep"> · </i><BoardIcon v-if="playing" name="broadcast" :size="16" />{{
                  nextText
                }}</span
              ></span
            ></router-link
          >
          <router-link :to="{ name: 'playlist-jingles', params: { id } }" :class="{ on: jingleTab }"
            ><b>Jingles</b
            ><span class="facts"
              ><span
                ><i class="sep"> · </i><BoardIcon name="jingle" :size="16" />{{ jingleCount }}</span
              ><span v-if="playlist.jingles" class="wide"
                ><i class="sep"> · </i><BoardIcon name="clock" :size="16" />every
                {{ playlist.jingle_minutes }} min</span
              ></span
            ></router-link
          >
        </nav>

        <SchedulePage
          v-if="when"
          :only="playlist"
          :store="store"
          :start-adding="startBooking"
          @taken="openTaken"
        />
        <PlaylistJingles
          v-else-if="jingleTab"
          :playlist="playlist"
          :playlists="info.playlists"
          :can-change="canChange"
          :change="change"
        />
        <PlaylistTracks
          v-else
          :playlist="playlist"
          :playlists="info.playlists"
          :slots="info.slots"
          :standard-variants="info.standard_variants ?? []"
          :can-change="canChange"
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
      </section>
      <section v-if="!when && !jingleTab && linkedInto.length" class="board-card">
        <div class="board-card-head">
          <h2 class="board-card-title"><BoardIcon name="link" :size="16" />Linked into</h2>
        </div>
        <p class="pl-col pl-text">
          {{ linkedInto.map(({ by, link }) => `${by.name} links ${link.name}.`).join(' ') }}
          Changes here show up there.
        </p>
      </section>

      <NameDialog
        v-if="open === 'edit'"
        :playlist="playlist"
        :playlists="info.playlists"
        :busy="busy"
        @close="open = null"
        @save="(name) => run(() => playlistsApi.update(id, { name }))"
        @remove="askDelete"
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

/* One small row: the content under it matters more. */
.pl-head {
  display: flex;
  align-items: center;
  gap: 14px;
  min-height: 48px;
  margin-bottom: -8px;
}

.pl-back {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  margin-right: -10px;
  margin-left: -12px;
  color: #b0b0c4;
}

.pl-back:hover {
  color: #fff;
}

.cover {
  width: 48px;
  height: 48px;
  border-radius: 10px;
}

.pl-name {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.pl-name > div {
  display: flex;
  align-items: center;
  gap: 4px 12px;
}

.pl-name .pl-tag {
  flex: none;
}

/* A long name ends with …: the row stays small. */
.pl-name h1 {
  overflow: hidden;
  font-size: 26px;
  line-height: 1.2;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pl-name p {
  margin: 0;
  color: #a8a8bc;
  font-size: 13px;
}

/* The head of the card: three tabs with their facts. */
.pl-tabs {
  display: grid;
  grid-template-columns: minmax(0, 1.12fr) minmax(0, 1.2fr) minmax(0, 0.8fr);
  border-bottom: 1px solid #2a2a42;
  background: #08081a;
}

.pl-tabs a {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
  padding: 10px 20px 7px;
  border-bottom: 3px solid transparent;
  color: #c8c8d4;
  font-family: var(--font-ui);
  text-decoration: none;
}

.pl-tabs a + a {
  border-left: 1px solid #2a2a42;
}

.pl-tabs a:hover {
  color: #fff;
}

.pl-tabs a.on {
  border-bottom-color: var(--color-primary);
  background: #17172c;
  color: #fff;
}

.pl-tabs b {
  font-size: 16px;
  white-space: nowrap;
}

.facts {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 16px;
  color: #b0b0c4;
  font-size: 14px;
  font-weight: 600;
}

.on .facts {
  color: #e4e4ee;
}

.facts > span {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  white-space: nowrap;
}

.facts svg {
  flex: none;
  color: #9a9ab0;
}

.facts .next {
  min-width: 0;
  white-space: normal;
}

@media (max-width: 760px) {
  .pl-head {
    gap: 10px;
  }

  /* The tag goes to the second line, so the name has the first one. */
  .pl-name {
    flex-flow: row wrap;
    align-items: center;
    gap: 3px 8px;
  }

  .pl-name > div {
    display: contents;
  }

  .pl-name h1 {
    flex: 1 1 100%;
    font-size: 22px;
  }

  .pl-head button.base-button.edit {
    width: 44px;
    padding: 0;
  }

  .edit span {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }

  .pl-tabs {
    grid-template-columns: minmax(0, 1.1fr) minmax(0, 1.05fr) minmax(0, 0.8fr);
  }

  .pl-tabs a {
    gap: 3px;
    padding: 9px 10px 6px;
  }

  .pl-tabs b {
    font-size: 14px;
  }

  .facts {
    gap: 0;
    font-size: 12px;
    font-weight: 400;
  }

  .facts svg,
  .facts .wide {
    display: none;
  }

  .host-page .facts > span + span .sep {
    position: static;
    width: auto;
    height: auto;
    clip: auto;
    font-style: normal;
    white-space: pre;
  }

  .facts > span {
    gap: 0;
  }
}
</style>
