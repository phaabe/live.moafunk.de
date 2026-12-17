<script setup lang="ts">
import { computed, ref } from 'vue';
import { BaseButton } from '@shared/components';
import type { Playlist } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import PlaylistDialog from './PlaylistDialog.vue';

// Flow screens `playlist-new` and `playlist-edit`: the name, and on Edit also
// Delete playlist for who may delete it.
const props = defineProps<{
  /** The playlist to edit; none = a new one. */
  playlist?: Playlist;
  /** All playlists: a name is used once. */
  playlists: Playlist[];
  busy: boolean;
}>();
const emit = defineEmits<{ close: []; save: [name: string]; remove: [] }>();

const name = ref(props.playlist?.name ?? '');
const clean = computed(() => name.value.trim());
const taken = computed(() =>
  props.playlists.some(
    (p) => p.id !== props.playlist?.id && p.name.toLowerCase() === clean.value.toLowerCase()
  )
);
const ready = computed(() => !!clean.value && !taken.value && !props.busy);
/** The standard playlist moves first, unless it is the only one. */
const blocked = computed(() => !!props.playlist?.standard && props.playlists.length > 1);

function save() {
  if (ready.value) emit('save', clean.value);
}
</script>

<template>
  <PlaylistDialog :title="playlist ? 'Edit playlist' : 'New playlist'" @close="emit('close')">
    <form @submit.prevent="save">
      <label class="pl-field"
        ><span class="label">Name</span
        ><input v-model="name" type="text" maxlength="60" autocomplete="off" data-focus
      /></label>
      <p v-if="taken" class="field-error" role="alert">This name is taken.</p>
      <p v-else-if="!playlist" class="pl-text">It opens empty, so you can add tracks next.</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" @click="emit('close')">Cancel</BaseButton>
        <BaseButton type="submit" :disabled="!ready">{{
          playlist ? 'Save' : 'Create playlist'
        }}</BaseButton>
      </div>
    </form>
    <template v-if="playlist?.can_delete">
      <div class="pl-rule"></div>
      <div class="delete">
        <BaseButton
          variant="secondary"
          class="quiet-danger"
          :disabled="blocked || busy"
          @click="emit('remove')"
          ><BoardIcon name="trash" :size="16" />Delete playlist</BaseButton
        >
        <p v-if="blocked" class="pl-text">
          An admin must make another playlist the standard first.
        </p>
      </div>
    </template>
  </PlaylistDialog>
</template>

<style scoped>
.delete {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 14px;
}
</style>
