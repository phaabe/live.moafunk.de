<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import {
  conflictNames,
  conflictUses,
  playlistsApi,
  type Playlist,
  type PlaylistSlot,
  type TrackItem,
  type Use,
} from '../../api';
import { setLength } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import AddTracksDialog from './AddTracksDialog.vue';
import ListenButton from './ListenButton.vue';
import OnOffSwitch from './OnOffSwitch.vue';
import PlaylistDialog from './PlaylistDialog.vue';
import { stopListening } from './listen';
import { linksInto, listText, usesText, variantColor, variantUses } from './variants';
import { agoText, berlinAt, countText, dateText, sizeText } from './weekPlan';

// Flow screen `playlist` (rev 123), the Tracks tab: All tracks and one tab
// per variant, search and a column chooser, the table with own tracks and one
// read-only group per link, and the popups playlist-add,
// playlist-remove-track, playlist-variant-delete.
const props = defineProps<{
  playlist: Playlist;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  /** The variants the standard plays in the empty hours. */
  standardVariants: number[];
  canChange: boolean;
  /** The song on the stream, when it comes from this playlist. */
  playing?: string | null;
  /** Add tracks is open at first (Add tracks on a Playlists card). */
  startAdding?: boolean;
  change: (run: () => Promise<unknown>, show?: () => void) => Promise<boolean>;
}>();

const FIRST = 50;
const id = computed(() => props.playlist.id);

// ---------- tracks ----------
const tracks = ref<TrackItem[] | null>(null);
const error = ref<string | null>(null);
async function load() {
  try {
    tracks.value = await playlistsApi.tracks(id.value);
    error.value = null;
  } catch (e) {
    console.error('Failed to load the tracks:', e);
    if (!tracks.value) error.value = 'Could not load the tracks.';
  }
}
/** A new count anywhere loads the list again. */
const sizes = computed(() =>
  [props.playlist, ...props.playlist.variants, ...props.playlist.links]
    .map((x) => `${x.id}:${x.tracks}`)
    .join()
);
watch(sizes, load, { immediate: true });

const isOwn = (t: TrackItem) => !t.source || 'own' in t.source;
const linkOf = (t: TrackItem) => (t.source && 'link_id' in t.source ? t.source.link_id : null);

// ---------- tabs ----------
/** null = All tracks. */
const tab = ref<number | null>(null);
const variant = computed(() => props.playlist.variants.find((v) => v.id === tab.value) ?? null);
watch(
  () => props.playlist.variants.map((v) => v.id).join(),
  () => {
    if (tab.value !== null && !variant.value) tab.value = null;
  }
);
/** Every tab has its own Shuffle: All tracks has the playlist's. */
const shuffles = (v: number | null) =>
  v === null
    ? props.playlist.shuffle
    : (props.playlist.variants.find((x) => x.id === v)?.shuffle ?? props.playlist.shuffle);
/** Shuffle is off in the open tab: rows get numbers, in All tracks handles too. */
const ordered = computed(() => !shuffles(tab.value));
const tabName = computed(() => variant.value?.name ?? 'All tracks');
/** "All tracks: tracks are mixed. …" */
const shuffleText = computed(() => {
  if (!ordered.value)
    return `${tabName.value}: tracks are mixed. Each track plays once before it starts again.`;
  return variant.value
    ? `${tabName.value}: tracks play in the order of All tracks.`
    : 'All tracks: tracks play from top to bottom. Drag a track to move it.';
});
function toggleShuffle() {
  const v = variant.value;
  const on = !shuffles(tab.value);
  void run(() =>
    v ? playlistsApi.shuffleVariant(v.id, on) : playlistsApi.update(id.value, { shuffle: on })
  );
}

function openTab(v: number | null) {
  tab.value = v;
  picking.value = null;
  renaming.value = null;
}

const headText = computed(() => {
  const p = props.playlist;
  return [
    sizeText(p.tracks, p.seconds),
    p.variants.length && countText(p.variants.length, 'variant'),
    p.links.length && countText(p.links.length, 'link'),
  ]
    .filter(Boolean)
    .join(' · ');
});

// ---------- new variant, rename, pick tracks ----------
const newName = ref<string | null>(null);
const renaming = ref<string | null>(null);
const busy = ref(false);
/** A name is unique in the playlist and has no "·". */
function nameError(name: string, own?: number): string | null {
  const clean = name.trim();
  if (clean.includes('·')) return 'The name cannot have “·”.';
  const same = (n: string) => n.toLowerCase() === clean.toLowerCase();
  return props.playlist.variants.some((v) => v.id !== own && same(v.name))
    ? 'This name is taken.'
    : null;
}
const newError = computed(() => (newName.value ? nameError(newName.value) : null));
const renameError = computed(() =>
  renaming.value ? nameError(renaming.value, variant.value?.id) : null
);

async function run(what: () => Promise<unknown>) {
  busy.value = true;
  const ok = await props.change(what);
  busy.value = false;
  return ok;
}

async function createVariant() {
  const name = newName.value?.trim();
  if (!name || newError.value) return;
  let made: number | undefined;
  if (await run(async () => (made = (await playlistsApi.addVariant(id.value, name)).id))) {
    newName.value = null;
    // Opens once the list has it.
    tab.value = made ?? null;
  }
}

async function rename() {
  const name = renaming.value?.trim();
  if (!variant.value || !name || renameError.value) return;
  const v = variant.value.id;
  if (await run(() => playlistsApi.renameVariant(v, name))) renaming.value = null;
}

