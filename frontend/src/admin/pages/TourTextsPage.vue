<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { BaseButton } from '@shared/components';
import { settingsApi, type StepText, type TourTexts, type WelcomeText } from '../api';
import { useFlash } from '../composables/useFlash';
import { useTourStore } from '../stores/tour';
import { STEP_TOURS, stepKey, TOURS, WELCOME, type TourStep } from '../tour/tours';

/**
 * Configuration › Help tours (admins): the start message, the text of every help
 * tour step, and which tours and steps are shown. Only changes are stored; the
 * rest follows the default texts in tours.ts.
 */
type WelcomeField = keyof typeof WELCOME;
const WELCOME_FIELDS = Object.keys(WELCOME) as WelcomeField[];
interface StepRow {
  key: string;
  def: TourStep;
  title: string;
  text: string;
  on: boolean;
}
interface TourRow {
  key: string;
  page: string;
  on: boolean;
  steps: StepRow[];
}

const flash = useFlash();
const tourStore = useTourStore();

const rows = ref<TourRow[]>([]);
const loading = ref(true);
/** Saving after a failed load would delete the stored edits. */
const loadFailed = ref(false);
const saving = ref(false);
const saved = ref('');
const welcome = ref({ ...WELCOME, version: 0, again: false });
const savedWelcome = ref('');
/** The tour whose "Show again" is running. */
const resetting = ref('');

/** A step's tour starts only from its own ?, so it never opens by itself. */
const opensByItself = (key: string) => !(STEP_TOURS as readonly string[]).includes(key);

function build(texts: TourTexts): TourRow[] {
  return Object.entries(TOURS).map(([key, tour]) => ({
    key,
    page: tour.page,
    on: !texts[key]?.off,
    steps: tour.steps.map((def) => {
      const edit = texts[key]?.steps?.[stepKey(def)];
      return {
        key: stepKey(def),
        def,
        title: edit?.title || def.title,
        text: edit?.text || def.text,
        on: !edit?.off,
      };
    }),
  }));
}

/** What differs from the defaults; an empty field means the default. */
function edits(): TourTexts {
  const out: TourTexts = {};
  for (const tour of rows.value) {
    const steps: Record<string, StepText> = {};
    for (const s of tour.steps) {
      const edit: StepText = {};
      const title = s.title.trim();
      const text = s.text.trim();
      if (title && title !== s.def.title) edit.title = title;
      if (text && text !== s.def.text) edit.text = text;
      if (!s.on) edit.off = true;
      if (Object.keys(edit).length > 0) steps[s.key] = edit;
    }
    const changed = Object.keys(steps).length > 0;
    if (!tour.on || changed) {
      out[tour.key] = { ...(tour.on ? {} : { off: true }), ...(changed ? { steps } : {}) };
    }
  }
  return out;
}

/** The start message's differences from the default; `again` raises the version. */
function welcomeEdit(): WelcomeText {
  const out: WelcomeText = {};
  for (const k of WELCOME_FIELDS) {
    const v = welcome.value[k].trim();
    if (v && v !== WELCOME[k]) out[k] = v;
  }
  const version = welcome.value.version + (welcome.value.again ? 1 : 0);
  if (version) out.version = version;
  return out;
}

const toursDirty = computed(() => !loading.value && JSON.stringify(edits()) !== saved.value);
const welcomeDirty = computed(
  () => !loading.value && JSON.stringify(welcomeEdit()) !== savedWelcome.value
);
const dirty = computed(() => toursDirty.value || welcomeDirty.value);
const welcomeEdited = computed(() => WELCOME_FIELDS.some((k) => welcome.value[k] !== WELCOME[k]));

const edited = (s: StepRow) => s.title !== s.def.title || s.text !== s.def.text;
const activeCount = (tour: TourRow) => tour.steps.filter((s) => s.on).length;
const tourEdited = (tour: TourRow) => !tour.on || tour.steps.some((s) => !s.on || edited(s));

function reset(s: StepRow) {
  s.title = s.def.title;
  s.text = s.def.text;
}

function resetWelcome() {
  Object.assign(welcome.value, WELCOME);
}

