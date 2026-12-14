<script setup lang="ts">
// The Show's Instagram accounts (flow rev 56, Social media card): chips
// "@handle ×" and a search over every handle the station knows (host profiles
// and Shows). The last option is "Use @<text>" for a handle nobody has yet.
import { computed, onMounted, ref, useId } from 'vue';
import { hostsApi, type KnownHandle } from '../api';
import { fuzzySearch } from '../hostSearch';
import { cleanHandle, handleError } from '../promotion';
import ChipCombobox from './ChipCombobox.vue';

type Option = KnownHandle & { typed?: true };

defineProps<{ busy?: boolean }>();
/** Handles without "@", lower case. */
const handles = defineModel<string[]>({ required: true });

const labelId = useId();
const known = ref<KnownHandle[]>([]);
const error = ref<string | null>(null);
const text = ref('');

const typed = computed(() => cleanHandle(text.value).toLowerCase());
const matches = computed<Option[]>(() => {
  const free = known.value.filter((k) => !handles.value.includes(k.handle));
  const found: Option[] = fuzzySearch(free, typed.value, (k) => k.handle);
  const t = typed.value;
  const fresh =
    t && !handleError(t) && !handles.value.includes(t) && !known.value.some((k) => k.handle === t);
  return fresh ? [...found, { handle: t, typed: true }] : found;
});
const empty = computed(() => {
  const t = typed.value;
  if (!t) return 'No other handles. Type one to add it.';
  return handleError(t) ?? `@${t} is already in the list.`;
});
const optionKey = (o: Option) => (o.typed ? `use:${o.handle}` : o.handle);
const chipName = (h: string) => `@${h}`;
const removable = () => true;

function add(handle: string) {
  if (!handles.value.includes(handle)) handles.value = [...handles.value, handle];
}
const remove = (handle: string) => (handles.value = handles.value.filter((h) => h !== handle));

onMounted(async () => {
  try {
    known.value = await hostsApi.instagramHandles();
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the Instagram handles';
  }
});
</script>

<template>
  <div class="instagram-field field">
    <span :id="labelId" class="label">Instagram</span>
    <ChipCombobox
      v-model:text="text"
      :chips="handles"
      :chip-name="chipName"
      :removable="removable"
      :matches="matches"
      :option-key="optionKey"
      :empty="empty"
      :busy="busy"
      :labelledby="labelId"
      list-label="Instagram handles"
      placeholder="Add handle…"
      @pick="add($event.handle)"
      @remove="remove"
    >
      <template #option="{ option }">
        <span v-if="option.typed"
          >Use <strong>@{{ option.handle }}</strong></span
        >
        <template v-else>
          <span>@{{ option.handle }}</span>
          <span class="whose">{{ option.username ?? option.show }}</span>
        </template>
      </template>
    </ChipCombobox>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
  </div>
</template>

<style scoped>
/* A field like Description: the label above the chips. */
.instagram-field {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  flex-basis: 100%;
  min-width: 0;
}

.label {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.whose {
  margin-left: auto;
  color: var(--color-text-muted);
  font-size: var(--font-size-sm);
  font-weight: 400;
}

.field-error {
  margin: 0;
  color: var(--color-error);
  font-size: var(--font-size-sm);
}
</style>