/** Pick tracks: the ticked ids, over all tracks of the playlist. */
const picking = ref<number[] | null>(null);
function startPicking() {
  picking.value = (tracks.value ?? []).filter(inTab).map((t) => t.id);
}
function tick(t: TrackItem) {
  const list = picking.value!;
  picking.value = list.includes(t.id) ? list.filter((x) => x !== t.id) : [...list, t.id];
}
async function savePicks() {
  if (!variant.value || !picking.value) return;
  const [v, ids] = [variant.value.id, picking.value];
  if (await run(() => playlistsApi.setVariantTracks(v, ids))) picking.value = null;
}

/** The minus on a variant tab: out of this variant only, at once. */
async function takeOut(t: TrackItem) {
  const v = variant.value;
  if (!v || !tracks.value) return;
  const ids = tracks.value.filter((x) => x.id !== t.id && x.variants?.includes(v.id));
  await props.change(
    () =>
      playlistsApi.setVariantTracks(
        v.id,
        ids.map((x) => x.id)
      ),
    () => (t.variants = t.variants?.filter((x) => x !== v.id))
  );
}

// ---------- the table ----------
const inTab = (t: TrackItem) => tab.value === null || !!t.variants?.includes(tab.value);
const query = ref('');
/** Search finds a track by title or artist. */
const matches = (t: TrackItem) => {
  const q = query.value.trim().toLowerCase();
  return !q || `${t.title} ${t.artist}`.toLowerCase().includes(q);
};
type SortKey = 'title' | 'artist' | 'plays' | 'played' | 'added' | 'length';
/** Most first for numbers and dates. */
const DOWN: SortKey[] = ['plays', 'played', 'added'];
// Shuffle on: by Plays, most first. Shuffle off: in play order, so the handles work.
const sort = ref<{ key: SortKey; dir: number } | null>(
  ordered.value ? null : { key: 'plays', dir: -1 }
);
// Shuffle off: the play order again, with the numbers.
watch(ordered, (on) => {
  if (on) sort.value = null;
});
function sortBy(key: SortKey) {
  const on = sort.value?.key === key;
  sort.value = { key, dir: on ? -sort.value!.dir : DOWN.includes(key) ? -1 : 1 };
}
const ariaSort = (key: SortKey) =>
  sort.value?.key === key ? (sort.value.dir > 0 ? 'ascending' : 'descending') : undefined;
function sortValue(t: TrackItem, key: SortKey): string | number {
  if (key === 'played') return t.last_played_at ? Date.parse(t.last_played_at) : 0;
  // SQLite's "2026-12-15 23:30:00" sorts as text.
  if (key === 'added') return t.added_at ?? '';
  return t[key];
}
function sorted(list: TrackItem[]) {
  const s = sort.value;
  if (!s) return list;
  return [...list].sort((a, b) => {
    const [x, y] = [sortValue(a, s.key), sortValue(b, s.key)];
    return (typeof x === 'number' ? x - (y as number) : String(x).localeCompare(String(y))) * s.dir;
  });
}
const sourceName = (link: number | null) => {
  const l = props.playlist.links.find((x) => x.id === link);
  return props.playlists.find((p) => p.id === l?.source_playlist_id)?.name ?? null;
};
/** Added: who, or the source playlist of a linked track. */
const byOf = (t: TrackItem) => (isOwn(t) ? t.added_by : sourceName(linkOf(t)));

const all = ref(false);
/** The tracks of the open tab. */
const inView = computed(() => (tracks.value ?? []).filter(inTab));
const own = computed(() => sorted(inView.value.filter((t) => isOwn(t) && matches(t))));
const groups = computed(() =>
  props.playlist.links.map((link) => ({
    link,
    rows: sorted(inView.value.filter((t) => linkOf(t) === link.id && matches(t))),
  }))
);
const total = computed(() => inView.value.length);
/** The tracks the search finds. */
const found = computed(
  () => own.value.length + groups.value.reduce((n, g) => n + g.rows.length, 0)
);
const now = Date.now();
const WEEKS_3 = 21 * 86_400_000;
/** "10 of 16 tracks · 2 never played · 1 not played for 3 weeks" */
const countLine = computed(() => {
  const list = inView.value.filter(matches);
  const never = list.filter((t) => !t.last_played_at).length;
  const old = list.filter(
    (t) => t.last_played_at && now - Date.parse(t.last_played_at) > WEEKS_3
  ).length;
  return [
    query.value.trim()
      ? `${list.length} of ${countText(total.value, 'track')}`
      : countText(total.value, 'track'),
    never && `${never} never played`,
    old && `${old} not played for 3 weeks`,
  ]
    .filter(Boolean)
    .join(' · ');
});
const lower = (s: string) => s[0].toLowerCase() + s.slice(1);
/** Last played: "Today, 08:12" and "in Reggae Roots", or "Never" and "added 2 days ago". */
function lastPlayed(t: TrackItem): [string, string] {
  if (t.last_played_at)
    return [agoText(t.last_played_at, now), t.last_playlist ? `in ${t.last_playlist.name}` : ''];
  return ['Never', t.added_at ? `added ${lower(agoText(t.added_at, now))}` : ''];
}
/** Under the title on narrow screens: "14× · last Fr 11 Dec". */
const playsLine = (t: TrackItem) =>
  t.last_played_at
    ? `${t.plays}× · last ${dateText(berlinAt(t.last_played_at).date)}`
    : `${t.plays}×`;
const addedOn = (t: TrackItem) => (t.added_at ? dateText(berlinAt(t.added_at).date).slice(3) : '');

