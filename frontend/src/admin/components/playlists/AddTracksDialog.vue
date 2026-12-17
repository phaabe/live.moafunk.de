<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue';
import { onBeforeRouteLeave } from 'vue-router';
import { BaseButton } from '@shared/components';
import {
  playlistsApi,
  type LibraryTrack,
  type Playlist,
  type PlaylistVariant,
  type TrackItem,
} from '../../api';
import { setLength } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import PlaylistDialog from './PlaylistDialog.vue';
import { includes, listText, usedInNames, variantColor } from './variants';
import { countText } from './weekPlan';

// Flow screen `playlist-add` (rev 122): one popup with three tabs. Upload
// files, add tracks from the track library, or link another playlist or
// variant (read only). Opened from a variant tab, that variant is ticked.
const props = defineProps<{
  playlist: Playlist;
  playlists: Playlist[];
  /** The variant tab it was opened from. */
  variant: PlaylistVariant | null;
  /** The playlist's tracks now, with their variants. */
  tracks: TrackItem[];
  change: (run: () => Promise<unknown>, show?: () => void) => Promise<boolean>;
}>();
const emit = defineEmits<{ close: [] }>();

const TABS = ['Upload', 'From library', 'Link'] as const;
const tab = ref<(typeof TABS)[number]>('Upload');
const title = computed(
  () => `Add tracks to ${props.playlist.name}${props.variant ? ` · ${props.variant.name}` : ''}`
);

/** The ticked variants: new tracks go into All tracks and these. */
const into = ref<number[]>(props.variant ? [props.variant.id] : []);
function toggleInto(v: number) {
  into.value = into.value.includes(v) ? into.value.filter((x) => x !== v) : [...into.value, v];
}
const intoNames = computed(() =>
  props.playlist.variants.filter((v) => into.value.includes(v.id)).map((v) => v.name)
);

/** Puts a track of All tracks into the ticked variants too. */
async function tickInto(track: number) {
  if (!into.value.length) return;
  const now = await playlistsApi.tracks(props.playlist.id);
  for (const v of into.value) {
    const ids = now.filter((t) => t.variants?.includes(v)).map((t) => t.id);
    if (!ids.includes(track)) await playlistsApi.setVariantTracks(v, [...ids, track]);
  }
}
/** Loads the page again: new counts load the table again. */
const reload = () => props.change(async () => undefined);

// ---------- Upload ----------
const AUDIO = ['mp3', 'wav', 'aiff', 'aif', 'ogg', 'flac', 'm4a', 'aac', 'opus', 'wma', 'webm'];
const isAudio = (name: string) => AUDIO.includes(name.split('.').pop()?.toLowerCase() ?? '');
interface Row {
  name: string;
  kind: 'wait' | 'up' | 'ok' | 'same' | 'err';
  note: string;
  percent: number;
  file?: File;
}
const rows = ref<Row[]>([]);
const uploading = computed(() => rows.value.some((r) => r.kind === 'wait' || r.kind === 'up'));
const fileInput = ref<HTMLInputElement | null>(null);
const folderInput = ref<HTMLInputElement | null>(null);
const dragging = ref(false);
let gone = false;

/** Every file of a drop, also from whole folders. */
async function dropped(data: DataTransfer | null) {
  dragging.value = false;
  if (!data) return;
  const entries = [...(data.items ?? [])]
    .map((i) => i.webkitGetAsEntry?.())
    .filter((e): e is FileSystemEntry => !!e);
  if (!entries.some((e) => e.isDirectory)) return add([...data.files]);
  const files: File[] = [];
  const walk = async (entry: FileSystemEntry): Promise<void> => {
    if (entry.isFile) {
      files.push(await new Promise<File>((ok, no) => (entry as FileSystemFileEntry).file(ok, no)));
      return;
    }
    const reader = (entry as FileSystemDirectoryEntry).createReader();
    // A folder answers in batches until one is empty.
    for (;;) {
      const batch = await new Promise<FileSystemEntry[]>((ok, no) => reader.readEntries(ok, no));
      if (!batch.length) break;
      for (const e of batch) await walk(e);
    }
  };
  for (const e of entries) await walk(e);
  return add(files);
}
function picked(e: Event) {
  const field = e.target as HTMLInputElement;
  void add([...(field.files ?? [])]);
  field.value = '';
}

