<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { useAuthStore } from '@admin/stores/auth';
import { useTourStore } from '@admin/stores/tour';
import { tourFor } from '@admin/tour/tours';
import NowPlaying from '@admin/components/NowPlaying.vue';

const route = useRoute();
const authStore = useAuthStore();
const tourStore = useTourStore();

const mobileMenuOpen = ref(false);

interface NavItem {
  label: string;
  path: string;
  roles?: string[];
  category: string;
}

// Admins see the host items plus Configuration.
const navItems: NavItem[] = [
  {
    label: 'Dashboard',
    path: '/dashboard',
    roles: ['admin', 'superadmin', 'host'],
    category: 'Station',
  },
  {
    label: 'Timetable',
    path: '/timetable',
    roles: ['admin', 'superadmin', 'host'],
    category: 'Station',
  },
  {
    label: 'Shows',
    path: '/shows',
    roles: ['admin', 'superadmin', 'host'],
    category: 'Shows',
  },
  {
    // Only where the server has playlists, see visibleNavItems.
    label: 'Playlists',
    path: '/playlists',
    roles: ['admin', 'superadmin', 'host'],
    category: 'Shows',
  },
  { label: 'Users', path: '/users', roles: ['admin', 'superadmin'], category: 'Configuration' },
  { label: 'Config', path: '/config', roles: ['admin', 'superadmin'], category: 'Configuration' },
  {
    label: 'Help tours',
    path: '/admin/tours',
    roles: ['admin', 'superadmin'],
    category: 'Configuration',
  },
  {
    label: 'Instagram',
    path: '/admin/instagram',
    roles: ['admin', 'superadmin'],
    category: 'Configuration',
  },
  {
    // Only where the server has playlists, like Playlists.
    label: 'Playlist settings',
    path: '/playlist-settings',
    roles: ['admin', 'superadmin'],
    category: 'Configuration',
  },
  {
    label: 'Track library',
    path: '/track-library',
    roles: ['admin', 'superadmin'],
    category: 'Configuration',
  },
];

// Preserve category order. A line goes between the groups (flow rev 130):
// Dashboard Timetable | Shows Playlists | Configuration.
const categoryOrder = ['Station', 'Shows', 'Configuration'];

// Categories whose items are rendered inline (always visible, side by side)
// instead of behind a hover dropdown (a section toggle on phones).
const flatCategories = ['Station', 'Shows'];

/** Hosts and admins have a profile (#1117); guests do not. */
const hasProfile = computed(() =>
  ['host', 'admin', 'superadmin'].includes(authStore.user?.role ?? '')
);

const visibleNavItems = computed(() =>
  navItems.filter(
    (item) =>
      (!item.roles || (authStore.user && item.roles.includes(authStore.user.role))) &&
      (!['/playlists', '/playlist-settings', '/track-library'].includes(item.path) ||
        authStore.user?.playlists)
  )
);

const groupedNavItems = computed(() => {
  const groups: Record<string, NavItem[]> = {};
  visibleNavItems.value.forEach((item) => {
    if (!groups[item.category]) {
      groups[item.category] = [];
    }
    groups[item.category].push(item);
  });
  // Return in defined order
  const ordered: Record<string, NavItem[]> = {};
  categoryOrder.forEach((cat) => {
    if (groups[cat]) ordered[cat] = groups[cat];
  });
  return ordered;
});

/** The "?" shows on pages with a help tour; its dot stays until the tour was opened once. */
const tourKey = computed(() => tourStore.keyFor(route.name));
const tour = computed(() => tourFor(tourKey.value, authStore.user?.role, tourStore.texts));
const tourSeen = computed(() => tourStore.isSeen(tourKey.value));

function toggleTour() {
  if (tourStore.step) tourStore.stop();
  else if (tour.value) tourStore.start(tourKey.value, tour.value);
}

function isActive(path: string): boolean {
  return route.path.startsWith(path);
}

/** A dropdown's label looks active while one of its pages is open. */
function isGroupActive(items: NavItem[]): boolean {
  return items.some((item) => isActive(item.path));
}

// Mobile: track which section is expanded (click to toggle)
const mobileExpandedSection = ref<string | null>(null);

function toggleMobileSection(category: string) {
  mobileExpandedSection.value = mobileExpandedSection.value === category ? null : category;
}