// ---------- columns ----------
type Column = 'listen' | 'artist' | 'in' | 'also' | 'plays' | 'played' | 'added' | 'length';
const COLUMNS: { key: Column; name: string }[] = [
  { key: 'listen', name: 'Listen' },
  { key: 'artist', name: 'Artist' },
  { key: 'in', name: 'In variants' },
  { key: 'also', name: 'Also in' },
  { key: 'plays', name: 'Plays' },
  { key: 'played', name: 'Last played' },
  { key: 'added', name: 'Added' },
  { key: 'length', name: 'Length' },
];
/** This browser keeps the hidden columns. */
const COLUMNS_KEY = 'playlist-columns';
function storedColumns(): Column[] {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(COLUMNS_KEY) ?? '[]');
    return Array.isArray(list) ? COLUMNS.map((c) => c.key).filter((c) => list.includes(c)) : [];
  } catch {
    return [];
  }
}
const hidden = ref<Column[]>(storedColumns());
watch(hidden, (list) => {
  try {
    localStorage.setItem(COLUMNS_KEY, JSON.stringify(list));
  } catch {
    // No storage (private mode): the choice lasts until the page closes.
  }
});
const shows = (c: Column) => !hidden.value.includes(c);
function toggleColumn(c: Column) {
  hidden.value = shows(c) ? [...hidden.value, c] : hidden.value.filter((x) => x !== c);
}
const choosing = ref(false);
/** The first 50 rows, own tracks first. */
const shownOwn = computed(() => (all.value ? own.value : own.value.slice(0, FIRST)));
const shownGroups = computed(() => {
  let left = all.value ? Infinity : FIRST - shownOwn.value.length;
  return groups.value.map((g) => {
    const rows = g.rows.slice(0, Math.max(0, left));
    left -= rows.length;
    return { ...g, rows };
  });
});
const tags = (t: TrackItem) =>
  props.playlist.variants
    .filter((v) => t.variants?.includes(v.id))
    .map((v) => ({ id: v.id, name: v.name, color: variantColor(props.playlist, v.id) }));
/** In play order: no sort, search or picking. */
const numbered = computed(() => ordered.value && !sort.value && !picking.value && !query.value);
const movable = computed(() => numbered.value && tab.value === null);
/** The first column: the handle, the number and the listen button. */
const lead = computed(() => numbered.value || shows('listen'));
/** Title and the last column always show. */
const width = computed(
  () => 2 + (lead.value ? 1 : 0) + COLUMNS.filter((c) => c.key !== 'listen' && shows(c.key)).length
);

// ---------- order of own tracks (shuffle off) ----------
const rows = ref<HTMLElement | null>(null);
const moving = ref<number | null>(null);
let moved = false;
let saveTimer: ReturnType<typeof setTimeout> | undefined;

function move(track: number, to: number) {
  const list = tracks.value;
  const owned = own.value;
  if (!list || to < 0 || to >= shownOwn.value.length) return;
  const from = owned.findIndex((t) => t.id === track);
  if (from < 0 || from === to) return;
  // Own tracks come first in the list, in their order.
  const at = list.findIndex((t) => t.id === track);
  list.splice(list.indexOf(owned[to]), 0, ...list.splice(at, 1));
  moved = true;
}
/** Saved a moment later, so a few arrow keys are one request. */
function saveOrder(wait = 0) {
  if (!moved) return;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(sendOrder, wait);
}
async function sendOrder() {
  saveTimer = undefined;
  moved = false;
  const ids = (tracks.value ?? []).filter(isOwn).map((t) => t.id);
  const owner = id.value;
  if (!(await props.change(() => playlistsApi.setOrder(owner, ids)))) await load();
}
function grab(track: number) {
  if (!props.canChange) return;
  moving.value = track;
  window.addEventListener('pointermove', drag);
  window.addEventListener('pointerup', letGo);
  window.addEventListener('pointercancel', letGo);
}
function drag(e: PointerEvent) {
  if (moving.value === null) return;
  const to = [...(rows.value?.children ?? [])].findIndex((row) => {
    const box = row.getBoundingClientRect();
    return e.clientY >= box.top && e.clientY < box.bottom;
  });
  move(moving.value, to);
}
function letGo() {
  moving.value = null;
  window.removeEventListener('pointermove', drag);
  window.removeEventListener('pointerup', letGo);
  window.removeEventListener('pointercancel', letGo);
  saveOrder();
}
async function step(e: KeyboardEvent, track: number, index: number, by: number) {
  if (!props.canChange) return;
  const handle = e.currentTarget as HTMLElement;
  move(track, index + by);
  saveOrder(800);
  await nextTick();
  handle.focus();
}

// ---------- remove a track, a link ----------
const removing = ref<TrackItem | null>(null);
/** Playlists that lose the track too, as the server named them. */
const serverLosers = ref<string[] | null>(null);
const removeVariants = computed(() =>
  removing.value ? tags(removing.value).map((t) => t.name) : []
);
/** "Groove links Dub." for each playlist that has the track through a link. */
const removeLinks = computed(() => {
  const t = removing.value;
  if (!t) return [];
  return linksInto(props.playlist, props.playlists).filter(
    ({ link }) => link.source_variant_id === null || !!t.variants?.includes(link.source_variant_id)
  );
});
const losers = computed(
  () => serverLosers.value ?? [...new Set(removeLinks.value.map(({ by }) => by.name))]
);
function askRemove(t: TrackItem) {
  removing.value = t;
  serverLosers.value = null;
}
async function remove() {
  const t = removing.value;
  if (!t) return;
  const force = losers.value.length > 0;
  busy.value = true;
  let names: string[] | null = null;
  const ok = await props.change(async () => {
    try {
      await playlistsApi.removeTrack(id.value, t.id, force);
    } catch (e) {
      names = conflictNames(e, 'playlists');
      // The server knows more playlists that lose it: say so, the next click removes it.
      if (!names) throw e;
    }
  });
  busy.value = false;
  if (names) serverLosers.value = names;
  else if (ok) {
    removing.value = null;
    tracks.value = tracks.value?.filter((x) => x.id !== t.id) ?? null;
  }
}

