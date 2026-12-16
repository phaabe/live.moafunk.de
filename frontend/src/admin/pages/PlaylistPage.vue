<script setup lang="ts">
import { computed, ref } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { playlistsApi, type PlaylistSlot } from '../api';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import ConfirmDialog from '../components/playlists/ConfirmDialog.vue';
import NameDialog from '../components/playlists/NameDialog.vue';
import PatternCover from '../components/playlists/PatternCover.vue';
import PlaySetting from '../components/playlists/PlaySetting.vue';
import SlotDialog, { type SlotDraft } from '../components/playlists/SlotDialog.vue';
import TrackList from '../components/playlists/TrackList.vue';
import {
  countText,
  mondayOf,
  playsTimes,
  slotDays,
  slotRepeats,
} from '../components/playlists/weekPlan';

// Flow screen `playlist` (rev 118): one playlist. Its tracks on the left, how
// it plays and when on the right.

const route = useRoute();
const router = useRouter();
const id = Number(route.params.id);
const { info, error, change, berlin, plan, canChange } = usePlaylists();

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
/** " · until 22:00", when the plan says it. */
const until = computed(() =>
  plan.value.playlist?.id === id && plan.value.next ? ` · until ${plan.value.next.from}` : ''
);

const open = ref<'edit' | 'delete' | SlotDraft | null>(null);
const busy = ref(false);
/** The playlist that was the standard until it moved here on this page. */
const before = ref<string | null>(null);

async function run(what: () => Promise<unknown>) {
  busy.value = true;
  const ok = await change(what);
  busy.value = false;
  if (ok) open.value = null;
  return ok;
}

function toggle(key: 'shuffle' | 'jingles') {
  const p = playlist.value!;
  const on = !p[key];
  void change(
    () => playlistsApi.update(id, { [key]: on }),
    () => (p[key] = on)
  );
}

async function makeStandard() {
  const name = standard.value?.name ?? null;
  if (await run(() => playlistsApi.update(id, { standard: true }))) before.value = name;
}

async function remove() {
  if (await run(() => playlistsApi.remove(id))) void router.push({ name: 'playlists' });
}

/** "Its 25 tracks and its 2 times in the week plan are deleted. …" */
const deleteText = computed(() => {
  const tracks = playlist.value?.tracks ?? 0;
  const times = slots.value.length;
  const what = [
    tracks && `its ${countText(tracks, 'track')}`,
    times && `its ${countText(times, 'time')} in the week plan`,
  ].filter(Boolean);
  const text = what.join(' and ');
  return [
    text &&
      `${text[0].toUpperCase()}${text.slice(1)} ${tracks + times === 1 ? 'is' : 'are'} deleted.`,
    'This cannot be undone.',
    times && standard.value?.id !== id && `${standard.value?.name} plays at those times.`,
  ]
    .filter(Boolean)
    .join(' ');
});

const times = (s: PlaylistSlot) => `${s.start}–${s.end}`;
</script>

