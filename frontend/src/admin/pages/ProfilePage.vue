<script setup lang="ts">
// Flow screens `profile`, `profile-edit` and `profile-view` (#1117, flow rev 40):
// the own profile with Edit profile, and another host's profile read-only.
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import BoardIcon from '../components/BoardIcon.vue';
import ImageCropDialog from '../components/ImageCropDialog.vue';
import ProfileLinksEditor from '../components/ProfileLinksEditor.vue';
import { profileApi, type Profile, type ProfilePlatform } from '../api';
import { recoveryApi, type RecoveryStatus } from '../api/recovery';
import { useAuthStore } from '../stores/auth';
import { useFlash } from '../composables/useFlash';

const MAX_ABOUT = 500;
const SHORT: Record<string, string> = {
  instagram: 'IG',
  soundcloud: 'SC',
  mixcloud: 'MC',
  bandcamp: 'BC',
  ra: 'RA',
  spotify: 'SP',
  applemusic: 'AM',
  beatport: 'BP',
  discogs: 'DG',
  youtube: 'YT',
  tiktok: 'TT',
  facebook: 'FB',
  x: 'X',
  threads: 'TH',
  bluesky: 'BS',
  mastodon: 'MA',
  twitch: 'TW',
  linktree: 'LT',
  website: 'WWW',
};

const route = useRoute();
const router = useRouter();
const auth = useAuthStore();
const flash = useFlash();

/** Another host's profile: read-only, opened from a host name. */
const viewing = computed(() => (route.params.username as string | undefined) ?? null);
const profile = ref<Profile | null>(null);
const platforms = ref<ProfilePlatform[]>([]);
const loaded = ref(false);
const error = ref('');
const editing = ref(false);
const saving = ref(false);

const name = ref('');
const about = ref('');
const linksEditor = ref<InstanceType<typeof ProfileLinksEditor> | null>(null);
/** Email for a new password (flow rev 104): only hosts and admins, only with mail. */
const emailStatus = ref<RecoveryStatus | null>(null);
const showEmail = computed(
  () => !viewing.value && !!emailStatus.value?.eligible && emailStatus.value.enabled
);
const email = ref('');
const currentPassword = ref('');
const emailChanged = computed(
  () => email.value.trim().toLowerCase() !== (emailStatus.value?.email ?? '')
);
/** A new photo, or 'remove'; applied on Save. */
const photoChange = ref<File | 'remove' | null>(null);
const photoPreview = ref<string | null>(null);
const fileInput = ref<HTMLInputElement | null>(null);
const cropDialog = ref<InstanceType<typeof ImageCropDialog> | null>(null);

async function load() {
  loaded.value = false;
  error.value = '';
  editing.value = false;
  try {
    if (viewing.value) {
      if (viewing.value === auth.user?.username) {
        await router.replace('/profile');
        return;
      }
      profile.value = await profileApi.of(viewing.value);
      if (!profile.value) error.value = `No profile for “${viewing.value}”.`;
    } else {
      const [own, status] = await Promise.all([
        profileApi.own(),
        recoveryApi.status().catch(() => null),
      ]);
      profile.value = own.profile;
      platforms.value = own.platforms;
      emailStatus.value = status;
    }
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    loaded.value = true;
  }
}
watch(viewing, load, { immediate: true });

function startEdit() {
  const p = profile.value;
  if (!p) return;
  name.value = p.display_name ?? '';
  about.value = p.about ?? '';
  email.value = emailStatus.value?.email ?? '';
  currentPassword.value = '';
  setPhoto(null);
  error.value = '';
  editing.value = true;
}

function setPhoto(change: File | 'remove' | null) {
  if (photoPreview.value) URL.revokeObjectURL(photoPreview.value);
  photoChange.value = change;
  photoPreview.value = change instanceof File ? URL.createObjectURL(change) : null;
}
onBeforeUnmount(() => setPhoto(null));

async function onFile(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  // A photo that is not square opens "Crop photo" first; Cancel keeps the old one.
  const picked = file && (await cropDialog.value?.crop(file));
  if (picked) setPhoto(picked);
}

/** What the photo box shows: the pending change while editing, else the saved photo. */
const photo = computed(() => {
  if (editing.value && photoChange.value === 'remove') return null;
  if (editing.value && photoPreview.value) return { src: photoPreview.value, srcset: undefined };
  const p = profile.value;
  return p?.photo_url || p?.photo_srcset
    ? { src: p.photo_url ?? undefined, srcset: p.photo_srcset ?? undefined }
    : null;
});