async function removeLink(link: number) {
  await run(() => playlistsApi.removeLink(id.value, link));
}

// ---------- delete a variant ----------
const deleting = ref(false);
/** Why it can't be deleted: from the week plan, the links and the standard; on a 409 the server's uses. */
const blocked = ref<string | null>(null);
const blockedText = (name: string, uses: Use[]) => {
  const why = usesText(uses);
  return why && `${name} can't be deleted. ${why} Change those first.`;
};
function askDelete() {
  const v = variant.value!;
  blocked.value = blockedText(
    v.name,
    variantUses(v, props.playlists, props.slots, props.standardVariants)
  );
  deleting.value = true;
}
async function deleteVariant() {
  const v = variant.value!;
  let uses: Use[] | null = null;
  const ok = await run(async () => {
    try {
      await playlistsApi.removeVariant(v.id);
    } catch (e) {
      uses = conflictUses(e);
      if (!uses) throw e;
    }
  });
  if (uses) blocked.value = blockedText(v.name, uses);
  else if (ok) {
    deleting.value = false;
    tab.value = null;
  }
}

// ---------- add tracks ----------
const adding = ref(props.startAdding ?? false);

onUnmounted(() => {
  stopListening();
  letGo();
  if (saveTimer) {
    clearTimeout(saveTimer);
    void sendOrder();
  }
});
</script>