function toggleMobileMenu() {
  mobileMenuOpen.value = !mobileMenuOpen.value;
}

function closeMobileMenu() {
  mobileMenuOpen.value = false;
  mobileExpandedSection.value = null;
}

// Close mobile menu on route change
watch(
  () => route.path,
  () => {
    closeMobileMenu();
  }
);
</script>

<template>
  <nav class="nav-bar">
    <div class="nav-content">
      <router-link to="/dashboard" class="nav-brand">
        <img src="/assets/brand/moafunk.png" alt="Moafunk" class="logo" />
        <span class="brand-text">Admin</span>
      </router-link>

      <!-- Desktop nav links -->
      <div class="nav-links desktop-only">
        <template v-for="(items, category) in groupedNavItems" :key="category">
          <!-- Flat category: items always visible, side by side -->
          <div v-if="flatCategories.includes(category as string)" class="nav-group-flat">
            <router-link
              v-for="item in items"
              :key="item.path"
              :to="item.path"
              :class="['nav-link', { active: isActive(item.path) }]"
            >
              {{ item.label }}
            </router-link>
          </div>
          <!-- Collapsible category: label + hover dropdown -->
          <div v-else class="nav-group">
            <span :class="['nav-link', 'nav-category', { active: isGroupActive(items) }]">{{
              category
            }}</span>
            <div class="nav-group-items">
              <router-link
                v-for="item in items"
                :key="item.path"
                :to="item.path"
                :class="['nav-link', { active: isActive(item.path) }]"
              >
                {{ item.label }}
              </router-link>
            </div>
          </div>
          <span
            v-if="
              Object.keys(groupedNavItems).indexOf(category as string) <
              Object.keys(groupedNavItems).length - 1
            "
            class="nav-delimiter"
            >|</span
          >
        </template>
      </div>

      <div class="nav-end">
        <button
          v-if="tour"
          type="button"
          data-tour="help"
          :class="['help-button', { on: tourStore.step, fresh: !tourSeen }]"
          :aria-pressed="!!tourStore.step"
          aria-label="Help for this page"
          title="Help for this page"
          @click="toggleTour"
        >
          ?
        </button>

        <!-- Desktop user info -->
        <div class="nav-user desktop-only">
          <div class="user-dropdown">
            <span class="username"
              ><img
                v-if="authStore.user?.photo_srcset"
                class="nav-avatar"
                :srcset="authStore.user.photo_srcset"
                sizes="28px"
                alt=""
              /><span v-else class="nav-avatar placeholder" aria-hidden="true"></span
              >{{ authStore.user?.username }}</span
            >
            <div class="user-dropdown-menu">
              <router-link v-if="hasProfile" to="/profile" class="dropdown-link"
                >Profile</router-link
              >
              <router-link to="/change-password" class="dropdown-link">
                Change Password
              </router-link>
              <button class="dropdown-logout" @click="authStore.logout()">Logout</button>
            </div>
          </div>
        </div>

        <!-- Mobile hamburger button -->
        <button
          class="hamburger mobile-only"
          :class="{ open: mobileMenuOpen }"
          @click="toggleMobileMenu"
          aria-label="Toggle menu"
        >
          <span class="hamburger-line"></span>
          <span class="hamburger-line"></span>
          <span class="hamburger-line"></span>
        </button>
      </div>
    </div>

    <!-- Mobile menu overlay -->
    <div v-if="mobileMenuOpen" class="mobile-menu-overlay" @click="closeMobileMenu"></div>

    <!-- Mobile menu -->
    <div class="mobile-menu" :class="{ open: mobileMenuOpen }">
      <div class="mobile-menu-header">
        <button class="close-button" @click="closeMobileMenu" aria-label="Close menu">✕</button>
      </div>
      <div class="mobile-menu-links">
        <template v-for="(items, category, index) in groupedNavItems" :key="category">
          <hr v-if="index" class="mobile-nav-divider" />
          <!-- Flat category (Dashboard, Shows): no category toggle. -->
          <template v-if="flatCategories.includes(category as string)">
            <router-link
              v-for="item in items"
              :key="item.path"
              :to="item.path"
              :class="['mobile-nav-link', { active: isActive(item.path) }]"
              @click="closeMobileMenu"
            >
              {{ item.label }}
            </router-link>
          </template>
          <div v-else class="mobile-nav-group">
            <button
              :class="['mobile-nav-link', 'mobile-nav-category', { active: isGroupActive(items) }]"
              @click="toggleMobileSection(category as string)"
            >
              {{ category }}
              <span
                class="mobile-nav-chevron"
                :class="{ expanded: mobileExpandedSection === category }"
                >›</span
              >
            </button>
            <div class="mobile-nav-items" :class="{ expanded: mobileExpandedSection === category }">
              <router-link
                v-for="item in items"
                :key="item.path"
                :to="item.path"
                :class="['mobile-nav-link', { active: isActive(item.path) }]"
                @click="closeMobileMenu"
              >
                {{ item.label }}
              </router-link>
            </div>
          </div>
        </template>
      </div>
      <div class="mobile-menu-footer">
        <span class="mobile-username"
          ><img
            v-if="authStore.user?.photo_srcset"
            class="nav-avatar"
            :srcset="authStore.user.photo_srcset"
            sizes="28px"
            alt=""
          /><span v-else class="nav-avatar placeholder" aria-hidden="true"></span
          >{{ authStore.user?.username }}</span
        >
        <router-link
          v-if="hasProfile"
          to="/profile"
          class="mobile-change-password"
          @click="closeMobileMenu"
        >
          Profile
        </router-link>
        <router-link to="/change-password" class="mobile-change-password" @click="closeMobileMenu">
          Change Password
        </router-link>
        <button class="logout-button" @click="authStore.logout()">Logout</button>
      </div>
    </div>
  </nav>
  <!-- Hosts and admins: what plays now, a bar at the bottom (flow screen now-playing). -->
  <NowPlaying v-if="hasProfile" />
