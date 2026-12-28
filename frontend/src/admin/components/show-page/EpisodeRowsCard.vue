<script setup lang="ts">
import type { SeriesEpisode } from '../../api';
import type { SoundcloudState } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import EpisodeRow from '../EpisodeRow.vue';
import { socialItems } from '../episode/tabs';
import PostIcons from './PostIcons.vue';
import { episodeTime } from './showPage';

// Upcoming or Past episodes of the show detail page, as the Dashboard's
// Episodes rows (EpisodeRow): the date block, the cover, the episode
// title with its mode icon in front, the SoundCloud state and the Instagram
// posts. No status tag: the card's title says it.
// Every row opens its episode, also a finished one; rows of a Show the
// viewer does not manage open it read-only.

const props = defineProps<{
  title: string;
  kind: 'upcoming' | 'past';
  episodes: SeriesEpisode[];
  /** The viewer manages this Show's episodes. */
  mine: boolean;
  empty: string;
  /** The Show's cover, for episodes without their own. */
  coverUrl?: string | null;
  coverSrcset?: string | null;
}>();

const cover = (e: SeriesEpisode) =>
  e.cover_url ? e : { cover_url: props.coverUrl, cover_srcset: props.coverSrcset };

const soundcloudState = (e: SeriesEpisode): SoundcloudState =>
  props.kind === 'upcoming' ? 'upcoming' : (e.soundcloud ?? 'none');
</script>

<template>
  <section :class="['board-card', 'episodes-card', kind]">
    <div class="board-card-head">
      <h2 class="board-card-title">
        <BoardIcon v-if="kind === 'upcoming'" name="calendar" /><svg
          v-else
          width="18"
          height="18"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <path d="M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 7v5l3 2" /></svg
        >{{ title }}
      </h2>
      <slot name="switch" />
    </div>
    <p v-if="!episodes.length" class="empty">{{ empty }}</p>
    <!-- Not a direct child of the card: the host pages' generic row styles stay off. -->
    <div v-else>
      <ul :class="['episodes', 'board-rows', `${kind}-episodes`]">
        <li v-for="e in episodes" :key="e.id">
          <EpisodeRow
            :to="`/shows/${e.id}`"
            :date="e.date"
            :time="episodeTime(e)"
            :cover-url="cover(e).cover_url"
            :cover-srcset="cover(e).cover_srcset"
            :mode="e.mode"
            :mode-label="e.mode_label"
            :title="e.title"
            :soundcloud="soundcloudState(e)"
            :read-only="!mine"
            :reruns="e.reruns"
          >
            <PostIcons
              :items="socialItems(e.instagram ?? [], e.soundcloud === 'public')"
              small
              class="row-posts"
            />
          </EpisodeRow>
        </li>
      </ul>
    </div>
  </section>
</template>

<style scoped>
.episodes {
  gap: 0;
}

.episodes > li + li {
  border-top: 1px solid #1e1e34;
}

.row-posts {
  flex: none;
  padding: 0;
}

@media (max-width: 640px) {
  .row-posts {
    display: none;
  }
}
</style>
