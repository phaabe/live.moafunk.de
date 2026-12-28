<script setup lang="ts">
import { BaseButton } from '@shared/components';
import BoardIcon from '../BoardIcon.vue';
import PlaylistDialog from './PlaylistDialog.vue';

// Asks once more before something is deleted. The slot says what goes.
defineProps<{ title: string; action: string; busy: boolean }>();
defineEmits<{ close: []; confirm: [] }>();
</script>

<template>
  <PlaylistDialog :title="title" @close="$emit('close')">
    <p><slot /></p>
    <div class="pl-actions">
      <BaseButton variant="secondary" data-focus @click="$emit('close')">Cancel</BaseButton>
      <BaseButton
        variant="secondary"
        class="quiet-danger"
        :disabled="busy"
        @click="$emit('confirm')"
        ><BoardIcon name="trash" :size="16" />{{ action }}</BaseButton
      >
    </div>
  </PlaylistDialog>
</template>