</template>

<style scoped>
.nav-bar {
  background-color: var(--color-surface);
  border-bottom: 3px solid var(--color-primary);
  position: sticky;
  top: 0;
  z-index: var(--z-dropdown);
}

.nav-content {
  display: flex;
  align-items: center;
  justify-content: space-between;
  max-width: var(--page-lane);
  margin: 0 auto;
  padding: var(--spacing-sm) var(--spacing-lg);
}

.nav-brand {
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
}

.logo {
  height: 32px;
  width: auto;
  flex-shrink: 0;
}

.brand-text {
  font-size: var(--font-size-lg);
  font-weight: var(--font-weight-bold);
  color: var(--color-primary);
}

.nav-links {
  display: flex;
  gap: var(--spacing-md);
  align-items: center;
}

/* Flat group: items rendered inline, always visible */
.nav-group-flat {
  display: flex;
  align-items: center;
  gap: var(--spacing-xs);
}

/* ===== Desktop collapsible nav groups ===== */
.nav-group {
  position: relative;
  display: flex;
  align-items: center;
}

/* Looks like the other nav links (.nav-link); it only opens the dropdown. */
.nav-category {
  user-select: none;
  cursor: default;
}

.nav-group-items {
  position: absolute;
  top: 100%;
  left: 0;
  display: flex;
  flex-direction: column;
  min-width: 160px;
  background-color: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  box-shadow: 0 4px 12px rgba(0, 0, 0, 0.15);
  padding: var(--spacing-xs) 0;
  opacity: 0;
  visibility: hidden;
  transform: translateY(-4px);
  transition:
    opacity 0.2s ease,
    transform 0.2s ease,
    visibility 0.2s ease;
  z-index: calc(var(--z-dropdown) + 1);
}

.nav-group:hover .nav-group-items {
  opacity: 1;
  visibility: visible;
  transform: translateY(0);
}

.nav-delimiter {
  color: var(--color-border);
  user-select: none;
}

.nav-link {
  color: var(--color-text-muted);
  padding: var(--spacing-sm) var(--spacing-md);
  border-radius: var(--radius-md);
  transition: all var(--transition-fast);
  white-space: nowrap;
}

.nav-link:hover,
.nav-group:hover .nav-category {
  color: var(--color-text);
  background-color: var(--color-surface-alt);
}

.nav-link.active {
  color: var(--color-primary);
  background-color: var(--color-surface-alt);
}

.nav-user {
  display: flex;
  align-items: center;
  gap: var(--spacing-md);
}

/* The "?" before the user menu; on phones before the menu button. */
.nav-end {
  display: flex;
  align-items: center;
  gap: var(--spacing-md);
}

