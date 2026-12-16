<script setup lang="ts">
import { playlistsApi, type Playlist } from '../api';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import OnOffSwitch from '../components/playlists/OnOffSwitch.vue';
import PatternCover from '../components/playlists/PatternCover.vue';
import PlaylistsHead from '../components/playlists/PlaylistsHead.vue';
import PlaySetting from '../components/playlists/PlaySetting.vue';
import TrackList from '../components/playlists/TrackList.vue';
import { countText } from '../components/playlists/weekPlan';

// Flow screen `playlist-jingles` (rev 118): short clips between the tracks.
// One list for all playlists; each playlist has a switch for them.

const { info, error, change, canChange } = usePlaylists();

function setEvery(every: number) {
  void change(
    () => playlistsApi.updateJingles({ every }),
    () => (info.value!.jingles.every = every)
  );
}
function toggleShuffle() {
  const shuffle = !info.value!.jingles.shuffle;
  void change(
    () => playlistsApi.updateJingles({ shuffle }),
    () => (info.value!.jingles.shuffle = shuffle)
  );
}
function toggle(p: Playlist) {
  const jingles = !p.jingles;
  void change(
    () => playlistsApi.update(p.id, { jingles }),
    () => (p.jingles = jingles)
  );
}
</script>

<template>
  <div class="host-page">
    <PlaylistsHead text="Short clips between the tracks: station name, show trailers." />
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <div v-if="info" class="cols">
      <TrackList
        class="main"
        owner="jingles"
        title="All jingles"
        noun="jingle"
        drop-text="Drop jingles here. One file is one jingle."
        :size="info.jingles"
        :can-change="canChange"
        :change="change"
      >
        <template #empty>Add some, then they play between the tracks.</template>
      </TrackList>

      <div class="side">
        <section class="board-card" data-tour="pl-jingle-when">
          <div class="board-card-head">
            <h2 class="board-card-title"><BoardIcon name="clock" :size="16" />When jingles play</h2>
          </div>
          <div class="pl-col">
            <div class="every">
              <span class="pl-label">One jingle after every</span>
              <div class="stepper">
                <button
                  type="button"
                  aria-label="Fewer tracks"
                  :disabled="!canChange || info.jingles.every <= 1"
                  @click="setEvery(info.jingles.every - 1)"
                >
                  <BoardIcon name="minus" :size="16" />
                </button>
                <b aria-live="polite">{{ info.jingles.every }}</b>
                <button
                  type="button"
                  aria-label="More tracks"
                  :disabled="!canChange || info.jingles.every >= 10"
                  @click="setEvery(info.jingles.every + 1)"
                >
                  <BoardIcon name="plus" :size="16" />
                </button>
                <span>{{ info.jingles.every === 1 ? 'track' : 'tracks' }}</span>
              </div>
              <div
                class="order"
                role="img"
                :aria-label="`Example: a jingle after every ${countText(info.jingles.every, 'track')}`"
              >
                <template v-for="round in 2" :key="round">
                  <i v-for="n in info.jingles.every" :key="n"></i>
                  <span><BoardIcon name="jingle" :size="15" /></span>
                </template>
              </div>
            </div>
            <div class="pl-rule"></div>
            <PlaySetting
              icon="shuffle"
              title="Shuffle"
              :on="info.jingles.shuffle"
              :disabled="!canChange"
              @toggle="toggleShuffle"
              >{{
                info.jingles.shuffle
                  ? 'Jingles come in mixed order.'
                  : 'Jingles play from top to bottom.'
              }}</PlaySetting
            >
            <p class="pl-text">Never during a live show.</p>
          </div>
        </section>
        <section v-if="info.playlists.length" class="board-card" data-tour="pl-jingle-in">
          <div class="board-card-head">
            <h2 class="board-card-title"><BoardIcon name="music" :size="16" />Jingles in</h2>
          </div>
          <div class="lists">
            <div v-for="p in info.playlists" :key="p.id">
              <PatternCover :name="p.name" class="cover" />
              <span>{{ p.name }}</span>
              <OnOffSwitch
                :label="`Jingles in ${p.name}`"
                :on="p.jingles"
                :disabled="!canChange"
                @toggle="toggle(p)"
              />
            </div>
          </div>
        </section>
      </div>
    </div>
  </div>
</template>

<style scoped>
.side {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.side .board-card-title svg {
  color: #8e8ea4;
}

.every {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.stepper {
  display: flex;
  align-items: center;
  gap: 12px;
  color: #e4e4ee;
  font-size: 15px;
  font-weight: 600;
}

.stepper b {
  min-width: 40px;
  color: #fff;
  font: 700 28px/1 var(--font-family);
  text-align: center;
}

.stepper button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  padding: 0;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  color: #eee;
  cursor: pointer;
}

.stepper button:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.order {
  display: flex;
  align-items: center;
  gap: 4px;
}

.order i {
  flex: 1;
  min-width: 4px;
  height: 26px;
  border-radius: 5px;
  background: #463790;
}

.order span {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  border-radius: 50%;
  background: #e4e4ee;
  color: #17123a;
}

.lists {
  padding: 4px 16px 8px;
}

.lists > div {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 52px;
}

.lists .cover {
  width: 36px;
  height: 36px;
  border-radius: var(--radius-lg);
}

.lists span:not(.cover) {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
  color: #fff;
  font-weight: 700;
}
</style>
