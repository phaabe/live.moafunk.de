<script setup lang="ts">
import { computed } from 'vue';
import type { SeriesOverviewItem, UpcomingEpisode } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import CardAction from './CardAction.vue';
import EpisodeHead from './EpisodeHead.vue';
import ShowCover from './ShowCover.vue';
import { airWindow, dayAndTime, episodeCount, hostsOf, modeAndHosts, startsIn } from './dashboard';

// Dashboard card "My next show" (#1049): the host's next episode, a countdown
// and Open episode, the page's one primary (yellow) button. Without one it
// shows link cards: book the host's Show with the most episodes (its cover),
// Book another show (to Shows) with more than one Show; without a Show, New show.
const props = defineProps<{
  episode: UpcomingEpisode | null;
  coverUrl: string | null;
  coverSrcset?: string | null;
  /** The host's own Shows (owner or co-host), most episodes first; null until they load. */
  myShows: SeriesOverviewItem[] | null;
  /** The episodes could not load. */
  error: string | null;
  loaded: boolean;
  /** The clock, in ms since the epoch. */
  now: number;
}>();

const countdown = computed(() => {
  const window = props.episode ? airWindow(props.episode) : null;
  return window ? startsIn(window.start - props.now) : null;
});
</script>

<template>
  <section class="board-card next-show-card">
    <div class="board-card-head">
      <h2 class="board-card-title"><BoardIcon name="clock" />My next show</h2>
    </div>
    <div class="board-card-body">
      <p v-if="error" class="field-error" role="alert">{{ error }}</p>
      <template v-else-if="episode">
        <EpisodeHead
          :cover-url="coverUrl"
          :cover-srcset="coverSrcset"
          :name="episode.title"
          :line="modeAndHosts(episode.mode_label, hostsOf(episode))"
          :time="dayAndTime(episode)"
        />
        <p v-if="countdown" class="countdown">{{ countdown }}</p>
        <div class="actions">
          <CardAction :to="`/shows/${episode.id}`" icon="chevron" primary>Open episode</CardAction>
        </div>
      </template>
      <template v-else-if="loaded">
        <p class="none">You have no upcoming episode.</p>
        <div v-if="myShows" class="book-cards">
          <template v-if="myShows.length">
            <router-link :to="`/shows/${myShows[0].slug}/book`" class="book-card next">
              <ShowCover
                :url="myShows[0].cover_url"
                :srcset="myShows[0].cover_srcset"
                sizes="60px"
                class="book-media"
              />
              <span class="book-text">
                <span class="book-kicker">Book next episode</span>
                <span class="book-name">{{ myShows[0].name }}</span>
                <span class="book-sub">{{ episodeCount(myShows[0].finished_episodes) }}</span>
              </span>
              <BoardIcon name="chevron" :size="22" class="book-arrow" />
            </router-link>
            <router-link v-if="myShows.length > 1" to="/shows" class="book-card">
              <span class="book-media book-icon"><BoardIcon name="grid" :size="26" /></span>
              <span class="book-text">
                <span class="book-kicker">Shows</span>
                <span class="book-name">Book another show</span>
                <span class="book-sub">Pick one of your {{ myShows.length }} Shows</span>
              </span>
              <BoardIcon name="chevron" :size="22" class="book-arrow" />
            </router-link>
          </template>
          <router-link v-else to="/shows/new" class="book-card next">
            <span class="book-media book-icon new"><BoardIcon name="plus" :size="28" /></span>
            <span class="book-text">
              <span class="book-kicker">Start here</span>
              <span class="book-name">New show</span>
              <span class="book-sub">Create your first Show</span>
            </span>
            <BoardIcon name="chevron" :size="22" class="book-arrow" />
          </router-link>
        </div>
      </template>
    </div>
  </section>
</template>

<style scoped>
.next-show-card {
  display: flex;
  flex-direction: column;
}

.board-card-body {
  flex: 1;
}

.countdown {
  margin: 0;
  font: 700 1.25rem var(--font-family);
  color: #fff;
}

.none {
  margin: 0;
  font: 700 var(--font-size-md) var(--font-family);
  color: #dcdce6;
}

.actions {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  margin-top: auto;
}

/* Without an upcoming episode: link cards, the first one yellow (the next step). */
.book-cards {
  container-type: inline-size;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.book-card {
  display: flex;
  align-items: center;
  gap: 14px;
  min-height: 84px;
  padding: 12px;
  border: 1px solid #3a3a54;
  border-radius: var(--radius-xl);
  background: #13132a;
  color: #eee;
  text-decoration: none;
}

.book-card:hover {
  border-color: #6a6a84;
  background: #18183a;
}

.book-card.next {
  border-color: var(--color-primary);
  background: #16162e;
}

.book-card.next:hover {
  background: #1c1c3a;
}

.book-card:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.book-media {
  width: 60px;
  height: 60px;
  border-radius: var(--radius-lg);
}

.book-icon {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
  border: 1px dashed #4a4a60;
  background: #1b1b36;
  color: #c0c0d4;
}

.book-icon.new {
  border: 0;
  background: var(--color-primary);
  color: #000;
}

.book-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.book-kicker,
.book-name,
.book-sub {
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.book-kicker {
  font: 700 11px var(--font-family);
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: #a0a0b4;
}

.next .book-kicker {
  color: var(--color-primary);
}

.book-name {
  font-size: 17px;
  font-weight: 700;
  color: #fff;
}

.book-sub {
  font-size: 13px;
  color: #a0a0b4;
}

.book-arrow {
  flex: none;
  color: #8e8ea4;
}

.next .book-arrow {
  color: var(--color-primary);
}

/* Narrow cards (phones, small desktops): smaller image, no arrow, so the text fits. */
@container (max-width: 320px) {
  .book-card {
    gap: 10px;
    padding: 10px;
  }

  .book-media {
    width: 48px;
    height: 48px;
  }

  .book-arrow {
    display: none;
  }
}

@media (max-width: 640px) {
  .countdown {
    font-size: 1.0625rem;
  }
}
</style>
