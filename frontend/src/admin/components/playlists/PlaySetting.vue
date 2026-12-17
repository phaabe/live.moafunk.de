<script setup lang="ts">
import BoardIcon from '../BoardIcon.vue';
import OnOffSwitch from './OnOffSwitch.vue';

// One setting with its switch and, in the slot, what it does right now.
defineProps<{
  icon: InstanceType<typeof BoardIcon>['$props']['name'];
  title: string;
  on: boolean;
  disabled?: boolean;
}>();
defineEmits<{ toggle: [] }>();
</script>

<template>
  <div class="setting">
    <BoardIcon :name="icon" :size="18" />
    <div class="setting-main">
      <div class="setting-head">
        <h3>{{ title }}</h3>
        <OnOffSwitch :label="title" :on="on" :disabled="disabled" @toggle="$emit('toggle')" />
      </div>
      <p class="pl-text"><slot /></p>
    </div>
  </div>
</template>

<style scoped>
.setting {
  display: flex;
  align-items: flex-start;
  gap: 12px;
}

.setting > svg {
  flex: none;
  margin-top: 13px;
  color: #b7a3ff;
}

.setting-main {
  flex: 1;
  min-width: 0;
}

.setting-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

h3 {
  margin: 0;
  color: #fff;
  font-size: var(--font-size-md);
}
</style>