<template>
  <section class="board-card" data-tour="pl-tracks">
    <div class="board-card-head">
      <h2 class="board-card-title"><BoardIcon name="music" :size="16" />Tracks</h2>
      <span class="head-text">{{ headText }}</span>
      <BaseButton
        class="add"
        data-tour="pl-add-tracks"
        :disabled="!canChange"
        @click="adding = true"
        ><BoardIcon name="plus" :size="16" />Add tracks</BaseButton
      >
    </div>

    <div class="tab-row">
      <div class="tabs" role="tablist" aria-label="All tracks and variants">
        <button
          type="button"
          role="tab"
          :class="['tab', { on: tab === null }]"
          :aria-selected="tab === null"
          style="--c: var(--color-primary)"
          @click="openTab(null)"
        >
          <BoardIcon v-if="shuffles(null)" name="shuffle" :size="14" />All tracks<span class="n">
            · {{ playlist.tracks }}</span
          >
        </button>
        <button
          v-for="v in playlist.variants"
          :key="v.id"
          type="button"
          role="tab"
          :class="['tab', { on: tab === v.id }]"
          :aria-selected="tab === v.id"
          :style="{ '--c': variantColor(playlist, v.id) }"
          @click="openTab(v.id)"
        >
          <i class="dot" aria-hidden="true"></i
          ><BoardIcon v-if="shuffles(v.id)" name="shuffle" :size="14" />{{ v.name
          }}<span class="n"> · {{ v.tracks }}</span>
        </button>
        <button
          type="button"
          class="tab new"
          :disabled="!canChange"
          @click="newName = newName === null ? '' : null"
        >
          <BoardIcon name="plus" :size="14" />New variant
        </button>
      </div>
      <div class="shuffle" data-tour="pl-shuffle">
        <BoardIcon name="shuffle" :size="16" />
        <span>Shuffle</span>
        <OnOffSwitch
          :label="`Shuffle in ${tabName}`"
          :on="!ordered"
          :disabled="!canChange || busy"
          @toggle="toggleShuffle"
        />
      </div>
      <p class="shuffle-text">{{ shuffleText }}</p>
      <div class="tools">
        <label class="search"
          ><BoardIcon name="search" :size="16" /><span class="label sr-only">Search tracks</span
          ><input v-model="query" type="search" placeholder="Search title or artist"
        /></label>
        <div class="chooser">
          <BaseButton variant="secondary" :aria-expanded="choosing" @click="choosing = !choosing"
            >Columns</BaseButton
          >
          <div v-if="choosing" class="columns" role="group" aria-label="Columns">
            <label><input type="checkbox" checked disabled />Title</label>
            <label v-for="c in COLUMNS" :key="c.key"
              ><input type="checkbox" :checked="shows(c.key)" @change="toggleColumn(c.key)" />{{
                c.name
              }}</label
            >
          </div>
        </div>
      </div>
    </div>

    <form v-if="newName !== null" class="line-form" @submit.prevent="createVariant">
      <label class="pl-field"
        ><span class="label">Name of the new variant</span
        ><input v-model="newName" type="text" maxlength="80" autofocus
      /></label>
      <BaseButton variant="secondary" @click="newName = null">Cancel</BaseButton>
      <BaseButton type="submit" :disabled="!newName.trim() || !!newError || busy"
        >Create</BaseButton
      >
      <p v-if="newError" class="field-error">{{ newError }}</p>
      <p v-else class="hint">It starts empty. Then tick the tracks it plays.</p>
    </form>

    <div v-if="variant" class="variant-line">
      <form v-if="renaming !== null" class="line-form inline" @submit.prevent="rename">
        <label class="pl-field"
          ><span class="label">Name of {{ variant.name }}</span
          ><input v-model="renaming" type="text" maxlength="80" autofocus
        /></label>
        <BaseButton variant="secondary" @click="renaming = null">Cancel</BaseButton>
        <BaseButton type="submit" :disabled="!renaming.trim() || !!renameError || busy"
          >Save</BaseButton
        >
        <p v-if="renameError" class="field-error">{{ renameError }}</p>
      </form>
      <template v-else>
        <span class="variant-text"
          ><b>{{ variant.name }} · {{ variant.tracks }} of {{ playlist.tracks }} tracks</b
          ><span>A part of {{ playlist.name }}. Its tracks stay in All tracks.</span></span
        >
        <template v-if="picking">
          <BaseButton variant="secondary" @click="picking = null">Cancel</BaseButton>
          <BaseButton :disabled="busy" @click="savePicks">Done</BaseButton>
        </template>
        <template v-else>
          <BaseButton variant="secondary" :disabled="!canChange" @click="startPicking"
            ><BoardIcon name="check" :size="16" />Pick tracks</BaseButton
          >
          <template v-if="variant.can_edit">
            <BaseButton variant="secondary" :disabled="!canChange" @click="renaming = variant.name"
              >Rename</BaseButton
            >
            <BaseButton
              variant="secondary"
              class="quiet-danger"
              :aria-label="`Delete ${variant.name}`"
              :disabled="!canChange"
              @click="askDelete"
              >Delete</BaseButton
            >
          </template>
        </template>
      </template>
    </div>

    <p v-if="error" class="field-error load-error" role="alert">{{ error }}</p>
    <div v-else-if="tracks && !tracks.length" class="none">
      <p>No tracks yet</p>
      <p><slot name="empty" /></p>
    </div>
    <div v-else-if="tracks && variant && !total && !picking" class="none">
      <p>No tracks in {{ variant.name }} yet</p>
      <p>Pick tracks from All tracks.</p>
    </div>
    <div v-else-if="tracks" class="table-box">
      <table :class="{ picking }">
        <thead>
          <tr>
            <th v-if="lead" scope="col" class="lead"><span class="sr-only">Listen</span></th>
            <th scope="col" class="title" :aria-sort="ariaSort('title')">
              <button type="button" class="sort" @click="sortBy('title')">Title</button>
            </th>
            <th
              v-if="shows('artist')"
              scope="col"
              class="artist-col"
              :aria-sort="ariaSort('artist')"
            >
              <button type="button" class="sort" @click="sortBy('artist')">Artist</button>
            </th>
            <th v-if="shows('in')" scope="col" class="in">In variants</th>
            <th v-if="shows('also')" scope="col" class="also">Also in</th>
            <th v-if="shows('plays')" scope="col" class="plays" :aria-sort="ariaSort('plays')">
              <button type="button" class="sort" @click="sortBy('plays')">Plays</button>
            </th>
            <th v-if="shows('played')" scope="col" class="played" :aria-sort="ariaSort('played')">
              <button type="button" class="sort" @click="sortBy('played')">Last played</button>
            </th>
            <th v-if="shows('added')" scope="col" class="added" :aria-sort="ariaSort('added')">
              <button type="button" class="sort" @click="sortBy('added')">Added</button>
            </th>
            <th v-if="shows('length')" scope="col" class="length" :aria-sort="ariaSort('length')">
              <button type="button" class="sort" @click="sortBy('length')">Length</button>
            </th>
            <th scope="col" class="last">
              <span class="sr-only">{{
                picking ? 'In it' : tab === null ? 'Remove' : 'Take out'
              }}</span>
            </th>
          </tr>
        </thead>
        <!-- Pick tracks: every track of the playlist, with a tick. -->
        <tbody v-if="picking">
          <tr v-for="t in tracks" :key="t.id">
            <th scope="row" :colspan="width - 1">
              <label class="tick"
                ><input type="checkbox" :checked="picking.includes(t.id)" @change="tick(t)" /><span
                  class="track-text"
                  ><span class="track-title">{{ t.title }}</span
                  ><span v-if="t.artist" class="artist">{{ t.artist }}</span></span
                ></label
              >
            </th>
            <td class="last"></td>
          </tr>
        </tbody>
        <template v-else>
          <tbody ref="rows">
            <tr
              v-for="(t, i) in shownOwn"
              :key="t.id"
              :class="{ now: playing && t.song_id === playing, moving: moving === t.id }"
            >
              <td v-if="lead" class="lead">
                <div class="track">
                  <template v-if="numbered">
                    <button
                      v-if="movable"
                      type="button"
                      class="grip"
                      :aria-label="`Move ${t.title}`"
                      :disabled="!canChange"
                      @pointerdown.prevent="grab(t.id)"
                      @keydown.up.prevent="step($event, t.id, i, -1)"
                      @keydown.down.prevent="step($event, t.id, i, 1)"
                    >
                      <BoardIcon name="grip" />
                    </button>
                    <span class="number">{{ i + 1 }}</span>
                  </template>
                  <ListenButton v-if="shows('listen')" :track="t" class="listen" />
                </div>
              </td>
              <th scope="row" class="title">
                <span class="track-title"
                  >{{ t.title
                  }}<span v-if="playing && t.song_id === playing" class="pl-tag playing"
                    >Playing<span class="tag-now"> now</span></span
                  ></span
                >
                <span class="narrow"
                  ><span v-if="t.artist" class="artist">{{ t.artist }}</span
                  ><span class="narrow-tags"
                    ><i v-for="g in tags(t)" :key="g.id" class="vtag" :style="{ '--c': g.color }">{{
                      g.name
                    }}</i></span
                  ><span class="plays-line">{{ playsLine(t) }}</span></span
                >
              </th>
              <td v-if="shows('artist')" class="artist-col">{{ t.artist }}</td>
              <td v-if="shows('in')" class="in">
                <span v-if="tags(t).length" class="tags"
                  ><i v-for="g in tags(t)" :key="g.id" class="vtag" :style="{ '--c': g.color }">{{
                    g.name
                  }}</i></span
                ><span v-else class="only">Only in All tracks</span>
              </td>
              <td v-if="shows('also')" class="also">
                <span v-if="t.also_in?.length" class="tags"
                  ><router-link
                    v-for="p in t.also_in"
                    :key="p.id"
                    :to="{ name: 'playlist', params: { id: p.id } }"
                    class="ptag"
                    >{{ p.name }}</router-link
                  ></span
                ><span v-else class="only">—</span>
              </td>
              <td v-if="shows('plays')" class="plays">{{ t.plays }}</td>
              <td v-if="shows('played')" class="played">
                <span :class="{ never: !t.last_played_at }">{{ lastPlayed(t)[0] }}</span
                ><small>{{ lastPlayed(t)[1] }}</small>
              </td>
              <td v-if="shows('added')" class="added">
                <span>{{ byOf(t) }}</span
                ><small>{{ addedOn(t) }}</small>
              </td>
              <td v-if="shows('length')" class="length">{{ setLength(t.length) }}</td>
              <td class="last">
                <button
                  v-if="variant"
                  type="button"
                  class="pl-icon-button"
                  :aria-label="`Take ${t.title} out of ${variant.name}`"
                  :disabled="!canChange"
                  @click="takeOut(t)"
                >
                  <BoardIcon name="minus" />
                </button>
                <button
                  v-else-if="t.can_remove"
                  type="button"
                  class="pl-icon-button"
                  :aria-label="`Remove ${t.title}`"
                  :disabled="!canChange"
                  @click="askRemove(t)"
                >
                  <BoardIcon name="close" />
                </button>
              </td>
            </tr>
          </tbody>
          <tbody v-for="g in shownGroups" :key="g.link.id" class="linked">
            <tr v-if="g.rows.length || tab === null" class="link-head">
              <th scope="rowgroup" :colspan="width">
                <div class="link-line">
                  <BoardIcon name="link" :size="18" />
                  <span class="link-text"
                    ><b>Linked from {{ g.link.name }}</b
                    ><span
                      >{{ countText(g.link.tracks, 'track') }}. Read only. Follows the source: new
                      tracks there show up here.</span
                    ></span
                  >
                  <BaseButton
                    v-if="tab === null && g.link.can_remove"
                    variant="secondary"
                    :disabled="!canChange || busy"
                    @click="removeLink(g.link.id)"
                    >Remove link</BaseButton
                  >
                </div>
              </th>
            </tr>
            <tr v-for="t in g.rows" :key="t.id" :class="{ now: playing && t.song_id === playing }">
              <td v-if="lead" class="lead">
                <div class="track">
                  <ListenButton v-if="shows('listen')" :track="t" class="listen" />
                </div>
              </td>
              <th scope="row" class="title">
                <span class="track-title">{{ t.title }}</span>
                <span class="narrow"
                  ><span v-if="t.artist" class="artist">{{ t.artist }}</span
                  ><span class="narrow-tags"
                    ><i v-for="x in tags(t)" :key="x.id" class="vtag" :style="{ '--c': x.color }">{{
                      x.name
                    }}</i></span
                  ><span class="plays-line">{{ playsLine(t) }}</span></span
                >
              </th>
              <td v-if="shows('artist')" class="artist-col">{{ t.artist }}</td>
              <td v-if="shows('in')" class="in">
                <span v-if="tags(t).length" class="tags"
                  ><i v-for="x in tags(t)" :key="x.id" class="vtag" :style="{ '--c': x.color }">{{
                    x.name
                  }}</i></span
                ><span v-else class="only">Only in All tracks</span>
              </td>
              <td v-if="shows('also')" class="also">
                <span v-if="t.also_in?.length" class="tags"
                  ><router-link
                    v-for="p in t.also_in"
                    :key="p.id"
                    :to="{ name: 'playlist', params: { id: p.id } }"
                    class="ptag"
                    >{{ p.name }}</router-link
                  ></span
                ><span v-else class="only">—</span>
              </td>
              <td v-if="shows('plays')" class="plays">{{ t.plays }}</td>
              <td v-if="shows('played')" class="played">
                <span :class="{ never: !t.last_played_at }">{{ lastPlayed(t)[0] }}</span
                ><small>{{ lastPlayed(t)[1] }}</small>
              </td>
              <td v-if="shows('added')" class="added">
                <span>{{ sourceName(g.link.id) }}</span
                ><small>{{ addedOn(t) }}</small>
              </td>
              <td v-if="shows('length')" class="length">{{ setLength(t.length) }}</td>
              <td class="last">
                <button
                  v-if="variant"
                  type="button"
                  class="pl-icon-button"
                  :aria-label="`Take ${t.title} out of ${variant.name}`"
                  :disabled="!canChange"
                  @click="takeOut(t)"
                >
                  <BoardIcon name="minus" />
                </button>
                <span v-else class="lock" title="Linked tracks go only with the whole link"
                  ><BoardIcon name="lock" :size="16"
                /></span>
              </td>
            </tr>
          </tbody>
        </template>
      </table>
    </div>
    <div v-if="tracks?.length && !picking" class="counts">
      <span>{{ countLine }}</span>
      <BaseButton
        v-if="!all && found > FIRST"
        variant="secondary"
        class="show-all"
        @click="all = true"
        >Show all {{ countText(found, 'track') }}</BaseButton
      >
    </div>
    <p v-if="tracks?.length && !picking" class="foot">
      {{
        variant
          ? 'The minus takes a track out of this variant only. It stays in All tracks.'
          : `The cross removes a track from ${playlist.name} and all its variants. The file stays in the track library.`
      }}
    </p>

    <AddTracksDialog
      v-if="adding"
      :playlist="playlist"
      :playlists="playlists"
      :variant="variant"
      :tracks="tracks ?? []"
      :change="change"
      @reload="load"
      @close="adding = false"
    />

    <PlaylistDialog v-if="removing" title="Remove track?" @close="removing = null">
      <p>
        <b>{{ removing.title }}</b> leaves {{ playlist.name
        }}<template v-if="removeVariants.length">
          and its {{ removeVariants.length === 1 ? 'variant' : 'variants' }}
          {{ listText(removeVariants) }}</template
        >. The file stays in the track library.
      </p>
      <p v-if="losers.length">
        <template v-if="!serverLosers"
          >{{ losers.map((name) => `${name} links ${playlist.name}.`).join(' ') }}
        </template>
        {{ removing.title }} leaves {{ listText(losers) }} too.
      </p>
      <div class="pl-actions">
        <BaseButton variant="secondary" data-focus @click="removing = null">Cancel</BaseButton>
        <BaseButton variant="secondary" class="quiet-danger" :disabled="busy" @click="remove"
          ><BoardIcon name="trash" :size="16" />Remove</BaseButton
        >
      </div>
    </PlaylistDialog>

    <PlaylistDialog
      v-if="deleting && variant"
      :title="`Delete ${variant.name}?`"
      @close="deleting = false"
    >
      <template v-if="blocked">
        <p>{{ blocked }}</p>
        <div class="pl-actions">
          <BaseButton data-focus @click="deleting = false">OK</BaseButton>
        </div>
      </template>
      <template v-else>
        <p>The tracks stay in {{ playlist.name }}.</p>
        <div class="pl-actions">
          <BaseButton variant="secondary" data-focus @click="deleting = false">Keep it</BaseButton>
          <BaseButton
            variant="secondary"
            class="quiet-danger"
            :disabled="busy"
            @click="deleteVariant"
            ><BoardIcon name="trash" :size="16" />Delete</BaseButton
          >
        </div>
      </template>
    </PlaylistDialog>
  </section>