function show(texts: TourTexts) {
  rows.value = build(texts);
  saved.value = JSON.stringify(edits());
}

function showWelcome(w: WelcomeText) {
  welcome.value = {
    emoji: w.emoji || WELCOME.emoji,
    title: w.title || WELCOME.title,
    text: w.text || WELCOME.text,
    version: w.version ?? 0,
    again: false,
  };
  savedWelcome.value = JSON.stringify(welcomeEdit());
}

async function load() {
  try {
    const [texts, w] = await Promise.all([settingsApi.getTours(), settingsApi.getWelcome()]);
    show(texts);
    showWelcome(w);
  } catch (e) {
    loadFailed.value = true;
    flash.error(`Help tours not loaded: ${(e as Error).message}`);
  } finally {
    loading.value = false;
  }
}

async function save() {
  saving.value = true;
  try {
    // The "?" and the start message on the other pages use the edits at once.
    if (toursDirty.value) {
      const texts = await settingsApi.setTours(edits());
      show(texts);
      tourStore.texts = texts;
    }
    if (welcomeDirty.value) {
      const again = welcome.value.again;
      const w = await settingsApi.setWelcome(welcomeEdit());
      showWelcome(w);
      tourStore.welcomeText = w;
      if (again) {
        flash.success('Saved. Users see the start message again on their next login.');
        return;
      }
    }
    flash.success('Help tours saved');
  } catch (e) {
    flash.error(`Not saved: ${(e as Error).message}`);
  } finally {
    saving.value = false;
  }
}

/** Every user gets the tour once more on their next visit, e.g. after its page changed. */
async function showAgain(tour: TourRow) {
  resetting.value = tour.key;
  try {
    const { reset } = await settingsApi.resetTourSeen(tour.key);
    tourStore.seen = tourStore.seen.filter((k) => k !== tour.key);
    const had = reset === 1 ? '1 user had' : `${reset} users had`;
    flash.success(`${tour.page} tour opens again on the next visit (${had} seen it)`);
  } catch (e) {
    flash.error(`Not reset: ${(e as Error).message}`);
  } finally {
    resetting.value = '';
  }
}

onMounted(load);
</script>

<template>
  <div class="tour-texts-page">
    <div class="page-header">
      <h1 class="page-title">Help tours</h1>
    </div>
    <p class="text-muted intro">
      What the ? on each page explains. Unchecked tours and steps are not shown. An empty field uses
      the default text.
    </p>

    <p v-if="loading" class="text-muted">Loading…</p>
    <template v-else-if="!loadFailed">
      <section class="card welcome" aria-labelledby="welcome-heading">
        <div class="step-head">
          <h2 id="welcome-heading" class="welcome-heading">Start message</h2>
          <button v-if="welcomeEdited" type="button" class="reset" @click="resetWelcome">
            Reset to default
          </button>
        </div>
        <p class="text-muted hint">
          The box a user gets on their first visit to the Dashboard. Not shown while the Dashboard
          tour is off. <code>{name}</code> is the user's name.
        </p>
        <div class="welcome-row">
          <input
            v-model="welcome.emoji"
            class="input emoji"
            maxlength="16"
            :placeholder="WELCOME.emoji"
            aria-label="Start message emoji"
          />
          <input
            v-model="welcome.title"
            class="input"
            maxlength="200"
            :placeholder="WELCOME.title"
            aria-label="Start message title"
          />
        </div>
        <textarea
          v-model="welcome.text"
          class="input"
          rows="3"
          maxlength="1000"
          :placeholder="WELCOME.text"
          aria-label="Start message text"
        ></textarea>
        <label class="check">
          <input v-model="welcome.again" type="checkbox" />
          Show again on next login, also to users who saw it before
        </label>
      </section>

      <details v-for="tour in rows" :key="tour.key" class="card tour">
        <summary>
          <span class="tour-name">{{ tour.page }}</span>
          <code class="tour-key">{{ tour.key }}</code>
          <span class="tour-state text-muted">
            <template v-if="!tour.on">Off</template>
            <template v-else>{{ activeCount(tour) }} of {{ tour.steps.length }} steps</template>
            <template v-if="tourEdited(tour)"> · edited</template>
          </span>
        </summary>

        <label class="check tour-on">
          <input v-model="tour.on" type="checkbox" />
          Tour active
        </label>
        <div v-if="opensByItself(tour.key)" class="tour-again">
          <BaseButton
            variant="secondary"
            size="sm"
            :loading="resetting === tour.key"
            @click="showAgain(tour)"
          >
            Show again to everyone
          </BaseButton>
          <span class="text-muted">Opens once more on each user's next visit to the page.</span>
        </div>

        <ol class="steps" :class="{ off: !tour.on }">
          <li v-for="(s, i) in tour.steps" :key="s.key" class="step" :class="{ off: !s.on }">
            <div class="step-head">
              <label class="check">
                <input v-model="s.on" type="checkbox" :aria-label="`Step ${i + 1} active`" />
                Step {{ i + 1 }}
              </label>
              <button v-if="edited(s)" type="button" class="reset" @click="reset(s)">
                Reset to default
              </button>
            </div>
            <input
              v-model="s.title"
              class="input"
              maxlength="200"
              :placeholder="s.def.title"
              :aria-label="`Step ${i + 1} title`"
            />
            <textarea
              v-model="s.text"
              class="input"
              rows="3"
              maxlength="1000"
              :placeholder="s.def.text"
              :aria-label="`Step ${i + 1} text`"
            ></textarea>
          </li>
        </ol>
      </details>

      <div class="save-bar">
        <span class="text-muted">{{ dirty ? 'Unsaved changes' : 'All saved' }}</span>
        <BaseButton :disabled="!dirty" :loading="saving" @click="save">Save</BaseButton>
      </div>
    </template>
  </div>