async function add(files: File[]) {
  const running = uploading.value;
  for (const file of files) {
    rows.value.push(
      isAudio(file.name)
        ? { name: file.name, kind: 'wait', note: 'Waits', percent: 0, file }
        : { name: file.name, kind: 'err', note: 'Not an audio file. Skipped.', percent: 0 }
    );
  }
  if (running) return;
  for (let next = rows.value.find((r) => r.kind === 'wait'); next && !gone; ) {
    await upload(next);
    next = rows.value.find((r) => r.kind === 'wait');
  }
}

async function upload(row: Row) {
  row.kind = 'up';
  const progress = (p: number) => {
    row.percent = p;
    row.note = `Uploading · ${p} %`;
  };
  row.note = 'Checking';
  const before = new Set(props.tracks.map((t) => t.id));
  try {
    // The same bytes in the library: add that track, nothing to upload.
    const sha = await sha256(row.file!);
    const known = sha ? await playlistsApi.libraryBySha(sha) : null;
    let track: number | undefined;
    let reused = false;
    if (known) {
      track = known.id;
      const here =
        before.has(track) || known.used_in.some((u) => u.playlist_id === props.playlist.id);
      if (here) before.add(track);
      else {
        await playlistsApi.addFromLibrary(props.playlist.id, [track]);
        reused = true;
      }
    } else {
      progress(0);
      const answer = await playlistsApi.addTrack(props.playlist.id, row.file!, progress);
      track = answer.track_id;
      reused = !!answer.reused;
    }
    if (track !== undefined) await tickInto(track);
    const ticked = intoNames.value;
    if (track !== undefined && before.has(track)) {
      row.kind = 'same';
      row.note = `Already in ${props.playlist.name}. ${
        ticked.length ? `Ticked into ${listText(ticked)}, nothing uploaded.` : 'Nothing uploaded.'
      }`;
    } else if (reused) {
      row.kind = 'same';
      row.note = 'Already in the track library. Added from there, not uploaded again.';
    } else {
      row.kind = 'ok';
      const t = (await playlistsApi.tracks(props.playlist.id)).find((x) => x.id === track);
      row.note = t
        ? ['Added', setLength(t.length), t.title, t.artist].filter(Boolean).join(' · ')
        : 'Added';
    }
    await reload();
  } catch (e) {
    row.kind = 'err';
    row.note = e instanceof Error ? e.message : 'The upload failed.';
  }
}

/** SHA-256 in hex; null where the browser has no crypto.subtle (not a secure context). */
async function sha256(file: File): Promise<string | null> {
  if (!globalThis.crypto?.subtle) return null;
  // shortcut: reads the whole file into memory; fine for tracks, stream it if files get huge.
  const hash = await crypto.subtle.digest('SHA-256', await file.arrayBuffer());
  return [...new Uint8Array(hash)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

const LEAVE = 'Files are still uploading. Leave and stop the upload?';
onBeforeRouteLeave(() => !uploading.value || window.confirm(LEAVE));
function beforeUnload(e: BeforeUnloadEvent) {
  if (!uploading.value) return;
  e.preventDefault();
  e.returnValue = '';
}
window.addEventListener('beforeunload', beforeUnload);
function close() {
  if (uploading.value && !window.confirm(LEAVE)) return;
  emit('close');
}
onUnmounted(() => {
  gone = true;
  window.removeEventListener('beforeunload', beforeUnload);
});

// ---------- From library ----------
const query = ref('');
const found = ref<LibraryTrack[]>([]);
const page = ref({ page: 1, pages: 1, total: 0 });
/** Tracks in the whole library, for "5 tracks found in 214". */
const libraryTotal = ref<number | null>(null);
const libError = ref<string | null>(null);
/** Added here, before the page has loaded them. */
const added = ref<number[]>([]);
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let latest = 0;

async function search(more = false) {
  const mine = ++latest;
  try {
    const next = more ? page.value.page + 1 : 1;
    const answer = await playlistsApi.library(query.value.trim(), false, next);
    if (mine !== latest) return;
    found.value = more ? [...found.value, ...answer.tracks] : answer.tracks;
    page.value = answer;
    if (!query.value.trim()) libraryTotal.value = answer.total;
    else if (libraryTotal.value === null) libraryTotal.value = (await playlistsApi.library()).total;
    libError.value = null;
  } catch (e) {
    console.error('Failed to search the track library:', e);
    libError.value = 'Could not search the track library.';
  }
}
watch(tab, (t) => {
  if (t === 'From library' && libraryTotal.value === null) void search();
});
watch(query, () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => void search(), 250);
});