async function save() {
  saving.value = true;
  error.value = '';
  try {
    const links = linksEditor.value?.payload();
    if (!links) throw new Error('Please try again.');
    // The email first: a wrong password then changes nothing.
    const newEmail = showEmail.value && emailChanged.value && email.value.trim();
    if (newEmail) {
      await recoveryApi.enroll(newEmail, currentPassword.value);
      currentPassword.value = '';
      flash.success(
        `We sent a link to ${newEmail}. Open it to confirm the email. Until then the old email stays.`
      );
    }
    let saved: Profile | null = null;
    if (photoChange.value instanceof File) saved = await profileApi.uploadPhoto(photoChange.value);
    else if (photoChange.value === 'remove') saved = await profileApi.removePhoto();
    setPhoto(null);
    if (saved && auth.user) auth.user.photo_srcset = saved.photo_srcset;
    profile.value = await profileApi.save({
      display_name: name.value,
      about: about.value,
      links,
    });
    editing.value = false;
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    saving.value = false;
  }
}

function cancel() {
  setPhoto(null);
  error.value = '';
  editing.value = false;
}

const roleLabel = computed(() => (profile.value?.role === 'host' ? 'Host' : 'Admin'));
</script>

<template>
  <div class="profile-page host-page">
    <button v-if="viewing" type="button" class="back-link" @click="router.back()">
      <BoardIcon name="back" :size="16" />Back
    </button>
    <div class="page-head">
      <h1 class="page-title">{{ editing ? 'Edit profile' : 'Profile' }}</h1>
      <BaseButton
        v-if="!viewing && !editing && profile"
        data-tour="edit-profile"
        variant="secondary"
        @click="startEdit"
        ><BoardIcon name="pencil" :size="16" />Edit profile</BaseButton
      >
    </div>
    <p v-if="editing" class="hint">Empty fields stay hidden on your profile.</p>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>

    <template v-if="profile">
      <section data-tour="about-you" class="board-card">
        <div class="board-card-head">
          <h2 class="board-card-title">About you</h2>
        </div>
        <div class="board-card-body about">
          <div class="photo-col">
            <img
              v-if="photo"
              class="photo"
              :src="photo.src"
              :srcset="photo.srcset"
              sizes="128px"
              :alt="`Photo of ${profile.name}`"
            />
            <div v-else class="photo placeholder" role="img" aria-label="No photo yet"></div>
            <template v-if="editing">
              <div class="photo-actions">
                <BaseButton variant="secondary" @click="fileInput?.click()"
                  ><BoardIcon name="upload" :size="16" />Upload photo</BaseButton
                >
                <BaseButton
                  variant="ghost"
                  :disabled="!photo && photoChange !== 'remove'"
                  @click="setPhoto(profile.photo_srcset ? 'remove' : null)"
                  >Remove</BaseButton
                >
              </div>
              <p class="hint">JPG or PNG. A square photo works best.</p>
              <input
                ref="fileInput"
                type="file"
                accept="image/jpeg,image/png"
                hidden
                @change="onFile"
              />
              <ImageCropDialog ref="cropDialog" title="Crop photo" />
            </template>
          </div>

          <div v-if="!editing" class="facts">
            <p class="name">{{ profile.name }}</p>
            <div class="meta">
              <span class="pill">{{ roleLabel }}</span>
              <router-link
                v-for="s in profile.shows"
                :key="s.slug"
                :to="`/shows/${s.slug}`"
                class="show-link"
                ><span class="k">Show:</span><span>{{ s.name }}</span></router-link
              >
            </div>
            <template v-if="profile.about">
              <h3 class="sub">About me</h3>
              <p class="about-text">{{ profile.about }}</p>
            </template>
          </div>

          <div v-else class="fields">
            <label class="field">
              <span class="field-label">Name</span>
              <input
                v-model="name"
                type="text"
                maxlength="60"
                :placeholder="profile.username"
                autocomplete="name"
              />
            </label>
            <div class="field">
              <div class="field-top">
                <label class="field-label" for="profile-about">About me</label>
                <span class="count">{{ about.length }} / {{ MAX_ABOUT }}</span>
              </div>
              <textarea
                id="profile-about"
                v-model="about"
                rows="4"
                :maxlength="MAX_ABOUT"
                placeholder="Who you are, what you play, what your show is about."
              ></textarea>
            </div>
          </div>
        </div>
      </section>

      <section data-tour="social-media" class="board-card">
        <div class="board-card-head">
          <h2 class="board-card-title">Social media</h2>
        </div>
        <div v-if="!editing" class="board-card-body links-body">
          <ul v-if="profile.links.length" class="links">
            <li v-for="(l, i) in profile.links" :key="i">
              <a :href="l.url" target="_blank" rel="noopener noreferrer" class="link"
                ><span
                  class="tile"
                  :data-short="SHORT[l.platform] ?? 'URL'"
                  aria-hidden="true"
                ></span
                ><span class="link-name">{{ l.name }}</span
                ><span class="link-text">{{ l.text }}</span
                ><BoardIcon name="next" :size="16" class="link-go"
              /></a>
            </li>
          </ul>
          <p v-else class="empty">
            {{ viewing ? 'No links yet.' : 'No links yet. Add them with Edit profile.' }}
          </p>
        </div>

        <div v-else class="board-card-body">
          <ProfileLinksEditor ref="linksEditor" :platforms="platforms" :links="profile.links" />
        </div>
      </section>

      <section v-if="editing && showEmail" data-tour="email" class="board-card">
        <div class="board-card-head">
          <h2 class="board-card-title">Email</h2>
        </div>
        <div class="board-card-body email-body">
          <p class="hint">
            Only you see it. We use it to send you a new password if you forget yours.
          </p>
          <span v-if="emailStatus?.email" class="pill">Confirmed</span>
          <span v-else class="pill warn">No email yet</span>
          <label class="field">
            <span class="field-label label">Email</span>
            <input v-model="email" type="email" maxlength="254" autocomplete="email" />
          </label>
          <label v-if="emailChanged && email.trim()" class="field">
            <span class="field-label label">Current password</span>
            <input v-model="currentPassword" type="password" autocomplete="current-password" />
          </label>
        </div>
      </section>

      <div v-if="editing" class="actions">
        <BaseButton :loading="saving" @click="save">Save</BaseButton>
        <BaseButton variant="secondary" :disabled="saving" @click="cancel">Cancel</BaseButton>
      </div>
    </template>
    <p v-else-if="loaded && !error" class="empty">No profile.</p>
  </div>
