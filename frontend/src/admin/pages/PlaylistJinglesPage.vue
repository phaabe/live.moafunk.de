<script setup lang="ts">
import { computed, ref } from 'vue';
import { playlistsApi, type JingleSet, type Playlist } from '../api';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import JingleDialog from '../components/playlists/JingleDialog.vue';
import OnOffSwitch from '../components/playlists/OnOffSwitch.vue';
import PatternCover from '../components/playlists/PatternCover.vue';
import PlaylistsHead from '../components/playlists/PlaylistsHead.vue';
import TrackList from '../components/playlists/TrackList.vue';
import { jingleText } from '../components/playlists/weekPlan';

// Flow screen `playlist-jingles` (rev 120): short clips between the tracks.
// One list for all playlists, in an order; each playlist sets its own.

const { info, error, change, canChange } = usePlaylists();

const editing = ref<number | null>(null);
const busy = ref(false);
const edited = computed(() => info.value?.playlists.find((p) => p.id === editing.value));

function toggle(p: Playlist) {
  const jingles = !p.jingles;
  void change(
    () => playlistsApi.update(p.id, { jingles }),
    () => (p.jingles = jingles)
  );
}
async function save(jingle_set: JingleSet) {
  const p = edited.value!;
  busy.value = true;
  const ok = await change(() => playlistsApi.update(p.id, { jingle_set }));
  busy.value = false;
  if (ok) editing.value = null;
}
</script>

<template>
  <div class="host-page">
    <PlaylistsHead
      text="Short clips between the tracks: station name, show trailers. Never during a live show."
    />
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
        sortable
        :change="change"
      >
        <template #empty>Add some, then they play between the tracks.</template>
        <template #foot
          >Drag a jingle to move it. Playlists with Shuffle off play the jingles in this
          order.</template
        >
      </TrackList>

      <div class="side">
        <section v-if="info.playlists.length" class="board-card" data-tour="pl-jingle-in">
          <div class="board-card-head">
            <h2 class="board-card-title"><BoardIcon name="music" :size="16" />Jingles in</h2>
          </div>
          <ul class="lists">
            <li v-for="p in info.playlists" :key="p.id">
              <PatternCover :name="p.name" class="cover" />
              <span class="text"
                ><router-link :to="{ name: 'playlist', params: { id: p.id } }">{{
                  p.name
                }}</router-link
                ><small v-if="p.jingles"
                  >{{ jingleText(p).split(' · ')[0] }}<br />{{
                    jingleText(p).split(' · ')[1]
                  }}</small
                ><small v-else>No jingles</small></span
              >
              <OnOffSwitch
                :label="`Jingles in ${p.name}`"
                :on="p.jingles"
                :disabled="!canChange"
                @toggle="toggle(p)"
              />
              <button
                type="button"
                class="pl-icon-button"
                :aria-label="`Jingle settings of ${p.name}`"
                :disabled="!canChange"
                @click="editing = p.id"
              >
                <BoardIcon name="pencil" />
              </button>
            </li>
          </ul>
        </section>
      </div>
    </div>
    <JingleDialog
      v-if="edited"
      :playlist="edited"
      :busy="busy"
      @close="editing = null"
      @save="save"
    />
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

.lists {
  margin: 0;
  padding: 4px 8px 8px 16px;
  list-style: none;
}

.lists li {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 64px;
}

.lists .cover {
  flex: none;
  width: 36px;
  height: 36px;
  border-radius: var(--radius-lg);
}

.text {
  flex: 1;
  min-width: 0;
}

.text a {
  display: block;
  overflow-wrap: anywhere;
  color: #fff;
  font-weight: 700;
  line-height: 1.3;
  text-decoration: none;
}

.text small {
  display: block;
  color: #a8a8bc;
  font-size: 13px;
  line-height: 1.35;
}
</style>
