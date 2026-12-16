<script setup lang="ts">
// Flow screens welcome-you, welcome-about and welcome-links (flow rev 108): the
// one-time form after Set Your Password, with all fields of Edit profile. Only
// the email is required (marked *). Finishing or Skip the rest ends it for good;
// until then the router keeps the user here.
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import BoardIcon from '../components/BoardIcon.vue';
import ImageCropDialog from '../components/ImageCropDialog.vue';
import ProfileLinksEditor from '../components/ProfileLinksEditor.vue';
import { profileApi, type Profile, type ProfilePlatform } from '../api';
import { recoveryApi, type RecoveryStatus } from '../api/recovery';
import { useMissingFields } from '../composables/useMissingFields';
import { useAuthStore } from '../stores/auth';

const MAX_ABOUT = 500;
const STEPS = ['You', 'About', 'Links'];
// Like the server's check: one @, a dot in the domain, no spaces.
const EMAIL = /^[^\s@]+@[^\s@.][^\s@]*\.[^\s@]*[^\s@.]$/;

const router = useRouter();
const auth = useAuthStore();

const step = ref(1);
const profile = ref<Profile | null>(null);
const platforms = ref<ProfilePlatform[]>([]);
const status = ref<RecoveryStatus | null>(null);
const error = ref('');
const saving = ref(false);

const name = ref('');
const aka = ref('');
const tagline = ref('');
const about = ref('');
const tagsText = ref('');
const crew = ref('');
const city = ref('');
const email = ref('');
/** The address the last confirm link went to, so Back and Continue send no second one. */
let sentTo = '';
const photo = ref<File | null>(null);
const photoPreview = ref<string | null>(null);
const fileInput = ref<HTMLInputElement | null>(null);
const cropDialog = ref<InstanceType<typeof ImageCropDialog> | null>(null);
const linksEditor = ref<InstanceType<typeof ProfileLinksEditor> | null>(null);

const page = ref<HTMLElement | null>(null);
const missing = useMissingFields(page);

/** Without email sending on the server the field is left out and nothing is required. */
const askEmail = computed(() => !!status.value?.enabled && !!status.value.eligible);
const emailValid = computed(() => EMAIL.test(email.value.trim()));
const canContinue = computed(() => !askEmail.value || emailValid.value);
const emailError = computed(() => missing.marked.value && askEmail.value && !emailValid.value);

onMounted(async () => {
  try {
    const [own, recovery] = await Promise.all([
      profileApi.own(),
      recoveryApi.status().catch(() => null),
    ]);
    profile.value = own.profile;
    platforms.value = own.platforms;
    status.value = recovery;
    const p = own.profile;
    name.value = p.display_name ?? '';
    aka.value = p.aka ?? '';
    tagline.value = p.tagline ?? '';
    about.value = p.about ?? '';
    tagsText.value = p.tags.join(', ');
    crew.value = p.crew ?? '';
    city.value = p.city ?? '';
    email.value = recovery?.email ?? '';
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  }
});

function setPhoto(file: File | null) {
  if (photoPreview.value) URL.revokeObjectURL(photoPreview.value);
  photo.value = file;
  photoPreview.value = file ? URL.createObjectURL(file) : null;
}
onBeforeUnmount(() => setPhoto(null));

async function onFile(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  const picked = file && (await cropDialog.value?.crop(file));
  if (picked) setPhoto(picked);
}

const photoShown = computed(() => {
  if (photoPreview.value) return { src: photoPreview.value, srcset: undefined };
  const p = profile.value;
  return p?.photo_url || p?.photo_srcset
    ? { src: p.photo_url ?? undefined, srcset: p.photo_srcset ?? undefined }
    : null;
});

async function run(action: () => Promise<void>) {
  if (saving.value) return;
  saving.value = true;
  error.value = '';
  try {
    await action();
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    saving.value = false;
  }
}

/** Every profile field and the links, as typed so far. */
async function saveProfile() {
  const links = linksEditor.value?.payload();
  if (!links) throw new Error('Please try again.');
  profile.value = await profileApi.save({
    display_name: name.value,
    aka: aka.value,
    tagline: tagline.value,
    about: about.value,
    tags: tagsText.value
      .split(',')
      .map((t) => t.trim())
      .filter(Boolean),
    crew: crew.value,
    city: city.value,
    links,
  });
}

