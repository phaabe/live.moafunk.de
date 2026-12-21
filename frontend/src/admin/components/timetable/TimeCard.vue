<script setup lang="ts">
import { computed, ref, type Ref } from 'vue';
import { useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import {
  announcementsApi,
  rerunsApi,
  showsApi,
  type AnnouncementStatus,
  type Playlist,
  type PlaylistSlot,
  type Rerun,
  type ShowDetail,
} from '../../api';
import { episodeDay } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import PatternCover from '../playlists/PatternCover.vue';
import { blockStart } from '../playlists/variants';
import { howText, weekText, type Block } from '../playlists/weekPlan';
import { timeOf, type When } from './plan';
import {
  modeText,
  otherRerun,
  playsText,
  postsText,
  recordingText,
  repeatsText,
  rerunFileText,
  rerunsText,
  sinceText,
  thisTimeText,
  timeText,
  tracksText,
  whenTag,
} from './timeCard';

// The Timetable card of a picked block (flow rev 138, canvas drafts A and
// L-A): a premiere or a rerun like a Show card on Shows, a playlist time like
// a playlist card on Playlists. A 4:3 cover with tags, the name with an arrow,
// a gray line and five rows about this one time. At the bottom always Edit
// and Go to episode or Go to playlist; a grey line says why Edit is grey.

type Icon = InstanceType<typeof BoardIcon>['$props']['name'];
interface Row {
  label: string;
  icon: Icon;
  value: string;
  accent?: boolean;
}
interface Tag {
  text: string;
  look: 'soon' | 'ago' | 'onair' | 'playing' | 'premiere' | 'rerun' | 'playlist' | 'plain';
}

const props = defineProps<{
  block: Block;
  when: When;
  monday: string;
  /** Minutes from this Monday 00:00 to now. */
  now: number;
  /** Today in Berlin, "YYYY-MM-DD". */
  today: string;
  /** A playlist time: its playlist. */
  playlist?: Playlist;
  slots: PlaylistSlot[];
  /** Why Edit is grey; null when it may be used. */
  editOff: string | null;
}>();
const emit = defineEmits<{ edit: [] }>();

const router = useRouter();
const b = props.block;
const id = b.show?.id ?? b.rerun?.show_id;

// The episode's details, reruns and posts: undefined while they load, null when they could not.
const detail = ref<ShowDetail | null>();
const reruns = ref<Rerun[] | null>();
const posts = ref<AnnouncementStatus[] | null>();
async function load<T>(into: Ref<T | null | undefined>, get: () => Promise<T>) {
  try {
    into.value = await get();
  } catch {
    into.value = null;
  }
}
if (id) {
  void load(detail, () => showsApi.get(id));
  void load(reruns, async () => (await rerunsApi.episode(id)).reruns);
  if (b.show && props.when === 'ahead') void load(posts, () => announcementsApi.status(id));
}
const got = <T,>(v: T | null | undefined, text: (v: T) => string) =>
  v === undefined ? '…' : v === null ? 'Could not load' : text(v);

const time = computed(() => timeOf(b, props.monday));
/** The day it starts: a playlist time after midnight began the day before. */
const date = b.show?.date ?? b.rerun?.date ?? blockStart(b, props.monday);
const past = computed(() => props.when === 'past');

const kindName = b.show ? 'Episode' : b.rerun ? 'Replay' : 'Playlist';
const name = computed(() =>
  b.slot ? (props.playlist?.name ?? '') : ((b.show ?? b.rerun)!.name ?? '')
);
const nameLink = computed(() => {
  if (b.slot) return { name: 'playlist', params: { id: b.slot.playlist_id } };
  const slug = detail.value?.series_slug;
  return slug ? `/shows/${slug}` : `/shows/${id}`;
});
/** The episode title, unless it is the name (an episode without a Show). */
const line = computed(() => {
  if (b.slot) return props.playlist ? howText(props.playlist) : '';
  const title = (b.show ?? b.rerun)!.title;
  return title && title !== name.value ? title : '';
});

const cover = computed(() => {
  const d = detail.value;
  if (!d) return null;
  return d.cover_url
    ? { src: d.cover_url, srcset: d.cover_srcset }
    : d.series_cover_url
      ? { src: d.series_cover_url, srcset: d.series_cover_srcset }
      : null;
});

const TAG_ICON: Partial<Record<Tag['look'], Icon>> = {
  playing: 'music',
  premiere: 'mic',
  rerun: 'repeat',
  playlist: 'music',
};
const tags = computed<Tag[]>(() => {
  const first: Tag =
    props.when === 'now'
      ? b.slot
        ? { text: 'Playing now', look: 'playing' }
        : { text: '● On air', look: 'onair' }
      : { text: whenTag(props.when, date, props.today), look: past.value ? 'ago' : 'soon' };
  if (b.show) {
    const mode = b.show.mode === 'prerecorded' ? 'Pre-recorded' : 'Live';
    return [first, { text: 'Episode', look: 'premiere' }, { text: mode, look: 'plain' }];
  }
  if (b.rerun)
    return [first, { text: `Replay ${b.rerun.number} of ${b.rerun.total}`, look: 'rerun' }];
  const standard: Tag[] = props.playlist?.standard ? [{ text: 'Standard', look: 'plain' }] : [];
  return [first, ...standard, { text: 'Playlist', look: 'playlist' }];
});

const rows = computed<Row[]>(() => {
  const accent = !past.value;
  if (b.show) {
    const s = b.show;
    const at: Row = {
      label: 'When',
      icon: 'calendar',
      value: timeText(s.date, s.start_time, s.end_time),
    };
    const hosts: Row = { label: 'Hosts', icon: 'users', value: s.hosts?.join(', ') || 'None' };
    const again: Row = { label: 'Replays', icon: 'repeat', value: got(reruns.value, rerunsText) };
    const mode: Row = { label: 'Mode', icon: 'mic', value: modeText(s.mode, detail.value ?? null) };
    if (props.when === 'ahead') {
      const p = { label: 'Posts', icon: 'instagram' as const, value: got(posts.value, postsText) };
      return [{ ...at, accent: true }, mode, hosts, again, p];
    }
    if (props.when === 'now') {
      const onAir = sinceText(time.value.start, props.now);
      return [
        { label: 'On air', icon: 'live', value: onAir, accent: true },
        at,
        hosts,
        again,
        mode,
      ];
    }
    const rec: Row = {
      label: 'Recording',
      icon: 'cassette',
      value: got(detail.value, recordingText),
    };
    return [at, rec, hosts, again, mode];
  }
  if (b.rerun) {
    const r = b.rerun;
    const first = [episodeDay(r.first.date), r.first.start_time].filter(Boolean).join(' · ');
    const other = reruns.value
      ? otherRerun(reruns.value, r.id)
      : { label: 'Other replay', value: got(reruns.value, () => '') };
    return [
      {
        label: 'When',
        icon: 'calendar',
        value: timeText(r.date, r.start_time, r.end_time),
        accent,
      },
      { label: 'First aired', icon: 'broadcast', value: first },
      { label: 'Set by', icon: 'user', value: r.set_by_host ? 'A host' : 'The app' },
      { label: other.label, icon: 'repeat', value: other.value },
      { label: 'Plays', icon: 'headphones', value: got(detail.value, rerunFileText) },
    ];
  }
  const s = b.slot!;
  const p = props.playlist;
  // A premiere can cut it: then it stops at the end of its block, else at its own end.
  const end = b.to < 1440 ? b.day * 1440 + b.to : time.value.start + time.value.length;
  return [
    {
      label: 'This time',
      icon: 'calendar',
      value: thisTimeText(s, date, props.when === 'now' ? end - props.now : null),
      accent,
    },
    { label: 'Repeats', icon: 'repeat', value: repeatsText(s) },
    { label: 'Plays', icon: 'music', value: p ? playsText(s, p, date) : '' },
    { label: 'Tracks', icon: 'list', value: p ? tracksText(p) : '' },
    {
      label: 'This week',
      icon: 'clock',
      value: weekText(props.monday, props.slots, s.playlist_id),
    },
  ];
});

function go() {
  if (b.slot) void router.push({ name: 'playlist-when', params: { id: b.slot.playlist_id } });
  else void router.push(`/shows/${id}`);
}
</script>

<template>
  <article :class="['time-card', { past, rerun: !!block.rerun }]">
    <div class="cover">
      <PatternCover v-if="block.slot" :id="block.slot.playlist_id" :name="name" />
      <img
        v-else-if="cover"
        :src="cover.src"
        :srcset="cover.srcset ?? undefined"
        sizes="340px"
        alt=""
      />
      <BoardIcon v-else-if="detail !== undefined" name="image" :size="40" />
      <span class="tags">
        <span v-for="t in tags" :key="t.text" :class="['pill', 'pl-tag', t.look]"
          ><BoardIcon v-if="TAG_ICON[t.look]" :name="TAG_ICON[t.look]!" :size="12" />{{
            t.text
          }}</span
        >
      </span>
    </div>
    <div class="body">
      <!-- What it is, for screen readers: the tags show it on the cover. -->
      <h2 class="sr-only">{{ kindName }}</h2>
      <hgroup class="title">
        <h3 class="name">
          <router-link :to="nameLink" class="name-link"
            ><span>{{ name }}</span
            ><BoardIcon name="chevron" :size="22"
          /></router-link>
        </h3>
        <p v-if="line" class="line">{{ line }}</p>
      </hgroup>
      <dl class="facts">
        <div v-for="r in rows" :key="r.label" :class="{ accent: r.accent }">
          <dt>{{ r.label }}</dt>
          <dd><BoardIcon :name="r.icon" :size="16" />{{ r.value }}</dd>
        </div>
      </dl>
      <div class="actions">
        <BaseButton variant="secondary" class="edit" :disabled="!!editOff" @click="emit('edit')"
          ><BoardIcon name="pencil" :size="16" />Edit</BaseButton
        >
        <BaseButton variant="secondary" class="go" @click="go"
          >{{ block.slot ? 'Go to playlist' : 'Go to episode' }}<BoardIcon name="next" :size="16"
        /></BaseButton>
      </div>
      <p v-if="editOff" class="why">{{ editOff }}</p>
    </div>
  </article>
</template>

<style scoped>
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

/* On a computer the card keeps the side card's height: the rows scroll, the cover stays. */
.time-card {
  flex: 1 1 auto;
  display: flex;
  flex-direction: column;
  min-height: 0;
}

.cover {
  position: relative;
  flex: none;
  display: grid;
  place-items: center;
  aspect-ratio: 4 / 3;
  overflow: hidden;
  background: #16162c;
  color: #5c5c78;
}

.cover img,
.cover .pattern-cover {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
}

/* A rerun and what is over: a dimmed cover. */
.rerun .cover > :not(.tags),
.past .cover > :not(.tags) {
  filter: saturate(0.4) brightness(0.7);
}

.tags {
  position: absolute;
  top: 12px;
  left: 12px;
  right: 12px;
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

/* On any cover: a dark ground. */
.tags .pl-tag {
  background: #06060f;
  color: #fff;
}

.tags .pl-tag.soon {
  border: 1.5px solid var(--color-primary);
  color: var(--color-primary);
}

.tags .pl-tag.ago {
  border-color: #707088;
  color: #c8c8d4;
}

.tags .pl-tag.onair {
  border: 1.5px solid var(--color-primary);
}

.tags .pl-tag.playing {
  background: var(--color-playlist-bg);
  color: var(--color-playlist-text);
}

.tags .pl-tag.premiere {
  border-color: var(--color-show);
  background: var(--color-show);
  color: var(--color-show-text);
}

.tags .pl-tag.rerun {
  border-color: var(--color-show);
  background: var(--color-replay-bg);
  color: var(--color-replay-text);
}

.tags .pl-tag.playlist {
  border-color: #463790;
  background: #463790;
}

.body {
  flex: 1 1 auto;
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-height: 0;
  padding: 16px 18px 18px;
  overflow-y: auto;
}

.title {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
}

.name {
  margin: 0;
  font: 700 24px/1.15 var(--font-family);
  color: #fff;
  overflow-wrap: anywhere;
}

.name-link {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: inherit;
  text-decoration: none;
}

.name-link svg {
  flex: none;
  color: var(--color-primary);
}

.name-link:hover span,
.name-link:focus-visible span {
  text-decoration: underline;
  text-underline-offset: 4px;
}

.line {
  margin: 0;
  font: 600 13px var(--font-ui);
  color: #a0a0b4;
  overflow-wrap: anywhere;
}

/* The rows of a Show card. */
.facts {
  display: flex;
  flex-direction: column;
  margin: 0;
  border-top: 1px solid #2a2a42;
}

.facts > div {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 42px;
  padding: 6px 0;
  border-bottom: 1px solid #2a2a42;
}

.facts dt {
  flex: none;
  width: 96px;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #a8a8bc;
}

.facts dd {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  color: #e4e4ee;
  overflow-wrap: anywhere;
}

.facts dd svg {
  flex: none;
  color: #8e8ea4;
}

.facts .accent dd,
.facts .accent dd svg {
  color: var(--color-primary);
}

/* Edit in a quiet yellow, Go to in a quiet violet, one under the other. */
.actions {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: auto;
}

.time-card .actions :deep(button.base-button.edit) {
  background: #221f00;
  border: 1px solid #5c5620;
  color: var(--color-primary);
}

.time-card .actions :deep(button.base-button.edit:hover:not(:disabled)) {
  background: #2e2a00;
  border-color: #8f8536;
}

.time-card .actions :deep(button.base-button.go) {
  background: #1d1548;
  border: 1px solid #43357f;
  color: var(--color-playlist-text);
}

.time-card .actions :deep(button.base-button.go:hover) {
  background: #271d5e;
  border-color: #6f56cf;
}

.why {
  margin: 0;
  font-size: 12px;
  line-height: 1.4;
  color: #b4b4c8;
}
</style>
