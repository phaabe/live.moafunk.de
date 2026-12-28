<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue';
import { useRoute } from 'vue-router';
import { calendarApi, type CalendarSettings } from '../../api';
import { subscribeLinks } from '../../calendar';

// Your calendar on the own Profile (flow rev 112): subscribe once, and every
// episode the host hosts shows in their own calendar. Calendar apps check the
// link on their own (Google once or twice a day), so the text never says "live".
const route = useRoute();
const settings = ref<CalendarSettings | null>(null);
const error = ref('');
const copied = ref(false);
const root = ref<HTMLElement | null>(null);
const links = computed(() => (settings.value ? subscribeLinks(settings.value.feed_url) : null));

onMounted(async () => {
  try {
    settings.value = await calendarApi.get();
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load your calendar link';
  }
  // Subscribe to all your episodes (Add to calendar) opens /profile#calendar.
  if (route.hash === '#calendar') {
    await nextTick();
    root.value?.scrollIntoView({ block: 'center' });
  }
});

async function copy() {
  if (!settings.value) return;
  try {
    await navigator.clipboard.writeText(settings.value.feed_url);
    copied.value = true;
    setTimeout(() => (copied.value = false), 2000);
  } catch {
    error.value = 'Could not copy. Select the link in your browser instead.';
  }
}

async function reset() {
  if (
    !window.confirm(
      'Calendars that use the old link stop updating. Subscribe again with the new link.'
    )
  )
    return;
  error.value = '';
  try {
    settings.value = await calendarApi.reset();
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not reset the link';
  }
}
</script>

<template>
  <section id="calendar" ref="root" class="cal-sub">
    <h2 class="cal-title">Your calendar</h2>
    <p class="lead">
      Subscribe once: all your episodes show in your own calendar. New, moved and cancelled episodes
      change there by themselves.
    </p>
    <div v-if="links" class="cal-row">
      <a class="cal-btn" :href="links.google" target="_blank" rel="noopener noreferrer"
        >Google Calendar</a
      >
      <a class="cal-btn" :href="links.apple">Apple Calendar</a>
      <a class="cal-btn" :href="links.outlook" target="_blank" rel="noopener noreferrer">Outlook</a>
      <button type="button" class="cal-btn" @click="copy">
        {{ copied ? 'Copied' : 'Copy link' }}
      </button>
    </div>
    <p class="cal-note">Google Calendar can take up to a day to show a change.</p>
    <button v-if="links" type="button" class="reset" @click="reset">Reset link</button>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
  </section>
</template>

<style scoped src="./calendar.css"></style>
<style scoped>
.lead {
  margin: 0 0 10px;
  font-size: 14px;
  color: var(--color-text-muted);
}

.reset {
  margin-top: 6px;
  padding: 0;
  border: 0;
  background: none;
  color: var(--color-text-muted);
  font: inherit;
  font-size: 13px;
  text-decoration: underline;
  cursor: pointer;
}
</style>