async function saveYou() {
  if (!canContinue.value) return missing.mark();
  await run(async () => {
    const address = email.value.trim().toLowerCase();
    // The email first: a taken address keeps the user on this step.
    if (askEmail.value && address !== (status.value?.email ?? '') && address !== sentTo) {
      await recoveryApi.welcomeEmail(address);
      sentTo = address;
    }
    if (photo.value) {
      const saved = await profileApi.uploadPhoto(photo.value);
      setPhoto(null);
      profile.value = saved;
      if (auth.user) auth.user.photo_srcset = saved.photo_srcset;
    }
    await saveProfile();
    step.value = 2;
  });
}

const next = () =>
  run(async () => {
    await saveProfile();
    step.value = 3;
  });

/** Save and finish, and Skip the rest: save what is typed, then end the form for good. */
const finish = () =>
  run(async () => {
    await saveProfile();
    await recoveryApi.welcomeDone();
    auth.markWelcomeDone();
    await router.push('/dashboard');
  });
</script>

<template>
  <div ref="page" class="welcome-page">
    <header class="head">
      <img src="/assets/brand/moafunk.png" alt="Moafunk" class="logo" />
      <h1 class="title">Welcome, {{ auth.user?.username }}</h1>
      <p class="intro">Three quick steps for your profile. Only your email is required.</p>
      <div class="progress">
        <span
          v-for="(label, i) in STEPS"
          :key="label"
          class="part"
          :class="{ done: i + 1 <= step, current: i + 1 === step }"
          :aria-current="i + 1 === step ? 'step' : undefined"
          >{{ i + 1 }} {{ label }}</span
        >
      </div>
    </header>

    <p v-if="error" class="field-error" role="alert">{{ error }}</p>

    <template v-if="profile">
      <section v-show="step === 1" class="board-card">
        <div class="board-card-head">
          <h2 class="board-card-title">Photo, name and email</h2>
          <span v-if="askEmail" class="legend"><span class="mark">*</span> Required</span>
        </div>
        <div class="board-card-body">
          <div class="photo-row">
            <img
              v-if="photoShown"
              class="photo"
              :src="photoShown.src"
              :srcset="photoShown.srcset"
              sizes="96px"
              alt="Your photo"
            />
            <div v-else class="photo placeholder" role="img" aria-label="No photo yet"></div>
            <div class="photo-actions">
              <BaseButton variant="secondary" @click="fileInput?.click()"
                ><BoardIcon name="upload" :size="16" />Upload photo</BaseButton
              >
              <p class="hint">JPG or PNG. A square photo works best.</p>
            </div>
            <input
              ref="fileInput"
              type="file"
              accept="image/jpeg,image/png"
              hidden
              @change="onFile"
            />
            <ImageCropDialog ref="cropDialog" title="Crop photo" />
          </div>

          <label class="field">
            <span class="field-label label">Name</span>
            <input
              v-model="name"
              type="text"
              maxlength="60"
              :placeholder="auth.user?.username"
              autocomplete="name"
            />
          </label>
          <p class="hint">Empty = your username.</p>

          <label class="field">
            <span class="field-label label">Also known as</span>
            <input v-model="aka" type="text" maxlength="80" placeholder="Other names you play as" />
          </label>

          <template v-if="askEmail">
            <label class="field" :class="{ 'has-error': emailError }">
              <span class="field-label"
                ><span class="label">Email</span>
                <span class="mark" aria-hidden="true">*</span></span
              >
              <input
                v-model="email"
                type="email"
                maxlength="254"
                autocomplete="email"
                aria-required="true"
                :aria-invalid="emailError"
                aria-describedby="welcome-email-hint"
              />
            </label>
            <p v-if="emailError" class="field-error" role="alert">Add your email to continue.</p>
            <p id="welcome-email-hint" class="hint">
              We only use it to send you a new password if you forget yours. We send a link to
              confirm it; you can go on right away.
            </p>
          </template>

          <p class="notice tip">You can change all of this later on your Profile page.</p>
          <div class="actions">
            <BaseButton :aria-disabled="!canContinue" :loading="saving" @click="saveYou"
              >Continue</BaseButton
            >
          </div>
        </div>
      </section>

      <section v-show="step === 2" class="board-card">
        <div class="board-card-head">
          <h2 class="board-card-title">About you</h2>
        </div>
        <div class="board-card-body">
          <label class="field">
            <span class="field-label label">Tagline</span>
            <input
              v-model="tagline"
              type="text"
              maxlength="80"
              placeholder="One line about your sound"
            />
          </label>
          <div class="field">
            <div class="field-top">
              <label class="field-label" for="welcome-about">About me</label>
              <span class="count">{{ about.length }} / {{ MAX_ABOUT }}</span>
            </div>
            <textarea
              id="welcome-about"
              v-model="about"
              rows="4"
              :maxlength="MAX_ABOUT"
              placeholder="Who you are, what you play, what your show is about."
            ></textarea>
          </div>
          <div class="field">
            <label class="field-label" for="welcome-tags">Sounds like</label>
            <input
              id="welcome-tags"
              v-model="tagsText"
              type="text"
              placeholder="Soul, Disco, House"
              aria-describedby="welcome-tags-hint"
            />
            <p id="welcome-tags-hint" class="hint">Separate with commas.</p>
          </div>
          <div class="pair">
            <label class="field">
              <span class="field-label label">Crew</span>
              <input v-model="crew" type="text" maxlength="80" placeholder="Label or collective" />
            </label>
            <label class="field">
              <span class="field-label label">City</span>
              <input v-model="city" type="text" maxlength="60" autocomplete="address-level2" />
            </label>
          </div>
          <p class="notice tip">You can change all of this later on your Profile page.</p>
          <div class="actions">
            <BaseButton :loading="saving" @click="next">Continue</BaseButton>
            <BaseButton variant="secondary" :disabled="saving" @click="step = 1">Back</BaseButton>
            <BaseButton variant="ghost" :disabled="saving" @click="finish"
              >Skip the rest</BaseButton
            >
          </div>
        </div>
      </section>

      <section v-show="step === 3" class="board-card">
        <div class="board-card-head">
          <h2 class="board-card-title">Social media</h2>
        </div>
        <div class="board-card-body">
          <ProfileLinksEditor ref="linksEditor" :platforms="platforms" :links="profile.links" />
          <p class="notice tip">You can change all of this later on your Profile page.</p>
          <div class="actions">
            <BaseButton :loading="saving" @click="finish">Save and finish</BaseButton>
            <BaseButton variant="secondary" :disabled="saving" @click="step = 2">Back</BaseButton>
            <BaseButton variant="ghost" :disabled="saving" @click="finish"
              >Skip the rest</BaseButton
            >
          </div>
        </div>
      </section>
    </template>
  </div>
