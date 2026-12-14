<script setup lang="ts">
import { computed, ref } from 'vue';
import { useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { hostsApi, seriesApi, type SeriesHost } from '../api';
import { useFlash } from '../composables/useFlash';
import { useMissingFields } from '../composables/useMissingFields';
import CoverDrop from '../components/CoverDrop.vue';
import HostsField from '../components/HostsField.vue';
import SeriesFields from '../components/SeriesFields.vue';
import { useAuthStore } from '../stores/auth';
import { draftValid, emptyDraft, toNewSeries } from '../seriesDraft';

// Flow screen `new-show`: a host creates a Show (series) once, then picks
// its first date in Book Slot. Co-hosts picked here are added right after.

const router = useRouter();
const auth = useAuthStore();
const flash = useFlash();

const draft = ref(emptyDraft());
const cover = ref<File | null>(null);
const saving = ref(false);
const error = ref<string | null>(null);
const me = auth.user;
const hosts = ref<SeriesHost[]>(
  me
    ? [{ user_id: me.id, username: me.username, role: 'owner', photo_srcset: me.photo_srcset }]
    : []
);

// No Show without a cover: the button waits for one.
const canSubmit = computed(() => draftValid(draft.value) && cover.value !== null && !saving.value);

// A click on the grey button marks what is missing; a mark goes once it is filled in.
const page = ref<HTMLElement | null>(null);
const missing = useMissingFields(page);
const coverError = computed(() =>
  missing.marked.value && !cover.value ? 'Add a cover image' : undefined
);
const nameError = computed(() =>
  missing.marked.value && !draft.value.name.trim() ? 'Add a name' : undefined
);

async function createShow() {
  if (saving.value) return;
  if (!canSubmit.value) return missing.mark();
  saving.value = true;
  error.value = null;
  try {
    const created = await seriesApi.create(toNewSeries(draft.value, cover.value));
    for (const h of hosts.value.filter((h) => h.role === 'cohost')) {
      try {
        await hostsApi.addToSeries(created.slug, h.user_id);
      } catch {
        flash.error(`Could not add ${h.username} as co-host. Add them on the Show page.`);
      }
    }
    await router.push(`/shows/${created.slug}/book`);
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not create the show';
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <div ref="page" class="new-show-page">
    <router-link to="/shows" class="back-link">&lt; My Show</router-link>
    <h1 class="page-title">New Show</h1>
    <p class="intro">A show is your series. You book its episodes after this.</p>

    <section class="board-card">
      <div class="board-card-body">
        <CoverDrop v-model="cover" :error="coverError" />
        <SeriesFields v-model="draft" part="about" :name-error="nameError" />
        <HostsField data-tour="hosts" :hosts="hosts" manage @changed="hosts = $event" />
        <SeriesFields v-model="draft" part="rhythm" />
        <p class="notice tip">
          You can change all of this later. Each episode can also get its own day and time when you
          book it.
        </p>
        <p v-if="error" class="field-error" role="alert">{{ error }}</p>

        <BaseButton
          data-tour="pick-first-date"
          :aria-disabled="!canSubmit"
          :loading="saving"
          @click="createShow"
        >
          Pick first date
        </BaseButton>
      </div>
    </section>
  </div>
</template>

<style scoped>
.new-show-page {
  max-width: var(--page-narrow);
  margin-inline: auto;
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}
.back-link {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}
.page-title {
  margin: 0;
}
.intro {
  margin: 0;
  color: var(--color-text-muted);
}
/* Pink: a tip, not a warning (flow rev 50). 24 px below Time, like the
   space between the rhythm parts (rev 58). */
.tip {
  margin: var(--spacing-sm) 0 0;
  padding: var(--spacing-sm) var(--spacing-md);
  border: 1px solid rgb(244 114 182 / 45%);
  border-left-width: 4px;
  border-radius: var(--radius-md);
  background: rgb(244 114 182 / 10%);
  color: #f472b6;
  font-size: var(--font-size-sm);
}

.field-error {
  color: var(--color-error);
  font-size: var(--font-size-sm);
  margin: 0;
}
</style>
