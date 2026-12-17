<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
import { BaseModal } from '@shared/components';

// A popup of the Playlists pages. Close and Escape close it. The popup sits
// outside .host-page, so its content brings the look of the host pages.
withDefaults(defineProps<{ title: string; size?: 'sm' | 'md' }>(), { size: 'sm' });
const emit = defineEmits<{ close: [] }>();

const body = ref<HTMLElement | null>(null);

function escape(e: KeyboardEvent) {
  if (e.key === 'Escape') emit('close');
}
onMounted(() => {
  document.addEventListener('keydown', escape);
  body.value?.querySelector<HTMLElement>('[data-focus]')?.focus();
});
onBeforeUnmount(() => document.removeEventListener('keydown', escape));
</script>

<template>
  <BaseModal open :title="title" :size="size" @close="emit('close')">
    <div ref="body" class="host-page pl-dialog"><slot /></div>
  </BaseModal>
</template>

<style scoped>
.host-page.pl-dialog {
  gap: 18px;
  font-size: 15px;
}

.pl-dialog :deep(p) {
  margin: 0;
}

.pl-dialog :deep(.pl-actions) {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 10px;
}

.pl-dialog :deep(form) {
  display: contents;
}
</style>