const placeName = computed(() =>
  intoNames.value.length ? listText(intoNames.value) : props.playlist.name
);
/** In All tracks and in every ticked variant. */
function isHere(t: LibraryTrack) {
  const mine = props.tracks.find((x) => x.id === t.id);
  if (!mine) return added.value.includes(t.id) && !into.value.length;
  return into.value.every((v) => mine.variants?.includes(v));
}
const usedText = (t: LibraryTrack) => {
  const names = usedInNames(t);
  return names.length ? `In ${listText(names)}` : 'Not used yet';
};
const trackText = (t: LibraryTrack) =>
  [t.title || t.file, t.artist, setLength(t.length)].filter(Boolean).join(' · ');

const busy = ref(false);
async function addFromLibrary(t: LibraryTrack) {
  busy.value = true;
  const ok = await props.change(async () => {
    await playlistsApi.addFromLibrary(props.playlist.id, [t.id]);
    await tickInto(t.id);
  });
  busy.value = false;
  if (ok) added.value.push(t.id);
}

// ---------- Link ----------
interface LinkRow {
  key: string;
  name: string;
  sub: string;
  color: string | null;
  /** Can be linked now. */
  can: boolean;
  /** Why not: a loop, or a part of this playlist. */
  why: boolean;
  source: number;
  variant: number | null;
}
const linkRows = computed<LinkRow[]>(() => {
  const me = props.playlist;
  // Dub's own variants last, gray: they are part of it already.
  const others = props.playlists.filter((p) => p.id !== me.id);
  return [...others, me].flatMap((p) => {
    const own = p.id === me.id;
    const loops = !own && includes(p.id, me.id, props.playlists);
    const direct = p.links.some((l) => l.source_playlist_id === me.id);
    const loop = `${p.name} ${direct ? 'links' : 'includes'} ${me.name}. That would loop.`;
    const linked = (v: number | null) =>
      me.links.some((l) => l.source_playlist_id === p.id && l.source_variant_id === v);
    const row = (v: PlaylistVariant | null): LinkRow => {
      const what = v
        ? `Variant · ${countText(v.tracks, 'track')}`
        : `Whole playlist · ${countText(p.tracks, 'track')}`;
      const done = linked(v?.id ?? null);
      const sub = own
        ? `Already part of ${me.name}.`
        : loops
          ? loop
          : `${what}${done ? ' · Linked' : ''}`;
      return {
        key: `${p.id}-${v?.id ?? 'all'}`,
        name: v ? `${p.name} · ${v.name}` : p.name,
        sub,
        color: v ? variantColor(p, v.id) : null,
        can: !own && !loops && !done,
        why: own || loops,
        source: p.id,
        variant: v?.id ?? null,
      };
    };
    return [...(own ? [] : [row(null)]), ...p.variants.map(row)];
  });
});
async function link(r: LinkRow) {
  busy.value = true;
  await props.change(() => playlistsApi.addLink(props.playlist.id, r.source, r.variant));
  busy.value = false;
}
</script>