</template>

<style scoped>
.profile-page {
  max-width: var(--page-narrow);
  margin: 0 auto;
}

.hint {
  margin: 0;
  font-size: var(--font-size-sm);
  color: #8e8ea4;
}

.page-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--spacing-md);
}

/* .board-card-body stacks its children; the photo sits left of the text. */
.about {
  display: flex;
  flex-direction: row;
  flex-wrap: wrap;
  gap: var(--spacing-lg);
  align-items: flex-start;
}

.photo-col {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-sm);
  align-items: flex-start;
}

.photo {
  width: 128px;
  height: 128px;
  border-radius: 50%;
  object-fit: cover;
  background: #26263e;
  flex: none;
}

.photo.placeholder {
  background:
    radial-gradient(circle at 50% 40%, #4a4a62 0 17%, transparent 18%),
    radial-gradient(ellipse at 50% 100%, #4a4a62 0 40%, transparent 41%), #26263e;
}

.photo-actions {
  display: flex;
  flex-wrap: wrap;
  gap: var(--spacing-sm);
}

.facts,
.fields {
  flex: 1 1 320px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.name {
  margin: 0;
  font: 700 26px var(--font-family);
  color: #fff;
}

.meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--spacing-sm);
}

.pill {
  font: 700 11px var(--font-family);
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: #000;
  background: var(--color-primary);
  border-radius: var(--radius-sm);
  padding: 3px 7px;
}

.show-link {
  display: inline-flex;
  gap: 4px;
  color: #b0b0c4;
  font-size: var(--font-size-sm);
}

.show-link:hover {
  color: #fff;
}

.sub {
  margin: 12px 0 0;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #8e8ea4;
}

.about-text {
  margin: 0;
  font-size: var(--font-size-md);
  line-height: 1.6;
  color: #ddd;
  white-space: pre-line;
  overflow-wrap: anywhere;
}

.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.field-top {
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  gap: var(--spacing-md);
}

.field-label {
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #b0b0c4;
}

.count {
  font: 12px var(--font-family);
  color: #8e8ea4;
}

input[type='text'],
input[type='email'],
input[type='password'],
textarea {
  box-sizing: border-box;
  min-height: 44px;
  padding: 0 12px;
  background: #12122a;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  color: #eee;
  font: 15px var(--font-ui);
}

textarea {
  padding: 10px 12px;
  line-height: 1.5;
  resize: vertical;
}

.email-body {
  align-items: flex-start;
}

.email-body .field {
  align-self: stretch;
}

.pill.warn {
  color: #000;
  background: var(--color-warning);
}

.links-body {
  padding: 0;
}

.links {
  list-style: none;
  margin: 0;
  padding: 0;
}

.link {
  display: grid;
  grid-template-columns: 40px minmax(0, 1fr) auto;
  grid-template-areas:
    'tile name go'
    'tile text go';
  column-gap: 14px;
  align-items: center;
  padding: 12px var(--spacing-md);
  min-height: 44px;
  border-bottom: 1px solid #1f1f36;
  text-decoration: none;
}

.tile {
  grid-area: tile;
  width: 40px;
  height: 40px;
  border-radius: var(--radius-lg);
  display: flex;
  align-items: center;
  justify-content: center;
  background: #1a1a2e;
  border: 1px solid #34344c;
  color: var(--color-primary);
  font: 700 12px var(--font-family);
}

.tile::before {
  content: attr(data-short);
}

.link-name {
  grid-area: name;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #8e8ea4;
}

.link-text {
  grid-area: text;
  font-size: 15px;
  color: #fff;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.link-go {
  grid-area: go;
  color: #b0b0c4;
}

.link:hover .link-go,
.link:hover .link-text {
  color: var(--color-primary);
}

.empty {
  margin: 0;
  padding: var(--spacing-md);
  font-size: var(--font-size-sm);
  color: #8e8ea4;
}

.actions {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
}
</style>