</template>

<style scoped>
.board-card-title svg {
  color: #b7a3ff;
}

.board-card-head {
  flex-wrap: wrap;
}

.head-text {
  color: #a8a8bc;
  font-size: 13px;
}

.add {
  margin-left: auto;
}

.tab-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  padding: 12px 16px;
  border-top: 1px solid #2a2a42;
  border-bottom: 1px solid #2a2a42;
}

.tabs {
  /* Its own width: the search wraps first, then the tabs scroll. */
  flex: 0 1 auto;
  min-width: 0;
  display: flex;
  gap: 6px;
  overflow-x: auto;
}

.shuffle {
  display: flex;
  align-items: center;
  gap: 8px;
  color: #e4e4ee;
  font-weight: 700;
}

.shuffle > svg {
  color: #b7a3ff;
}

.shuffle-text {
  flex: 1 1 100%;
  order: 9;
  margin: 0;
  color: #c8c8d4;
  font-size: 14px;
}

.tools {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}

.search {
  flex: 0 1 220px;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 44px;
  box-sizing: border-box;
  padding: 0 12px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  color: #a8a8bc;
}

.search input {
  flex: 1;
  min-width: 0;
  border: 0;
  background: none;
  color: #fff;
  font: 15px var(--font-ui);
  outline: none;
}

