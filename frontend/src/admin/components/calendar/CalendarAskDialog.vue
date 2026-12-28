<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { BaseButton, BaseModal } from '@shared/components';
import { calendarApi, type ShowDetail } from '../../api';
import { episodeDay } from '../../episodeRow';
import { timeRange } from '../episode/phase';
import CalendarChoices from './CalendarChoices.vue';

// "Save this episode to your calendar?" right after Book (flow rev 113–115).
// A calendar button, Not now, Close or Escape closes it.
const props = defineProps<{ show: ShowDetail }>();
const emit = defineEmits<{ close: [] }>();

const dontAsk = ref(false);
const booked = computed(() =>
  [episodeDay(props.show.date), timeRange(props.show), props.show.series_name ?? props.show.title]
    .filter(Boolean)
    .join(' · ')
);

function close() {
  // A failed save only means the dialog comes back after the next booking.
  if (dontAsk.value) void calendarApi.setAsk(false).catch(() => undefined);
  emit('close');
}
function escape(e: KeyboardEvent) {
  if (e.key === 'Escape') close();
}
onMounted(() => document.addEventListener('keydown', escape));
onBeforeUnmount(() => document.removeEventListener('keydown', escape));
</script>

<template>
  <BaseModal open size="sm" close-on-backdrop @close="close">
    <div class="cal-ask">
      <h2 class="ask-title">Save this episode to your calendar?</h2>
      <p class="booked">Booked: {{ booked }}</p>
      <CalendarChoices :show="show" @picked="close" />
      <div class="ask-foot">
        <BaseButton variant="ghost" @click="close">Not now</BaseButton>
        <label class="dont-ask"><input v-model="dontAsk" type="checkbox" />Don’t ask again</label>
      </div>
    </div>
  </BaseModal>
</template>

<style scoped>
/* The popup sits outside .host-page: same fonts as host.css (UI text, mono heading). */
.cal-ask {
  font-family: var(--font-ui);
}

.ask-title {
  margin: 0 0 6px;
  font-family: var(--font-family);
  font-size: 18px;
}

.booked {
  margin: 0 0 14px;
  color: var(--color-text-muted);
}

.ask-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: 16px;
}

.dont-ask {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  cursor: pointer;
}
</style>
