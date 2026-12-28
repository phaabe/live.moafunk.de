<script setup lang="ts">
import { computed } from 'vue';
import type { ShowDetail } from '../../api';
import { episodeLinks } from '../../calendar';

// The three ways to add one episode (flow rev 112): Google and Outlook open in
// a new tab with the event filled in; the .ics file serves Apple Calendar and
// every other app. No download attribute: iPhones then open the file in Calendar.
const props = defineProps<{ show: ShowDetail }>();
const emit = defineEmits<{ picked: [] }>();
const links = computed(() => episodeLinks(props.show));
</script>

<template>
  <div v-if="links" class="cal-row">
    <a
      class="cal-btn"
      :href="links.google"
      target="_blank"
      rel="noopener noreferrer"
      @click="emit('picked')"
      >Google Calendar</a
    >
    <a
      class="cal-btn"
      :href="links.outlook"
      target="_blank"
      rel="noopener noreferrer"
      @click="emit('picked')"
      >Outlook</a
    >
    <a class="cal-btn" :href="links.ics" @click="emit('picked')">Apple Calendar · other (.ics)</a>
  </div>
  <p v-else class="cal-note">This episode has no time yet.</p>
</template>

<style scoped src="./calendar.css"></style>