<template>
  <div class="host-page">
    <router-link :to="{ name: 'playlists' }" class="back-link"
      ><BoardIcon name="back" :size="16" />Playlists</router-link
    >
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <p v-else-if="info && !playlist" class="empty">This playlist does not exist.</p>
    <template v-if="info && playlist">
      <header class="pl-top">
        <PatternCover :name="playlist.name" class="cover" />
        <div class="pl-top-text">
          <h1 class="page-title">{{ playlist.name }}</h1>
          <p>
            <template v-for="(t, i) in playsTimes(playlist, info.slots)" :key="t"
              ><template v-if="i"> · </template><span>{{ t }}</span></template
            >
          </p>
          <span v-if="playing" class="pl-tag playing"
            ><BoardIcon name="music" :size="12" />Playing now{{ until }}</span
          >
        </div>
        <BaseButton variant="secondary" :disabled="!canChange" @click="open = 'edit'"
          ><BoardIcon name="pencil" :size="16" />Edit</BaseButton
        >
      </header>

      <div class="cols">
        <TrackList
          class="main"
          :owner="id"
          title="Tracks"
          noun="track"
          drop-text="Drop tracks here. Title and artist come from the file."
          :size="playlist"
          :can-change="canChange"
          :sortable="!playlist.shuffle"
          :playing="playing && !info.now?.jingle ? info.now?.song_id : null"
          :change="change"
        >
          <template #empty
            >It is skipped until it has tracks.<template v-if="standard && standard.id !== id">
              {{ standard.name }} plays in its place.</template
            ></template
          >
        </TrackList>

        <div class="side">
          <section class="board-card" data-tour="pl-how">
            <div class="board-card-head">
              <h2 class="board-card-title"><BoardIcon name="list" :size="16" />How it plays</h2>
            </div>
            <div class="pl-col">
              <PlaySetting
                icon="shuffle"
                title="Shuffle"
                :on="playlist.shuffle"
                :disabled="!canChange"
                @toggle="toggle('shuffle')"
                >{{
                  playlist.shuffle
                    ? 'The tracks of this playlist play mixed. Each one plays once before it starts again.'
                    : 'Plays from top to bottom and goes on where it stopped. Drag a track to move it.'
                }}</PlaySetting
              >
              <div class="pl-rule"></div>
              <PlaySetting
                icon="jingle"
                title="Jingles"
                :on="playlist.jingles"
                :disabled="!canChange"
                @toggle="toggle('jingles')"
                >{{
                  playlist.jingles
                    ? `One jingle after every ${countText(info.jingles.every, 'track')}.`
                    : 'No jingles while this playlist plays.'
                }}
                <router-link :to="{ name: 'playlist-jingles' }" class="jingles-link"
                  >Open Jingles</router-link
                ></PlaySetting
              >
            </div>
          </section>

          <section class="board-card" data-tour="pl-when">
            <div class="board-card-head">
              <h2 class="board-card-title"><BoardIcon name="clock" :size="16" />When it plays</h2>
              <router-link :to="{ name: 'playlist-week' }" class="pl-link"
                ><span>Week plan</span><BoardIcon name="chevron" :size="14"
              /></router-link>
            </div>
            <div class="pl-col">
              <ul v-if="slots.length" class="slots">
                <li v-for="s in slots" :key="s.id">
                  <div>
                    <span class="slot-time">{{ slotDays(s) }} · {{ times(s) }}</span
                    ><span class="slot-repeat">{{ slotRepeats(s) }}</span>
                  </div>
                  <button
                    type="button"
                    class="pl-icon-button"
                    :aria-label="`Edit ${slotDays(s)} ${times(s)}`"
                    :disabled="!canChange"
                    @click="open = s"
                  >
                    <BoardIcon name="pencil" />
                  </button>
                </li>
              </ul>
              <BaseButton
                variant="secondary"
                :disabled="!canChange"
                @click="open = { playlist_id: id }"
                ><BoardIcon name="plus" :size="16" />Add time</BaseButton
              >
              <div class="pl-rule"></div>
              <PlaySetting
                icon="music"
                title="Standard playlist"
                :on="playlist.standard"
                :disabled="!canChange || playlist.standard || busy"
                @toggle="makeStandard"
                >{{
                  !playlist.standard
                    ? `Off. ${standard?.name} plays when nothing is planned.`
                    : before
                      ? `Also plays when nothing is planned. ${before} is no longer the standard.`
                      : 'Plays when nothing is planned. To change it, turn it on for another playlist.'
                }}</PlaySetting
              >
            </div>
          </section>
        </div>
      </div>

      <NameDialog
        v-if="open === 'edit'"
        :playlist="playlist"
        :playlists="info.playlists"
        :busy="busy"
        @close="open = null"
        @save="(name) => run(() => playlistsApi.update(id, { name }))"
        @remove="open = 'delete'"
      />
      <ConfirmDialog
        v-else-if="open === 'delete'"
        :title="`Delete ${playlist.name}?`"
        action="Delete"
        :busy="busy"
        @close="open = null"
        @confirm="remove"
        >{{ deleteText }}</ConfirmDialog
      >
      <SlotDialog
        v-else-if="open"
        :draft="open"
        :playlists="info.playlists"
        :slots="info.slots"
        :week="mondayOf(berlin.date)"
        :busy="busy"
        @close="open = null"
        @save="(slot) => run(() => playlistsApi.saveSlot(slot))"
      />
    </template>
  </div>
</template>

<style scoped>
.back-link {
  text-decoration: none;
}

.pl-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px 24px;
}

.cover {
  width: 112px;
  height: 112px;
  border-radius: 12px;
}

.pl-top-text {
  flex: 1 1 180px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
}

.pl-top-text h1 {
  max-width: 100%;
  overflow-wrap: anywhere;
}

.pl-top-text p {
  margin: 0;
  color: #c8c8d4;
  font-size: 15px;
  font-weight: 600;
}

.pl-top-text p span {
  white-space: nowrap;
}

.side {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.side .board-card-title svg {
  color: #8e8ea4;
}

.jingles-link {
  color: var(--color-playlist-text);
  text-decoration: underline;
}

.slots {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.slots li {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 4px 8px 12px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: #06060f;
}

.slots li::before {
  flex: none;
  width: 6px;
  height: 32px;
  border-radius: 3px;
  background: #5b3fc4;
  content: '';
}

.slots li > div {
  flex: 1;
  min-width: 0;
}

.slot-time,
.slot-repeat {
  display: block;
}

.slot-time {
  color: #fff;
  font-weight: 700;
}

.slot-repeat {
  color: #a0a0b4;
  font-size: 13px;
}
</style>