<template>
  <PlaylistDialog :title="title" size="md" @close="close">
    <div class="ways" role="tablist" aria-label="Ways to add">
      <button
        v-for="t in TABS"
        :key="t"
        type="button"
        role="tab"
        :class="{ on: tab === t }"
        :aria-selected="tab === t"
        @click="tab = t"
      >
        {{ t }}
      </button>
    </div>

    <div v-if="tab !== 'Link' && playlist.variants.length" class="into">
      <span class="pl-label">{{ tab === 'Upload' ? 'Put them into' : 'Add into' }}</span>
      <div class="chips">
        <button type="button" class="chip on" style="--c: var(--color-primary)" aria-pressed="true">
          All tracks
        </button>
        <button
          v-for="v in playlist.variants"
          :key="v.id"
          type="button"
          :class="['chip', { on: into.includes(v.id) }]"
          :style="{ '--c': variantColor(playlist, v.id) }"
          :aria-pressed="into.includes(v.id)"
          @click="toggleInto(v.id)"
        >
          {{ v.name }}
        </button>
      </div>
      <span v-if="tab === 'Upload'" class="small"
        >They always go into All tracks. Tick variants to add them there too.</span
      >
    </div>

    <template v-if="tab === 'Upload'">
      <div
        :class="['drop', { over: dragging }]"
        @dragover.prevent="dragging = true"
        @dragleave="dragging = false"
        @drop.prevent="dropped($event.dataTransfer)"
      >
        <BoardIcon name="upload" :size="20" />
        <span>Drop tracks or whole folders here. Title and artist come from each file.</span>
        <span class="drop-buttons">
          <BaseButton variant="secondary" data-focus @click="fileInput?.click()"
            >Pick files</BaseButton
          >
          <BaseButton variant="secondary" @click="folderInput?.click()">Pick folder</BaseButton>
        </span>
        <input ref="fileInput" type="file" multiple hidden accept="audio/*" @change="picked" />
        <input ref="folderInput" type="file" multiple hidden webkitdirectory @change="picked" />
      </div>
      <ul v-if="rows.length" class="uploads">
        <li v-for="(r, i) in rows" :key="i" :class="r.kind">
          <span class="mark" aria-hidden="true">{{
            { wait: '…', up: '↑', ok: '✓', same: '=', err: '!' }[r.kind]
          }}</span>
          <span class="up-text"
            ><b>{{ r.name }}</b
            ><span :role="r.kind === 'err' ? 'alert' : undefined">{{ r.note }}</span
            ><span
              v-if="r.kind === 'up'"
              class="bar"
              role="progressbar"
              :aria-label="`Upload of ${r.name}`"
              aria-valuemin="0"
              aria-valuemax="100"
              :aria-valuenow="r.percent"
              ><i :style="{ width: `${r.percent}%` }"></i></span
          ></span>
        </li>
      </ul>
    </template>

    <template v-else-if="tab === 'From library'">
      <label class="pl-field search"
        ><span class="label">Search the track library</span
        ><input v-model="query" type="search" autocomplete="off" data-focus
      /></label>
      <p v-if="libError" class="field-error">{{ libError }}</p>
      <p v-else-if="libraryTotal !== null" class="small">
        {{ countText(page.total, 'track') }} found in {{ libraryTotal }}
      </p>
      <ul v-if="found.length" class="found">
        <li v-for="t in found" :key="t.id" :class="{ here: isHere(t) }">
          <span class="found-name">{{ trackText(t) }}</span>
          <span v-if="isHere(t)" class="in-here"
            ><BoardIcon name="check" :size="16" />In {{ placeName }}</span
          >
          <span v-else class="used">{{ usedText(t) }}</span>
          <BaseButton
            v-if="!isHere(t)"
            variant="secondary"
            :aria-label="`Add ${t.title || t.file}`"
            :disabled="busy"
            @click="addFromLibrary(t)"
            >Add</BaseButton
          >
        </li>
      </ul>
      <BaseButton
        v-if="page.page < page.pages"
        variant="secondary"
        class="block"
        @click="search(true)"
        >Show more</BaseButton
      >
    </template>

    <template v-else>
      <p>
        A link adds all tracks of the other playlist or variant. They stay read only and follow it:
        new tracks there show up here.
      </p>
      <ul class="links">
        <li v-for="r in linkRows" :key="r.key" :class="{ gray: r.why }">
          <span class="link-name"
            ><i v-if="r.color" class="dot" :style="{ background: r.color }" aria-hidden="true"></i
            >{{ r.name }}</span
          >
          <span class="link-sub">{{ r.sub }}</span>
          <BaseButton
            v-if="r.can"
            variant="secondary"
            :aria-label="`Link ${r.name}`"
            :disabled="busy"
            @click="link(r)"
            ><BoardIcon name="link" :size="14" />Link</BaseButton
          >
        </li>
      </ul>
    </template>

    <div class="pl-actions">
      <BaseButton @click="close">Done</BaseButton>
    </div>
  </PlaylistDialog>