.search:focus-within {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.chooser {
  position: relative;
}

.columns {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 5;
  display: flex;
  flex-direction: column;
  min-width: 200px;
  padding: 8px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #0b0b1c;
  box-shadow: 0 8px 24px rgb(0 0 0 / 50%);
}

.columns label {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 40px;
  padding: 0 8px;
  color: #e4e4ee;
  font-size: 14px;
  cursor: pointer;
}

.columns input {
  width: 18px;
  height: 18px;
  margin: 0;
  accent-color: var(--color-primary);
}

.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

.tab {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 40px;
  padding: 0 14px;
  border: 1px solid #34344c;
  border-radius: 20px;
  background: #06060f;
  color: #c8c8d4;
  font: 700 14px var(--font-ui);
  white-space: nowrap;
  cursor: pointer;
}

.tab.on {
  border-color: var(--c);
  background: #1d1d36;
  color: #fff;
  box-shadow: inset 0 0 0 1px var(--c);
}

.tab.new {
  gap: 6px;
  padding: 0 12px;
  border-style: dashed;
  border-color: #5c5c78;
  background: none;
}

.tab .n {
  font: 700 12px var(--font-family);
  opacity: 0.8;
}

.dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--c);
}

.line-form {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 10px;
  padding: 12px 16px;
  border-bottom: 1px solid #2a2a42;
  background: #14142a;
}

.line-form.inline {
  flex: 1;
  padding: 0;
  border: 0;
  background: none;
}

.line-form .pl-field {
  flex: 1 1 220px;
}

.line-form p {
  flex-basis: 100%;
  margin: 0;
  font-size: 13px;
}

.hint {
  color: #a8a8bc;
}

.variant-line {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 12px;
  padding: 12px 16px;
  border-bottom: 1px solid #2a2a42;
  background: #0b0b1c;
}

.variant-text {
  flex: 1 1 240px;
  min-width: 0;
}

.variant-text > * {
  display: block;
}

.variant-text b {
  color: #fff;
}

.variant-text span {
  color: #a8a8bc;
  font-size: 13px;
}

.load-error {
  padding: 0 16px 16px;
}

.none {
  padding: 20px 16px 28px;
  text-align: center;
}

.none p {
  margin: 0;
  color: #a8a8bc;
  font-size: var(--font-size-sm);
}

