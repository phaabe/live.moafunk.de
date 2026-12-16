<script setup lang="ts">
import { ref } from 'vue';
import { useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { playlistsApi, type Playlist } from '../api';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import NameDialog from '../components/playlists/NameDialog.vue';
import NowStrip from '../components/playlists/NowStrip.vue';
import PlaylistCard from '../components/playlists/PlaylistCard.vue';
import PlaylistsHead from '../components/playlists/PlaylistsHead.vue';

// Flow screen `playlists` (rev 118): the music when no show is live. One
// playlist plays at a time, by the week plan. The strip says what listeners
// hear; one card per playlist under it.

const router = useRouter();
const { info, error, change, berlin, plan, elapsed, canChange } = usePlaylists();

const naming = ref(false);
const busy = ref(false);

async function create(name: string) {
  let id = 0;
  busy.value = true;
  const ok = await change(async () => {
    id = (await playlistsApi.create(name)).id;
  });
  busy.value = false;
  if (ok) void router.push({ name: 'playlist', params: { id } });
}

function toggle(p: Playlist, key: 'shuffle' | 'jingles') {
  const on = !p[key];
  void change(
    () => playlistsApi.update(p.id, { [key]: on }),
    () => (p[key] = on)
  );
}
</script>

<template>
  <div class="host-page">
    <PlaylistsHead text="One playlist plays at a time, when no show is live." />
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <template v-if="info">
      <section v-if="!info.playlists.length" class="board-card first">
        <span class="sign" aria-hidden="true"><BoardIcon name="music" :size="28" /></span>
        <div>
          <h2>No playlist yet</h2>
          <p class="pl-text">
            When no show is live, listeners hear the backup track. Make a playlist and add some
            tracks.
          </p>
        </div>
        <BaseButton :disabled="!canChange" data-tour="pl-new" @click="naming = true"
          ><BoardIcon name="plus" :size="16" />New playlist</BaseButton
        >
      </section>
      <template v-else>
        <NowStrip
          :info="info"
          :plan="plan"
          :elapsed="elapsed"
          :berlin="berlin"
          :can-change="canChange"
          @skip="change(playlistsApi.skip)"
        />
        <section class="all">
          <div class="all-head">
            <div>
              <h2>All playlists</h2>
              <p class="pl-text">
                The week plan says which one plays. The standard playlist fills the empty hours.
              </p>
            </div>
            <BaseButton :disabled="!canChange" data-tour="pl-new" @click="naming = true"
              ><BoardIcon name="plus" :size="16" />New playlist</BaseButton
            >
          </div>
          <div class="grid">
            <PlaylistCard
              v-for="p in info.playlists"
              :key="p.id"
              :playlist="p"
              :slots="info.slots"
              :playing="!info.live && info.state === 'ok' && info.now?.playlist === p.name"
              :can-change="canChange"
              @toggle="toggle(p, $event)"
            />
          </div>
        </section>
      </template>
    </template>
    <NameDialog
      v-if="naming && info"
      :playlists="info.playlists"
      :busy="busy"
      @close="naming = false"
      @save="create"
    />
  </div>
</template>

<style scoped>
.first {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px 20px;
  padding: 24px 20px;
}

.host-page .first {
  border: 1px dashed #5c5c78;
}

.first > div {
  flex: 1 1 260px;
}

.first h2 {
  margin: 0 0 6px;
  color: #fff;
  font: 700 22px/1.2 var(--font-family);
}

.sign {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 56px;
  height: 56px;
  border-radius: 10px;
  background: #1d1548;
  color: #b7a3ff;
}

.all {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-md);
}

.all-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px 16px;
}

.all-head > div {
  flex: 1 1 300px;
}

.all-head h2 {
  margin: 0 0 2px;
  color: #ddd;
  font: 700 15px/1.4 var(--font-family);
  letter-spacing: 0.12em;
  text-transform: uppercase;
}

.grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(100%, 340px), 1fr));
  gap: var(--spacing-lg);
}
</style>
