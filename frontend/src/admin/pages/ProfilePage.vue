<script setup lang="ts">
// Flow screens `profile`, `profile-edit` and `profile-view` (#1117, flow rev 103):
// the own profile with Edit profile, and another host's profile read-only.
// Side-column layout: photo, links and facts left; Next on air, About, Shows
// and Listen back right. Shows and episodes come from the Dashboard's lists.
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import BoardIcon from '../components/BoardIcon.vue';
import CalendarSubscribe from '../components/calendar/CalendarSubscribe.vue';
import ImageCropDialog from '../components/ImageCropDialog.vue';
import ProfileLinksEditor from '../components/ProfileLinksEditor.vue';
import ShowCover from '../components/dashboard/ShowCover.vue';
import { dayAndTime, episodeCount, hostsOf } from '../components/dashboard/dashboard';
import { episodeDay } from '../episodeRow';
import {
  profileApi,
  seriesApi,
  type PastEpisode,
  type Profile,
  type ProfilePlatform,
  type SeriesOverviewItem,
  type UpcomingEpisode,
} from '../api';
import { recoveryApi, type RecoveryStatus } from '../api/recovery';
import { useAuthStore } from '../stores/auth';
import { useFlash } from '../composables/useFlash';

const MAX_ABOUT = 500;
const LISTEN_BACK = 3;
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
const aka = ref('');
const tagline = ref('');
/** "Soul, Disco, House": the server splits it at the commas. */
const tagsText = ref('');
const crew = ref('');
const city = ref('');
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

/** The Dashboard's lists; the Shows, Next on air and Listen back blocks pick this profile's part. */
const overview = ref<SeriesOverviewItem[]>([]);
const upcoming = ref<UpcomingEpisode[]>([]);
const past = ref<PastEpisode[]>([]);

/** A list that fails to load only hides its blocks. */
async function loadShows(p: Profile) {
  if (!p.shows.length) return;
  const [o, u, pa] = await Promise.allSettled([
    seriesApi.overview(),
    seriesApi.upcoming(),
    seriesApi.past(),
  ]);
  if (profile.value?.username !== p.username) return;
  overview.value = o.status === 'fulfilled' ? o.value.series : [];
  upcoming.value = u.status === 'fulfilled' ? u.value.episodes : [];
  past.value = pa.status === 'fulfilled' ? pa.value.episodes : [];
}