.none p:first-child {
  margin-bottom: 6px;
  color: #dcdce6;
  font: 700 18px var(--font-family);
}

.table-box {
  overflow-x: auto;
}

table {
  width: 100%;
  border-spacing: 0;
  font-size: 15px;
}

th,
td {
  padding: 6px 12px;
  border-bottom: 1px solid #1e1e34;
  font-weight: 400;
  text-align: left;
}

th[scope='row']:first-child,
td.lead {
  padding-left: 16px;
}

thead th {
  padding: 0 12px;
  border-bottom-color: #2a2a42;
  color: #a8a8bc;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  white-space: nowrap;
}

thead th:first-child {
  padding-left: 16px;
}

th[aria-sort] .sort {
  color: var(--color-primary);
}

th[aria-sort='ascending'] .sort::after {
  content: '↑';
}

th[aria-sort='descending'] .sort::after {
  content: '↓';
}

.sort {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 40px;
  padding: 0;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  letter-spacing: inherit;
  text-transform: inherit;
  cursor: pointer;
}

tr.now > * {
  background: #17123a;
}

tr.moving > * {
  background: #1d1d36;
}

.in {
  width: 24%;
}

.tags,
.narrow-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.narrow {
  display: none;
}

.narrow-tags {
  margin-top: 4px;
}

.ptag {
  display: inline-flex;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  border-radius: 6px;
  background: #1f1f3a;
  color: #d8d8e6;
  font: 700 12px var(--font-ui);
  text-decoration: none;
  white-space: nowrap;
}

.ptag:hover {
  color: #fff;
}

.vtag {
  display: inline-flex;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  border: 1px solid var(--c);
  border-radius: 11px;
  color: var(--c);
  font: normal 700 12px var(--font-ui);
  white-space: nowrap;
}

.only {
  color: #8e8ea4;
  font-size: 13px;
}

.artist-col {
  color: #c8c8d4;
}

.played,
.added {
  color: #fff;
  font-size: 14px;
}

.played > *,
.added > * {
  display: block;
  white-space: nowrap;
}

.played small,
.added small {
  color: #9a9ab0;
  font-size: 13px;
}

.played .never {
  color: #a8a8bc;
}

.plays {
  width: 64px;
  color: #d0d0dc;
  text-align: right;
}

td.plays,
td.length {
  font: 700 14px var(--font-family);
}

.length {
  width: 64px;
  color: #d0d0dc;
  text-align: right;
}

.plays .sort,
.length .sort {
  justify-content: flex-end;
  width: 100%;
}

.last {
  width: 52px;
  height: 56px;
  padding-left: 0;
  text-align: right;
}

thead .last {
  height: auto;
  font-size: 0;
}

.plays-line {
  display: block;
  color: #a0a0b4;
  font-size: 13px;
  white-space: nowrap;
}

.lead {
  width: 1%;
  padding-right: 0;
  white-space: nowrap;
}

.track {
  display: flex;
  align-items: center;
  gap: 8px;
}

.listen {
  margin-left: -8px;
}

.grip + .number + .listen {
  margin-left: -4px;
}

.grip {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 44px;
  margin-left: -8px;
  padding: 0;
  border: 0;
  background: none;
  color: #a8a8bc;
  cursor: grab;
  touch-action: none;
}

.number {
  flex: none;
  min-width: 20px;
  color: #a0a0b4;
  font: 700 13px var(--font-family);
}

.track-text {
  min-width: 0;
}

.track-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  overflow-wrap: anywhere;
  color: #fff;
  font-weight: 700;
}

.artist {
  display: block;
  color: #a0a0b4;
  font-size: var(--font-size-sm);
}

.linked .track-title {
  color: #e4e4ee;
}

.linked tr:not(.link-head) > * {
  background: #08081a;
}

.link-head > th {
  padding: 0;
  background: #10102a;
  border-top: 1px solid #2a2a42;
  border-bottom-color: #2a2a42;
}

.link-line {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  padding: 12px 16px;
}

.link-line > svg {
  flex: none;
  color: #7ea2ff;
}

.link-text {
  flex: 1 1 240px;
  min-width: 0;
}

.link-text > * {
  display: block;
}

.link-text b {
  color: #fff;
}

.link-text span {
  color: #a8a8bc;
  font-size: 13px;
}

.lock {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  color: #7a7a94;
}

.tick {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  cursor: pointer;
}

.tick input {
  width: 20px;
  height: 20px;
  margin: 0;
  accent-color: var(--color-primary);
}

.foot {
  margin: 0;
  padding: 12px 16px;
  border-top: 1px solid #1e1e34;
  color: #b0b0c4;
  font-size: var(--font-size-sm);
}

.counts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 16px;
  padding: 12px 16px;
  border-top: 1px solid #2a2a42;
  color: #a8a8bc;
  font-size: 14px;
}

.show-all {
  margin-left: auto;
}

/* Narrow: only Title and Length; artist, tags and plays stand under the title. */
@media (max-width: 760px) {
  .artist-col,
  .in,
  .also,
  .plays,
  .played,
  .added,
  .listen {
    display: none;
  }

  .narrow {
    display: block;
  }

  .narrow-tags {
    display: flex;
  }

  .number,
  .tag-now {
    display: none;
  }

  .tools {
    flex: 1 1 100%;
  }

  .search {
    flex: 1 1 auto;
  }

  .track {
    gap: 4px;
  }

  th,
  td {
    padding-right: 8px;
    padding-left: 8px;
  }

  th[scope='row'] {
    padding-left: 12px;
  }
}

/* The column names need more room than a 320 px phone has; screen readers keep them. */
@media (max-width: 360px) {
  thead {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }
}
</style>