.help-button {
  position: relative;
  width: 32px;
  height: 32px;
  flex: none;
  border-radius: 50%;
  /* Filled yellow; hover turns it to the yellow outline. */
  border: 1.5px solid var(--color-primary);
  background: var(--color-primary);
  color: var(--color-primary-text);
  font-family: var(--font-family);
  font-size: var(--font-size-base);
  font-weight: var(--font-weight-bold);
  line-height: 1;
  cursor: pointer;
  transition: all var(--transition-fast);
}

.help-button:hover {
  border-color: var(--color-primary);
  color: var(--color-primary);
  background-color: #1a1a2e;
}

.help-button.on {
  border-color: var(--color-primary);
  background-color: var(--color-primary);
  color: var(--color-primary-text);
}

/* Not opened yet on this page. */
.help-button.fresh:not(.on)::after {
  content: '';
  position: absolute;
  top: -2px;
  right: -2px;
  width: 9px;
  height: 9px;
  border-radius: 50%;
  background: var(--color-primary);
  border: 2px solid var(--color-surface);
}

/* Profile photo before the username (#1117); a grey head and shoulders without one. */
.nav-avatar {
  display: inline-block;
  width: 28px;
  height: 28px;
  margin-right: var(--spacing-sm);
  border-radius: 50%;
  object-fit: cover;
  vertical-align: middle;
  background: #26263e;
  flex: none;
}