async function load() {
  loaded.value = false;
  error.value = '';
  editing.value = false;
  overview.value = [];
  upcoming.value = [];
  past.value = [];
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
    if (profile.value) void loadShows(profile.value);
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
  aka.value = p.aka ?? '';
  tagline.value = p.tagline ?? '';
  tagsText.value = p.tags.join(', ');
  crew.value = p.crew ?? '';
  city.value = p.city ?? '';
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
      aka: aka.value,
      tagline: tagline.value,
      tags: tagsText.value
        .split(',')
        .map((t) => t.trim())
        .filter(Boolean),
      crew: crew.value,
      city: city.value,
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

/** "March 2025": the month the account was made. */
const since = computed(() => {
  const at = profile.value?.since;
  const date = at ? new Date(`${at.replace(' ', 'T')}Z`) : null;
  return date && !Number.isNaN(date.getTime())
    ? date.toLocaleDateString('en-GB', {
        month: 'long',
        year: 'numeric',
        timeZone: 'Europe/Berlin',
      })
    : '';
});

const slugs = computed(() => new Set(profile.value?.shows.map((s) => s.slug)));
const overviewOf = (slug: string) => overview.value.find((o) => o.slug === slug);
const othersOf = (item: SeriesOverviewItem) =>
  hostsOf(item).filter((n) => n !== profile.value?.username);

/** One card per Show; role and episodes only once the Dashboard list has it. */
const shows = computed(() =>
  (profile.value?.shows ?? []).map((s) => {
    const item = overviewOf(s.slug);
    if (!item)
      return { ...s, cover_url: null, cover_srcset: null, role: '', count: '', soon: false };
    const others = othersOf(item);
    const role = item.host_username === profile.value?.username ? 'Owner' : 'Co-host';
    return {
      ...s,
      cover_url: item.cover_url,
      cover_srcset: item.cover_srcset ?? null,
      role: others.length ? `${role} · with ${others.join(', ')}` : role,
      count: item.finished_episodes ? episodeCount(item.finished_episodes) : 'Coming soon',
      soon: !item.finished_episodes,
    };
  })
);

/** Everyone who hosts one of the Shows with them. */
const hostsWith = computed(() => [
  ...new Set(
    (profile.value?.shows ?? []).flatMap((s) => {
      const item = overviewOf(s.slug);
      return item ? othersOf(item) : [];
    })
  ),
]);

const next = computed(() => upcoming.value.find((e) => slugs.value.has(e.series_slug)) ?? null);
const nextIsFirst = computed(
  () => !!next.value && overviewOf(next.value.series_slug)?.finished_episodes === 0
);

/** The latest finished episodes with a SoundCloud track: a row opens the track. */
const listen = computed(() =>
  past.value.filter((e) => slugs.value.has(e.series_slug) && e.soundcloud_url).slice(0, LISTEN_BACK)
);

const hasAbout = computed(
  () => !!(profile.value?.tagline || profile.value?.about || profile.value?.tags.length)
);
</script>

<template>
  <div :class="['profile-page', 'host-page', { wide: profile && !editing }]">
    <button v-if="viewing" type="button" class="back-link" @click="router.back()">
      <BoardIcon name="back" :size="16" />Back
    </button>
    <div v-if="editing" class="page-head">
      <h1 class="page-title">Edit profile</h1>
    </div>
    <p v-if="editing" class="hint">Empty fields stay hidden on your profile.</p>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>

    <div v-if="profile && !editing" class="side-layout">
      <aside data-tour="about-you" class="side">
        <img
          v-if="photo"
          class="side-photo"
          :src="photo.src"
          :srcset="photo.srcset"
          sizes="(max-width: 700px) 200px, 320px"
          :alt="`Photo of ${profile.name}`"
        />
        <div v-else class="side-photo placeholder" role="img" aria-label="No photo yet"></div>
        <div class="who">
          <h1 class="name">{{ profile.name }}</h1>
          <p v-if="profile.aka" class="aka">aka {{ profile.aka }}</p>
          <p class="meta">
            <span class="pill">{{ roleLabel }}</span>
            <span v-if="profile.online" class="online"
              ><span class="dot" aria-hidden="true"></span>Online</span
            >
            <span v-if="profile.city">{{ profile.city }}</span>
          </p>
        </div>

        <section data-tour="social-media" class="side-block">
          <h2 class="side-title">Find {{ profile.name }}</h2>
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
        </section>

        <dl class="facts">
          <div v-if="profile.crew">
            <dt>Crew</dt>
            <dd>{{ profile.crew }}</dd>
          </div>
          <div v-if="since">
            <dt>Host since</dt>
            <dd>{{ since }}</dd>
          </div>
        </dl>

        <section v-if="hostsWith.length" class="side-block">
          <h2 class="side-title">Hosts with</h2>
          <ul class="hosts-with">
            <li v-for="host in hostsWith" :key="host">
              <router-link :to="`/profile/${host}`">{{ host }}</router-link>
            </li>
          </ul>
        </section>

        <!-- Own profile only (flow rev 112) -->
        <CalendarSubscribe v-if="!viewing" class="side-block" />
      </aside>

      <div class="main">
        <BaseButton
          v-if="!viewing"
          data-tour="edit-profile"
          variant="secondary"
          class="edit"
          @click="startEdit"
          ><BoardIcon name="pencil" :size="16" />Edit profile</BaseButton
        >

        <router-link v-if="next" :to="`/shows/${next.id}`" class="next-air"
          ><span class="air-tag">Next on air</span
          ><span class="air-when">{{ dayAndTime(next) }}</span
          ><span class="air-what"
            >{{ next.title }} · {{ next.show_name
            }}<template v-if="nextIsFirst"> · first episode</template></span
          ><BoardIcon name="next" :size="16" class="air-go"
        /></router-link>

        <section v-if="hasAbout" class="block">
          <h2 class="block-title">About</h2>
          <p v-if="profile.tagline" class="tagline">{{ profile.tagline }}</p>
          <p v-if="profile.about" class="about-text">{{ profile.about }}</p>
          <p v-if="profile.tags.length" class="tags">
            <span v-for="tag in profile.tags" :key="tag" class="tag">{{ tag }}</span>
          </p>
        </section>

        <section v-if="shows.length" data-tour="profile-shows" class="block">
          <h2 class="block-title">Shows</h2>
          <div class="show-grid">
            <router-link v-for="s in shows" :key="s.slug" :to="`/shows/${s.slug}`" class="show-card"
              ><ShowCover
                :url="s.cover_url"
                :srcset="s.cover_srcset"
                sizes="(max-width: 600px) 100vw, 280px"
              /><span class="show-name">{{ s.name }}</span
              ><span v-if="s.role" class="show-role">{{ s.role }}</span
              ><span v-if="s.count" :class="['show-count', { soon: s.soon }]">{{
                s.count
              }}</span></router-link
            >
          </div>
        </section>

        <section v-if="listen.length" class="block">
          <h2 class="block-title">Listen back</h2>
          <ul class="listen">
            <li v-for="e in listen" :key="e.id">
              <a
                :href="e.soundcloud_url ?? undefined"
                target="_blank"
                rel="noopener noreferrer"
                class="listen-row"
                ><span class="play" aria-hidden="true"
                  ><svg viewBox="0 0 16 16" width="14" height="14">
                    <path d="M4 2l10 6-10 6z" fill="currentColor" /></svg></span
                ><span class="listen-title">{{ e.title }}</span
                ><span class="listen-meta">{{ e.show_name }} · {{ episodeDay(e.date) }}</span></a
              >
            </li>
          </ul>
        </section>
      </div>
    </div>

    <template v-if="profile && editing">
      <section class="board-card">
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
          </div>

          <div class="fields">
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
            <label class="field">
              <span class="field-label">Also known as</span>
              <input
                v-model="aka"
                type="text"
                maxlength="80"
                placeholder="Other names you play as"
              />
            </label>
            <label class="field">
              <span class="field-label">Tagline</span>
              <input
                v-model="tagline"
                type="text"
                maxlength="80"
                placeholder="One line about your sound"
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
            <div class="field">
              <label class="field-label" for="profile-tags">Sounds like</label>
              <input
                id="profile-tags"
                v-model="tagsText"
                type="text"
                placeholder="Soul, Disco, House"
              />
              <p class="hint">Separate with commas.</p>
            </div>
            <label class="field">
              <span class="field-label">Crew</span>
              <input v-model="crew" type="text" maxlength="80" placeholder="Label or collective" />
            </label>
            <label class="field">
              <span class="field-label">City</span>
              <input v-model="city" type="text" maxlength="60" autocomplete="address-level2" />
            </label>
          </div>
        </div>
      </section>

      <section class="board-card">
        <div class="board-card-head">
          <h2 class="board-card-title">Social media</h2>
        </div>
        <div class="board-card-body">
          <ProfileLinksEditor ref="linksEditor" :platforms="platforms" :links="profile.links" />
        </div>
      </section>

      <section v-if="showEmail" data-tour="email" class="board-card">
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

      <div class="actions">
        <BaseButton :loading="saving" @click="save">Save</BaseButton>
        <BaseButton variant="secondary" :disabled="saving" @click="cancel">Cancel</BaseButton>
      </div>
    </template>
    <p v-else-if="loaded && !error && !profile" class="empty">No profile.</p>
  </div>
</template>

<style scoped>
.profile-page {
  max-width: var(--page-narrow);
  margin: 0 auto;
}

.profile-page.wide {
  max-width: var(--page-width);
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
  border-radius: var(--radius-lg);
  object-fit: cover;
  background: #26263e;
  flex: none;
}

.photo.placeholder,
.side-photo.placeholder {
  background:
    radial-gradient(circle at 50% 40%, #4a4a62 0 17%, transparent 18%),
    radial-gradient(ellipse at 50% 100%, #4a4a62 0 40%, transparent 41%), #26263e;
}

.photo-actions {
  display: flex;
  flex-wrap: wrap;
  gap: var(--spacing-sm);
}

.fields {
  flex: 1 1 320px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.side-layout {
  display: flex;
  flex-wrap: wrap;
  gap: 40px;
  align-items: flex-start;
}

.side {
  flex: 1 1 280px;
  max-width: 320px;
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.main {
  flex: 999 1 560px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 32px;
}

.side-photo {
  display: block;
  width: 100%;
  aspect-ratio: 1;
  border-radius: 12px;
  object-fit: cover;
  background: #26263e;
}

.who {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.name {
  margin: 0;
  font: 700 40px/1.05 var(--font-family);
  color: #fff;
  overflow-wrap: anywhere;
}

.aka {
  margin: 0;
  color: #b0b0c4;
}

.meta {
  margin: 4px 0 0;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--spacing-sm) 14px;
  font-size: var(--font-size-sm);
  color: #b0b0c4;
}

.online {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: #8ee6a8;
}

.dot {
  width: 9px;
  height: 9px;
  border-radius: 50%;
  background: var(--color-success);
}

.side-title {
  margin: 0 0 8px;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #8e8ea4;
}

.facts {
  margin: 0;
  padding-top: 14px;
  border-top: 1px solid #2a2a42;
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: 8px 16px;
  font-size: var(--font-size-sm);
}

.facts div {
  display: contents;
}

.facts dt {
  color: #8e8ea4;
}

.facts dd {
  margin: 0;
  color: #fff;
  overflow-wrap: anywhere;
}

.hosts-with {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.hosts-with a {
  display: inline-flex;
  align-items: center;
  min-height: 44px;
  box-sizing: border-box;
  padding: 0 16px;
  border: 1px solid #34344c;
  border-radius: 999px;
  color: #fff;
  text-decoration: none;
}

.hosts-with a:hover {
  border-color: var(--color-primary);
  color: var(--color-primary);
}

.edit {
  align-self: flex-end;
}

.next-air {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 16px;
  padding: 14px 18px;
  border: 1px solid var(--color-primary);
  border-radius: 10px;
  text-decoration: none;
}

.air-tag {
  padding: 4px 8px;
  border-radius: var(--radius-sm);
  background: var(--color-primary);
  color: #000;
  font: 700 12px var(--font-family);
  letter-spacing: 0.12em;
  text-transform: uppercase;
}

.air-when {
  font: 700 17px var(--font-family);
  color: #fff;
}

.air-what {
  color: #ddd;
}

.air-go {
  margin-left: auto;
  color: var(--color-primary);
}

.block {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.block-title {
  margin: 0;
  font: 700 14px var(--font-family);
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: #ddd;
}

.tagline {
  margin: 0;
  font: 700 24px/1.4 var(--font-family);
  color: #fff;
  overflow-wrap: anywhere;
}

.tags {
  margin: 0;
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.tag {
  padding: 6px 12px;
  border: 1px solid #34344c;
  border-radius: 999px;
  font-size: var(--font-size-sm);
  color: #ddd;
}

/* Always 3 per row, so one Show stays card-sized; 1 per row on phones. */
.show-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 20px;
}

.show-card {
  display: flex;
  flex-direction: column;
  padding-bottom: 14px;
  background: #0f0f23;
  border: 1px solid #2a2a42;
  border-radius: 12px;
  overflow: hidden;
  text-decoration: none;
}

.show-card:hover {
  border-color: #4a4a60;
}

.show-card :deep(.cover) {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  aspect-ratio: 1;
  border-radius: 0;
  background: #26263e;
  color: #8e8ea4;
}

.show-card :deep(.cover img) {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.show-name {
  padding: 12px 14px 0;
  font: 700 16px var(--font-family);
  color: #fff;
  overflow-wrap: anywhere;
}

.show-role {
  padding: 4px 14px 0;
  font-size: var(--font-size-sm);
  color: #b0b0c4;
}

.show-count {
  align-self: flex-start;
  margin: 10px 14px 0;
  padding: 3px 8px;
  border: 1px solid #4a4a60;
  border-radius: var(--radius-sm);
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #b0b0c4;
}

.show-count.soon {
  border-color: var(--color-waiting);
  color: var(--color-waiting-text);
}

.listen {
  list-style: none;
  margin: 0;
  padding: 0;
}

.listen-row {
  display: grid;
  grid-template-columns: 48px minmax(0, 1fr);
  grid-template-rows: auto auto;
  column-gap: 16px;
  align-items: center;
  padding: 12px 0;
  border-bottom: 1px solid #1f1f36;
  text-decoration: none;
}

.play {
  grid-row: 1 / 3;
  width: 48px;
  height: 48px;
  border-radius: 50%;
  border: 1px solid #4a4a60;
  color: var(--color-primary);
  display: flex;
  align-items: center;
  justify-content: center;
}

.listen-row:hover .play {
  background: var(--color-primary);
  border-color: var(--color-primary);
  color: #000;
}

.listen-title {
  color: #fff;
  overflow-wrap: anywhere;
}

.listen-meta {
  font-size: var(--font-size-sm);
  color: #b0b0c4;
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

.links {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.link {
  display: grid;
  grid-template-columns: 40px minmax(0, 1fr) auto;
  grid-template-areas:
    'tile name go'
    'tile text go';
  column-gap: 14px;
  align-items: center;
  padding: 8px 12px;
  min-height: 44px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #0f0f23;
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

@media (max-width: 700px) {
  .side {
    max-width: none;
  }
  /* A full-width square photo pushes the name below the fold on phones. */
  .side-photo {
    max-width: 200px;
  }
}

@media (max-width: 600px) {
  .show-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