</template>

<style scoped>
.tour-texts-page {
  max-width: var(--page-narrow);
  margin-inline: auto;
}

.intro {
  margin: calc(-1 * var(--spacing-md)) 0 var(--spacing-lg);
}

.tour {
  padding: 0;
  margin-bottom: var(--spacing-sm);
}

summary {
  display: flex;
  align-items: baseline;
  gap: var(--spacing-sm);
  padding: var(--spacing-md) var(--spacing-lg);
  cursor: pointer;
}

.tour-name {
  font-weight: var(--font-weight-bold);
}

.tour-key {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.tour-state {
  margin-left: auto;
  font-size: var(--font-size-sm);
}

.tour[open] summary {
  border-bottom: 1px solid var(--color-border);
}

.tour-on {
  padding: var(--spacing-md) var(--spacing-lg) 0;
}

.tour-again {
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
  padding: var(--spacing-sm) var(--spacing-lg) 0;
  font-size: var(--font-size-sm);
}

.steps {
  list-style: none;
  margin: 0;
  padding: var(--spacing-md) var(--spacing-lg) var(--spacing-lg);
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.steps.off,
.step.off .input {
  opacity: 0.5;
}

.step {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
}

.step-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.check {
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
  font-weight: var(--font-weight-medium);
  cursor: pointer;
}

.input {
  width: 100%;
  padding: var(--spacing-sm);
  background: var(--color-bg);
  color: var(--color-text);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  font: inherit;
}

textarea.input {
  resize: vertical;
}

.reset {
  background: none;
  border: none;
  padding: 0;
  color: var(--color-primary);
  font-size: var(--font-size-sm);
  cursor: pointer;
}

/* Same field look as a step, in its own card above the tours. */
.welcome {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  margin-bottom: var(--spacing-lg);
}

.welcome-heading {
  margin: 0;
  font-size: var(--font-size-lg);
}

.hint {
  margin: 0 0 var(--spacing-xs);
  font-size: var(--font-size-sm);
}

.welcome-row {
  display: flex;
  gap: var(--spacing-xs);
}

.input.emoji {
  flex: none;
  width: 4.5rem;
  text-align: center;
}

.welcome .check {
  margin-top: var(--spacing-xs);
}

/* Stays in sight while a long tour is open. */
.save-bar {
  position: sticky;
  bottom: 0;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: var(--spacing-md);
  margin-top: var(--spacing-lg);
  padding: var(--spacing-md) 0;
  background: var(--color-bg);
  border-top: 1px solid var(--color-border);
}
</style>