.nav-avatar.placeholder {
  background:
    radial-gradient(circle at 50% 40%, #4a4a62 0 22%, transparent 23%),
    radial-gradient(ellipse at 50% 100%, #4a4a62 0 45%, transparent 46%), #26263e;
}

.user-dropdown {
  position: relative;
}

.username {
  color: var(--color-text-muted);
  font-size: var(--font-size-sm);
  cursor: pointer;
  padding: var(--spacing-xs) var(--spacing-sm);
  border-radius: var(--radius-sm);
  transition: all var(--transition-fast);
}

.username:hover {
  color: var(--color-text);
  background-color: var(--color-surface-alt);
}

.user-dropdown-menu {
  position: absolute;
  top: 100%;
  right: 0;
  margin-top: var(--spacing-xs);
  background-color: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  box-shadow: 0 4px 12px rgba(0, 0, 0, 0.15);
  min-width: 180px;
  opacity: 0;
  visibility: hidden;
  transform: translateY(-10px);
  transition: all var(--transition-fast);
  z-index: calc(var(--z-dropdown) + 1);
}

.user-dropdown:hover .user-dropdown-menu {
  opacity: 1;
  visibility: visible;
  transform: translateY(0);
}

.dropdown-link {
  display: block;
  padding: var(--spacing-sm) var(--spacing-md);
  color: var(--color-text-muted);
  font-size: var(--font-size-sm);
  transition: all var(--transition-fast);
}

.dropdown-link:hover {
  color: var(--color-text);
  background-color: var(--color-surface-alt);
}

.dropdown-logout {
  display: block;
  width: 100%;
  padding: var(--spacing-sm) var(--spacing-md);
  background: none;
  border: none;
  border-top: 1px solid var(--color-border);
  color: var(--color-text-muted);
  font-family: var(--font-family);
  font-size: var(--font-size-sm);
  text-align: left;
  cursor: pointer;
  transition: all var(--transition-fast);
}

.dropdown-logout:hover {
  color: var(--color-text);
  background-color: var(--color-surface-alt);
}

.logout-button {
  background: none;
  border: 1px solid var(--color-border);
  color: var(--color-text-muted);
  font-family: var(--font-family);
  font-size: var(--font-size-sm);
  padding: var(--spacing-xs) var(--spacing-sm);
  border-radius: var(--radius-sm);
  cursor: pointer;
  transition: all var(--transition-fast);
}

.logout-button:hover {
  color: var(--color-text);
  border-color: var(--color-text-muted);
}

/* ===== Mobile menu styles ===== */
.hamburger {
  display: none;
  flex-direction: column;
  justify-content: center;
  gap: 5px;
  width: 32px;
  height: 32px;
  background: none;
  border: none;
  cursor: pointer;
  padding: 4px;
}

.hamburger-line {
  display: block;
  width: 100%;
  height: 2px;
  background-color: var(--color-text);
  transition: all 0.3s ease;
  transform-origin: center;
}

.hamburger.open .hamburger-line:nth-child(1) {
  transform: translateY(7px) rotate(45deg);
}

.hamburger.open .hamburger-line:nth-child(2) {
  opacity: 0;
}

.hamburger.open .hamburger-line:nth-child(3) {
  transform: translateY(-7px) rotate(-45deg);
}

.mobile-menu-overlay {
  display: none;
  position: fixed;
  inset: 0;
  background-color: rgba(0, 0, 0, 0.5);
  z-index: calc(var(--z-dropdown) - 1);
}

.mobile-menu {
  display: none;
  position: fixed;
  top: 0;
  right: -280px;
  width: 280px;
  height: 100vh;
  background-color: var(--color-surface);
  z-index: calc(var(--z-dropdown) + 1);
  flex-direction: column;
  transition: right 0.3s ease;
  box-shadow: -2px 0 10px rgba(0, 0, 0, 0.3);
}

.mobile-menu.open {
  right: 0;
}

.mobile-menu-header {
  display: flex;
  justify-content: flex-end;
  padding: var(--spacing-md);
  border-bottom: 1px solid var(--color-border);
}

.close-button {
  background: none;
  border: none;
  color: var(--color-text-muted);
  font-size: 24px;
  cursor: pointer;
  padding: var(--spacing-xs);
  line-height: 1;
  transition: color var(--transition-fast);
  width: 36px;
  height: 36px;
  display: flex;
  align-items: center;
  justify-content: center;
}

.close-button:hover {
  color: var(--color-text);
}

.mobile-menu-links {
  display: flex;
  flex-direction: column;
  padding: var(--spacing-lg);
  padding-top: var(--spacing-md);
  gap: var(--spacing-sm);
  flex: 1;
}

.mobile-nav-group {
  display: flex;
  flex-direction: column;
}

/* Looks like the other menu links (.mobile-nav-link), with a chevron. */
.mobile-nav-category {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  background: none;
  border: none;
  font-family: var(--font-family);
  text-align: left;
  cursor: pointer;
}

/* Its pages sit one step further in. */
.mobile-nav-items .mobile-nav-link {
  padding-left: calc(var(--spacing-xl) + var(--spacing-md));
}

.mobile-nav-chevron {
  font-size: var(--font-size-lg);
  transition: transform 0.2s ease;
  transform: rotate(0deg);
}

.mobile-nav-chevron.expanded {
  transform: rotate(90deg);
}

.mobile-nav-items {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  max-height: 0;
  overflow: hidden;
  transition: max-height 0.3s ease;
}

.mobile-nav-items.expanded {
  max-height: 300px;
  padding-top: var(--spacing-xs);
}

.mobile-nav-link {
  color: var(--color-text-muted);
  padding: var(--spacing-md);
  padding-left: var(--spacing-xl);
  border-radius: var(--radius-md);
  font-size: var(--font-size-lg);
  transition: all var(--transition-fast);
}

.mobile-nav-link:hover {
  color: var(--color-text);
  background-color: var(--color-surface-alt);
}

.mobile-nav-link.active {
  color: var(--color-primary);
  background-color: var(--color-surface-alt);
}

.mobile-menu-footer {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-md);
  padding: var(--spacing-lg);
  border-top: 1px solid var(--color-border);
}

.mobile-username {
  color: var(--color-text-muted);
  font-size: var(--font-size-sm);
}

.mobile-change-password {
  color: var(--color-text-muted);
  font-size: var(--font-size-sm);
  padding: var(--spacing-xs) 0;
  transition: color var(--transition-fast);
}

.mobile-change-password:hover {
  color: var(--color-text);
}

.mobile-menu-footer .logout-button {
  width: 100%;
  padding: var(--spacing-sm);
}

/* The line between two groups of links in the phone menu. */
.mobile-nav-divider {
  margin: var(--spacing-xs) var(--spacing-md);
  border: 0;
  border-top: 1px solid var(--color-border);
}

/* Responsive breakpoints */
.desktop-only {
  display: flex;
}

.mobile-only {
  display: none;
}

@media (max-width: 768px) {
  .desktop-only {
    display: none !important;
  }

  .mobile-only {
    display: flex !important;
  }

  .mobile-menu-overlay {
    display: block;
  }

  .mobile-menu {
    display: flex;
  }

  .nav-content {
    padding: var(--spacing-sm) var(--spacing-md);
  }
}
</style>
