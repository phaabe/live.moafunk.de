<script setup lang="ts">
// The Social media fields of Edit profile and of the welcome form: the four
// common platforms with the fixed part of their link, and + Add link lines.
// Callers read the links to save with `payload()` through a template ref.
import { computed, ref } from 'vue';
import BoardIcon from './BoardIcon.vue';
import type { ProfileInput, ProfileLink, ProfilePlatform } from '../api';

const props = defineProps<{ platforms: ProfilePlatform[]; links: ProfileLink[] }>();

const GROUPS: { key: ProfilePlatform['group']; label: string }[] = [
  { key: 'music', label: 'Music' },
  { key: 'social', label: 'Social and video' },
  { key: 'other', label: 'Other' },
];

interface Line {
  id: number;
  platform: string;
  value: string;
  label: string;
}

const byKey = computed(() => new Map(props.platforms.map((p) => [p.key, p])));
const commonPlatforms = computed(() => props.platforms.filter((p) => p.group === 'common'));
const groups = computed(() =>
  GROUPS.map((g) => ({ ...g, items: props.platforms.filter((p) => p.group === g.key) }))
);

const isAddress = (p: ProfilePlatform | undefined) => p?.prefix === 'https://';
/** The address after https://, as the edit field shows it. */
const bare = (url: string) => url.replace(/^https?:\/\//, '').replace(/\/$/, '');

let nextId = 1;
const rest = [...props.links];
const common = ref<Record<string, string>>(
  Object.fromEntries(
    commonPlatforms.value.map((c) => {
      const at = rest.findIndex((l) => l.platform === c.key);
      return [c.key, at < 0 ? '' : rest.splice(at, 1)[0].value];
    })
  )
);
const lines = ref<Line[]>(
  rest.map((l) => ({
    id: nextId++,
    platform: l.platform,
    value:
      isAddress(byKey.value.get(l.platform)) && l.platform !== 'custom' ? bare(l.value) : l.value,
    label: l.label ?? '',
  }))
);

function addLine() {
  lines.value.push({ id: nextId++, platform: '', value: '', label: '' });
}

function removeLine(id: number) {
  lines.value = lines.value.filter((l) => l.id !== id);
}

function lineName(line: Line) {
  return line.platform === 'custom'
    ? line.label.trim() || 'custom link'
    : (byKey.value.get(line.platform)?.name ?? 'line');
}

/** The links to save; lines without a platform are dropped. */
function payload(): ProfileInput['links'] {
  return [
    ...commonPlatforms.value.map((p) => ({ platform: p.key, value: common.value[p.key] ?? '' })),
    ...lines.value
      .filter((l) => l.platform)
      .map((l) => ({ platform: l.platform, value: l.value, label: l.label })),
  ];
}

defineExpose({ payload });
</script>

<template>
  <div class="edit-links">
    <p class="hint">Type only your handle.</p>
    <div v-for="p in commonPlatforms" :key="p.key" class="line">
      <label class="line-name" :for="`profile-${p.key}`">{{ p.name }}</label>
      <div class="affix">
        <span v-if="p.prefix" class="fix">{{ p.prefix }}</span>
        <input
          :id="`profile-${p.key}`"
          v-model="common[p.key]"
          type="text"
          :placeholder="p.hint"
          autocapitalize="off"
          spellcheck="false"
        />
        <span v-if="p.suffix" class="fix after">{{ p.suffix }}</span>
      </div>
      <span class="line-end" aria-hidden="true"></span>
    </div>

    <hr v-if="lines.length" class="divider" />
    <div v-for="line in lines" :key="line.id" class="line">
      <div class="line-name">
        <label class="sr-only" :for="`profile-platform-${line.id}`">Platform</label>
        <select :id="`profile-platform-${line.id}`" v-model="line.platform">
          <option value="" disabled>Choose a platform…</option>
          <optgroup v-for="g in groups" :key="g.key" :label="g.label">
            <option v-for="p in g.items" :key="p.key" :value="p.key">
              {{ p.key === 'custom' ? 'Custom…' : p.name }}
            </option>
          </optgroup>
        </select>
      </div>
      <p v-if="!line.platform" class="hint pick">Pick a platform from the list.</p>
      <div v-else-if="line.platform === 'custom'" class="custom">
        <label class="sr-only" :for="`profile-label-${line.id}`">Link name</label>
        <input
          :id="`profile-label-${line.id}`"
          v-model="line.label"
          type="text"
          maxlength="40"
          placeholder="Link name"
        />
        <label class="sr-only" :for="`profile-url-${line.id}`">Link URL</label>
        <input
          :id="`profile-url-${line.id}`"
          v-model="line.value"
          type="text"
          inputmode="url"
          placeholder="https://…"
          autocapitalize="off"
          spellcheck="false"
        />
      </div>
      <div v-else class="affix">
        <label class="sr-only" :for="`profile-line-${line.id}`">{{
          byKey.get(line.platform)?.name
        }}</label>
        <span v-if="byKey.get(line.platform)?.prefix" class="fix">{{
          byKey.get(line.platform)?.prefix
        }}</span>
        <input
          :id="`profile-line-${line.id}`"
          v-model="line.value"
          type="text"
          :placeholder="byKey.get(line.platform)?.hint"
          autocapitalize="off"
          spellcheck="false"
        />
        <span v-if="byKey.get(line.platform)?.suffix" class="fix after">{{
          byKey.get(line.platform)?.suffix
        }}</span>
      </div>
      <button
        type="button"
        class="remove"
        :aria-label="`Remove ${lineName(line)}`"
        @click="removeLine(line.id)"
      >
        <BoardIcon name="close" :size="14" />
      </button>
    </div>

    <div class="add-row">
      <button type="button" class="add" @click="addLine">+ Add link</button>
      <span class="hint">More platforms, or a custom link.</span>
    </div>
  </div>
</template>

<style scoped>
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

.hint {
  margin: 0;
  font-size: var(--font-size-sm);
  color: #8e8ea4;
}

input[type='text'],
select {
  box-sizing: border-box;
  min-height: 44px;
  padding: 0 12px;
  background: #12122a;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  color: #eee;
  font: 15px var(--font-ui);
}

.edit-links {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.line {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
}

.line-name {
  flex: 0 0 180px;
  min-width: 0;
  font-size: var(--font-size-sm);
  color: #ddd;
}

.line-name select {
  width: 100%;
}

.affix {
  flex: 1 1 280px;
  min-width: 0;
  display: flex;
  min-height: 44px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  overflow: hidden;
  background: #12122a;
}

.affix input {
  flex: 1 1 auto;
  min-width: 0;
  border: 0;
  border-radius: 0;
  background: transparent;
}

.fix {
  display: flex;
  align-items: center;
  padding: 0 10px;
  background: #1a1a2e;
  border-right: 1px solid #34344c;
  color: #8e8ea4;
  font: 13px var(--font-family);
  white-space: nowrap;
}

.fix.after {
  border-right: 0;
  border-left: 1px solid #34344c;
}

.custom {
  flex: 1 1 280px;
  min-width: 0;
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.custom input:first-of-type {
  flex: 1 1 120px;
  min-width: 0;
}

.custom input:last-of-type {
  flex: 2 1 180px;
  min-width: 0;
}

.pick {
  flex: 1 1 280px;
}

.line-end,
.remove {
  flex: 0 0 44px;
  height: 44px;
}

.remove {
  border-radius: var(--radius-lg);
  background: transparent;
  border: 1px solid #34344c;
  color: #b0b0c4;
  cursor: pointer;
  display: flex;
  align-items: center;
  justify-content: center;
}

.remove:hover {
  color: #fff;
  border-color: #4a4a60;
}

.divider {
  width: 100%;
  border: 0;
  border-top: 1px solid #2a2a42;
  margin: 4px 0;
}

.add-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
  padding-top: 4px;
}

.add {
  min-height: 44px;
  padding: 0 18px;
  border-radius: var(--radius-lg);
  background: transparent;
  border: 1px dashed #8f8536;
  color: var(--color-primary);
  font: 700 14px var(--font-family);
  letter-spacing: 0.05em;
  text-transform: uppercase;
  cursor: pointer;
}

@media (max-width: 600px) {
  .line-name {
    flex-basis: 100%;
  }
}
</style>