</template>

<style scoped>
.welcome-page {
  max-width: var(--page-narrow);
  margin: 0 auto;
  padding-top: var(--spacing-lg);
}

.head {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--spacing-sm);
  margin-bottom: var(--spacing-lg);
  text-align: center;
}

.logo {
  height: 60px;
}

.title {
  margin: 0;
  font-size: var(--font-size-2xl);
  color: var(--color-primary);
}

.intro {
  margin: 0;
  color: #b0b0c4;
}

/* Done and current parts are yellow; the current label too (flow rev 104). */
.progress {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 6px;
  width: 100%;
  max-width: 360px;
  margin-top: var(--spacing-sm);
}

.part {
  padding-top: 8px;
  border-top: 4px solid #34344c;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #8e8ea4;
}

.part.done {
  border-top-color: var(--color-primary);
}

.part.current {
  color: var(--color-primary);
}

.hint {
  margin: 0;
  font-size: var(--font-size-sm);
  color: #8e8ea4;
}

.photo-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--spacing-md);
}

.photo {
  width: 96px;
  height: 96px;
  border-radius: var(--radius-lg);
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
  flex-direction: column;
  align-items: flex-start;
  gap: var(--spacing-sm);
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

/* The required marker, and its legend in the card head. */
.mark {
  color: var(--color-primary);
  font-size: 13px;
}

.legend {
  font-size: var(--font-size-sm);
  color: #b0b0c4;
}

.pair {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: var(--spacing-md) 12px;
}

.count {
  font: 12px var(--font-family);
  color: #8e8ea4;
}

input[type='text'],
input[type='email'],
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

.has-error input {
  border-color: var(--color-error);
}

.field-error {
  margin: 0;
  color: var(--color-error);
  font-size: var(--font-size-sm);
}

/* Pink: a tip, not a warning, as on New Show. */
.tip {
  margin: 0;
  padding: var(--spacing-sm) var(--spacing-md);
  border: 1px solid rgb(244 114 182 / 45%);
  border-left-width: 4px;
  border-radius: var(--radius-md);
  background: rgb(244 114 182 / 10%);
  color: #f472b6;
  font-size: var(--font-size-sm);
}

.actions {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
}
</style>
