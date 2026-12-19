<script setup lang="ts">
import { computed } from 'vue';
import { useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import type { Playlist, PlaylistSlot } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import PatternCover from './PatternCover.vue';
import { countText, howText, playsLine, sizeText, weekText } from './weekPlan';

// One playlist on Playlists (flow rev 132): the size and build of a Show card
// on Shows. A 4:3 pattern cover with the tags, the name, a gray line and
// three fixed rows; the whole card opens the playlist. Add tracks and Book
// schedule open the playlist with that popup open.
const props = defineProps<{
  playlist: Playlist;
  slots: PlaylistSlot[];
  playing: boolean;
  /** Monday of this week (Berlin), for This week. */
  monday: string;
}>();

const router = useRouter();

const plays = computed(() => playsLine(props.playlist, props.slots));
const idle = computed(() => plays.value === 'Not planned');
/** "29 tracks · 2 h 25 min · 3 variants · 1 link · by jens" */
const countLine = computed(() => {
  const p = props.playlist;
  return [
    sizeText(p.tracks, p.seconds),
    p.variants.length && countText(p.variants.length, 'variant'),
    p.links.length && countText(p.links.length, 'link'),
    p.created_by && `by ${p.created_by}`,
  ]
    .filter(Boolean)
    .join(' · ');
});
const facts = computed(() => [
  { label: 'Plays', icon: 'clock' as const, value: plays.value, muted: idle.value },
  {
    label: 'This week',
    icon: 'calendar' as const,
    value: weekText(props.monday, props.slots, props.playlist.id),
    muted: false,
  },
  {
    label: 'How it plays',
    icon: props.playlist.shuffle ? ('shuffle' as const) : ('list' as const),
    value: howText(props.playlist),
    muted: false,
  },
]);
const open = (name: 'playlist' | 'playlist-when', query: Record<string, string>) =>
  router.push({ name, params: { id: props.playlist.id }, query });
</script>

<template>
  <section
    :class="['board-card', 'pl-item', { playing, idle }]"
    :aria-label="playlist.name"
    data-tour="pl-card"
  >
    <div class="cover">
      <PatternCover :id="playlist.id" :name="playlist.name" />
      <span v-if="playing || playlist.standard" class="tags">
        <span v-if="playing" class="pl-tag playing"
          ><BoardIcon name="music" :size="12" />Playing now</span
        >
        <span v-if="playlist.standard" class="pl-tag">Standard</span>
      </span>
    </div>
    <div class="body">
      <hgroup class="title">
        <h3 class="name">
          <!-- The one link of the card; it stretches over the whole card. -->
          <router-link :to="{ name: 'playlist', params: { id: playlist.id } }" class="name-link"
            ><span>{{ playlist.name }}</span
            ><BoardIcon name="chevron" :size="22"
          /></router-link>
        </h3>
        <p class="count">{{ countLine }}</p>
      </hgroup>
      <dl class="facts">
        <div v-for="f in facts" :key="f.label" :class="{ muted: f.muted }">
          <dt>{{ f.label }}</dt>
          <dd><BoardIcon :name="f.icon" :size="16" />{{ f.value }}</dd>
        </div>
      </dl>
      <div class="actions">
        <BaseButton variant="secondary" class="add" @click="open('playlist', { add: 'tracks' })"
          ><BoardIcon name="plus" :size="16" />Add tracks</BaseButton
        >
        <BaseButton
          variant="secondary"
          class="book"
          @click="open('playlist-when', { book: 'time' })"
          ><BoardIcon name="calendar-plus" :size="16" />Book schedule</BaseButton
        >
      </div>
    </div>
  </section>
</template>

<style scoped>
/* The build of MyShowCard (compact): the name link covers the whole card. */
.pl-item {
  position: relative;
  display: flex;
  flex-direction: column;
  min-width: 0;
  transition: border-color 0.15s;
}

.host-page .pl-item:hover,
.host-page .pl-item:focus-within {
  border-color: #43357f;
}

.host-page .pl-item.playing {
  border-color: var(--color-playlist);
}

.cover {
  position: relative;
  aspect-ratio: 4 / 3;
  overflow: hidden;
}

.cover .pattern-cover {
  width: 100%;
  height: 100%;
}

.idle .cover .pattern-cover {
  opacity: 0.35;
}

.tags {
  position: absolute;
  top: 14px;
  left: 14px;
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

/* On any pattern: the tags get a dark ground. */
.tags .pl-tag {
  background: #06060f;
}

.body {
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 18px 20px 20px;
}

.title {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
}

.name {
  margin: 0;
  font: 700 28px/1.1 var(--font-family);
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

.name-link::after {
  content: '';
  position: absolute;
  inset: 0;
}

.name-link svg {
  flex: none;
  color: var(--color-primary);
}

.pl-item:hover .name-link span,
.name-link:focus-visible span {
  text-decoration: underline;
  text-underline-offset: 4px;
}

.count {
  margin: 0;
  font: 600 13px var(--font-ui);
  color: #a0a0b4;
}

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
  width: 120px;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #a8a8bc;
}

.facts dd {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: #e4e4ee;
  overflow-wrap: anywhere;
}

.facts dd svg {
  flex: none;
  color: #8e8ea4;
}

.facts .muted dd {
  color: #a8a8bc;
  font-weight: 500;
}

/* Above the card link: quiet yellow (tracks) and quiet violet (times). */
.actions {
  position: relative;
  z-index: 1;
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  margin-top: auto;
}

.actions :deep(.base-button) {
  flex: 1 1 0;
  white-space: nowrap;
}

.pl-item .actions :deep(button.base-button.add) {
  background: #221f00;
  border: 1px solid #5c5620;
  color: var(--color-primary);
}

.pl-item .actions :deep(button.base-button.add:hover) {
  background: #2e2a00;
  border-color: #8f8536;
}

.pl-item .actions :deep(button.base-button.book) {
  background: #1d1548;
  border: 1px solid #43357f;
  color: var(--color-playlist-text);
}

.pl-item .actions :deep(button.base-button.book:hover) {
  background: #271d5e;
  border-color: #6f56cf;
}
</style>