</template>

<style scoped>
.ways {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 4px;
  padding: 4px;
  border: 1px solid #34344c;
  border-radius: 10px;
  background: #06060f;
}

.ways button {
  min-width: 0;
  height: 40px;
  padding: 0 4px;
  border: 0;
  border-radius: 7px;
  background: none;
  color: #a8a8bc;
  font: 700 14px var(--font-ui);
  white-space: nowrap;
  cursor: pointer;
}

@media (max-width: 400px) {
  .ways button {
    font-size: 13px;
  }
}

.ways button.on {
  background: #1d1d36;
  color: var(--color-primary);
  box-shadow: inset 0 0 0 1px var(--color-primary);
}

.into {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.chip {
  display: inline-flex;
  align-items: center;
  height: 36px;
  padding: 0 12px;
  border: 1px solid #34344c;
  border-radius: 18px;
  background: #06060f;
  color: #c8c8d4;
  font: 700 14px var(--font-ui);
  cursor: pointer;
}

.chip.on {
  border-color: var(--c);
  background: #1d1d36;
  color: #fff;
  box-shadow: inset 0 0 0 1px var(--c);
}

.chip:first-child {
  cursor: default;
}

.small {
  color: #a8a8bc;
  font-size: 13px;
}

.drop {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 14px;
  padding: 14px 16px;
  border: 1.5px dashed #7ea2ff;
  border-radius: var(--radius-lg);
  background: rgba(126, 162, 255, 0.05);
  color: #c8c8d4;
}

.drop.over {
  background: rgba(126, 162, 255, 0.18);
}

.drop > svg {
  flex: none;
  color: #7ea2ff;
}

.drop > span:first-of-type {
  flex: 1 1 200px;
}

.drop-buttons {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

ul {
  margin: 0;
  padding: 0;
  list-style: none;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  overflow: hidden;
}

li + li {
  border-top: 1px solid #1e1e34;
}

.uploads li {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 10px 12px;
}

.mark {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border-radius: 50%;
  background: #16224a;
  color: #a9c0ff;
  font: 700 15px var(--font-ui);
}

.ok .mark {
  background: #11301d;
  color: #8fe3a8;
}

.err .mark {
  background: #3a1418;
  color: #ff9a92;
}

.same {
  background: #0d1430;
}

.up-text {
  flex: 1;
  min-width: 0;
}

.up-text > * {
  display: block;
  overflow-wrap: anywhere;
}

.up-text b {
  color: #fff;
}

.up-text span {
  color: #a8a8bc;
  font-size: 13px;
}

.up .up-text span {
  color: var(--color-waiting-text);
}

.ok .up-text span {
  color: #8fe3a8;
}

.same .up-text span {
  color: #c9d6ff;
}

.err .up-text span {
  color: #ff9a92;
}

.up-text .bar {
  height: 4px;
  margin-top: 6px;
  border-radius: 2px;
  background: #2a2a42;
}

.bar i {
  display: block;
  height: 100%;
  border-radius: 2px;
  background: #7ea2ff;
}

.found li,
.links li {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 12px;
  padding: 8px 8px 8px 12px;
}

.found-name,
.link-name {
  flex: 1 1 220px;
  min-width: 0;
  overflow-wrap: anywhere;
  color: #fff;
  font-weight: 700;
}

.used,
.link-sub {
  flex: 0 1 auto;
  color: #b0b0c4;
  font-size: 13px;
}

.in-here {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 40px;
  color: #8fe3a8;
  font-size: 13px;
  font-weight: 700;
}

.found li.here {
  background: rgba(143, 227, 168, 0.06);
}

.link-name {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.dot {
  flex: none;
  width: 10px;
  height: 10px;
  border-radius: 50%;
}

.links li.gray .link-name {
  color: #8e8ea4;
}

.links li.gray .link-sub {
  color: #c8a0a0;
}
</style>
