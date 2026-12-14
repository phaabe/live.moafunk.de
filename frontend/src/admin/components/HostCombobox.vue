<script setup lang="ts">
// Hosts as small chips (photo or initial, name, × to remove) followed by a
// search field. A click into the field opens every other host account below
// it; typing filters them (searchHosts). A pick adds the host, clears the
// text and keeps the list open. WAI-ARIA editable combobox with list
// autocomplete: focus stays in the field, arrow keys move the active option.
import { computed, nextTick, ref, useId, watch } from 'vue';
import type { HostAccount, SeriesHost } from '../api';
import { searchHosts } from '../hostSearch';
import HostAvatar from './HostAvatar.vue';

const props = withDefaults(
  defineProps<{
    choices: HostAccount[];
    placeholder: string;
    /** Id of the visible label. */
    labelledby: string;
    chips?: SeriesHost[];
    removable?: (h: SeriesHost) => boolean;
    busy?: boolean;
  }>(),
  { chips: () => [], removable: () => false, busy: false }
);
const emit = defineEmits<{ pick: [account: HostAccount]; remove: [host: SeriesHost] }>();

const listId = useId();
const root = ref<HTMLElement | null>(null);
const input = ref<HTMLInputElement | null>(null);
const text = ref('');
const open = ref(false);
const active = ref(0);

const matches = computed(() => searchHosts(props.choices, text.value));
const optionId = (i: number) => `${listId}-${i}`;

watch(matches, () => (active.value = 0));
watch(active, async (i) => {
  await nextTick();
  document.getElementById(optionId(i))?.scrollIntoView?.({ block: 'nearest' });
});

function choose(account: HostAccount) {
  if (props.busy) return;
  text.value = '';
  emit('pick', account);
}

function onKey(e: KeyboardEvent) {
  const n = matches.value.length;
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    if (!open.value) open.value = true;
    else if (n) active.value = (active.value + (e.key === 'ArrowDown' ? 1 : n - 1)) % n;
  } else if (e.key === 'Enter' && open.value && matches.value[active.value]) {
    e.preventDefault();
    choose(matches.value[active.value]);
  } else if (e.key === 'Escape' && open.value) {
    e.preventDefault();
    open.value = false;
  }
}

function onFocusOut(e: FocusEvent) {
  if (!root.value?.contains(e.relatedTarget as Node | null)) open.value = false;
}
</script>

<template>
  <div ref="root" class="host-combobox" @focusout="onFocusOut">
    <div class="box" @click="input?.focus()">
      <ul v-if="chips.length" class="chips">
        <li v-for="h in chips" :key="h.user_id" class="chip">
          <HostAvatar :name="h.username" :srcset="h.photo_srcset" :size="22" />
          <span class="chip-name">{{ h.username }}</span>
          <button
            v-if="removable(h)"
            type="button"
            class="x"
            :aria-label="`Remove ${h.username}`"
            :disabled="busy"
            @click.stop="emit('remove', h)"
          >
            ×
          </button>
        </li>
      </ul>
      <input
        ref="input"
        v-model="text"
        type="text"
        class="search"
        role="combobox"
        autocomplete="off"
        aria-autocomplete="list"
        aria-haspopup="listbox"
        :aria-labelledby="labelledby"
        :aria-expanded="open"
        :aria-controls="listId"
        :aria-activedescendant="open && matches.length ? optionId(active) : undefined"
        :placeholder="placeholder"
        @focus="open = true"
        @click="open = true"
        @input="open = true"
        @keydown="onKey"
      />
    </div>
    <ul v-if="open" :id="listId" class="options" role="listbox" aria-label="Host accounts">
      <li
        v-for="(a, i) in matches"
        :id="optionId(i)"
        :key="a.id"
        role="option"
        :aria-selected="i === active"
        :class="['option', { active: i === active }]"
        @mousedown.prevent
        @mousemove="active = i"
        @click="choose(a)"
      >
        <HostAvatar :name="a.username" :srcset="a.photo_srcset" :size="28" />
        <span>{{ a.username }}</span>
      </li>
      <li v-if="!matches.length" class="none" role="presentation">
        {{ text.trim() ? 'No matching hosts' : 'No other hosts' }}
      </li>
    </ul>
  </div>
</template>

<style scoped>
.host-combobox {
  position: relative;
}

/* Looks like the Description field above it. */
.box {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-height: 44px;
  padding: 6px 8px;
  border: 1px solid var(--color-border-light);
  border-radius: var(--radius-md);
  background-color: var(--color-surface-alt);
  cursor: text;
}

.box:focus-within {
  border-color: var(--color-primary);
}

.chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 30px;
  padding: 0 4px;
  border-radius: var(--radius-full);
  background: var(--color-surface-hover);
  font-size: var(--font-size-sm);
  font-weight: 600;
}

.chip-name {
  padding-right: 4px;
}

.x {
  width: 24px;
  height: 24px;
  margin-left: -4px;
  border: 0;
  border-radius: 50%;
  background: none;
  color: var(--color-text-muted);
  font: inherit;
  line-height: 1;
  cursor: pointer;
}

.x:hover,
.x:focus-visible {
  color: var(--color-text);
  background: rgb(255 255 255 / 10%);
}

.search {
  flex: 1 0 120px;
  min-width: 0;
  padding: 4px;
  border: 0;
  background: none;
  color: var(--color-text);
  font: inherit;
  outline: none;
}

/* About five rows; more scroll. */
.options {
  position: absolute;
  top: calc(100% + 4px);
  left: 0;
  right: 0;
  z-index: 30;
  max-height: 240px;
  overflow-y: auto;
  margin: 0;
  padding: 4px;
  list-style: none;
  border: 1px solid var(--color-border-light);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  box-shadow: 0 10px 28px rgb(0 0 0 / 45%);
}

.option {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  padding: 4px 8px;
  border-radius: var(--radius-sm);
  font-weight: 700;
  cursor: pointer;
}

.option.active {
  background: var(--color-surface-hover);
}

.none {
  padding: 10px 8px;
  color: var(--color-text-muted);
}
</style>
