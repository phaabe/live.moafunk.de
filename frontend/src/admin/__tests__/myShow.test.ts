import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { createApp, h, nextTick, ref, type App } from 'vue';
import { createPinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router';
import { useAuthStore } from '../stores/auth';
import HostMyShowsPage from '../pages/HostMyShowsPage.vue';
import MyShowCard from '../components/my-show/MyShowCard.vue';
import { coverCountdown, showFacts } from '../components/my-show/showFacts';
import { getBerlinNowISO } from '../showTime';
import type { HostAccount, Series, SeriesHost, UpcomingEpisode } from '../api';

// My Show (#1050): the read-only cards, and the card's edit mode as the Show
// page uses it (the page itself, its discard prompt and the flow check of
// Show · editing are in showSeriesPages.test.ts). The list and the flow check
// of My Show are in hostScreens.test.ts.

const BRUNCHTIME: Series = {
  id: 3,
  slug: 'brunchtime',
  name: 'Brunchtime',
  cover_url: null,
  rhythm: { repeat_rule: 'weekly', weekday: 7, start_time: '12:00', end_time: '14:00' },
  rhythm_line: 'Sundays · 12:00–14:00',
  instagram_handles: ['brunchtime', 'lena.brunch'],
  hosts: [
    { user_id: 1, username: 'lena', role: 'owner' },
    { user_id: 2, username: 'jonas', role: 'cohost' },
  ],
};
const UNHEARD: Series = {
  id: 4,
  slug: 'unheard',
  name: 'UNHEARD',
  cover_url: null,
  rhythm: null,
  rhythm_line: null,
  instagram_handles: [],
};

/** Brunchtime's next episode. */
const BRUNCH_31: UpcomingEpisode = {
  id: 31,
  title: 'Brunchtime #31',
  date: '2099-01-04',
  start_time: '12:00',
  end_time: '14:00',
  show_name: 'Brunchtime',
  series_slug: 'brunchtime',
  host_username: 'lena',
  mode: 'live',
  mode_label: 'Live',
};

let app: App | undefined;
let root: HTMLDivElement;
let mySeries: Series[];
/** GET /api/upcoming-episodes; null answers 500. */
let upcoming: UpcomingEpisode[] | null;
/** The body of the last PUT /api/series/:slug. */
let put: FormData | undefined;
let putFails: boolean;
let confirm: Mock<[message?: string], boolean>;
/** Every host account: whom Add host offers. */
const ACCOUNTS: HostAccount[] = [
  { id: 2, username: 'jonas' },
  { id: 1, username: 'lena' },
  { id: 3, username: 'mira' },
];
/** The host requests: POST and DELETE /api/series/:slug/hosts. */
let hostCalls: string[];
/** The Shows deleted with DELETE /api/series/:slug. */
let deleted: string[];

beforeEach(() => {
  mySeries = [BRUNCHTIME];
  upcoming = [BRUNCH_31];
  put = undefined;
  putFails = false;
  hostCalls = [];
  deleted = [];
  root = document.createElement('div');
  document.body.appendChild(root);
  confirm = vi.fn((_message?: string) => false);
  vi.stubGlobal('confirm', confirm);
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      if (url === '/api/series') return Response.json({ series: mySeries });
      if (url === '/api/series-overview') return Response.json({ series: [] });
      if (url === '/api/upcoming-episodes') {
        return upcoming
          ? Response.json({ episodes: upcoming })
          : Response.json({ error: 'boom' }, { status: 500 });
      }
      if (url === '/api/hosts?admins=true') return Response.json(ACCOUNTS);
      const hostsOf = url.match(/^\/api\/series\/([^/]+)\/hosts(?:\/(\d+))?$/);
      if (hostsOf) {
        const series = mySeries.find((s) => s.slug === hostsOf[1])!;
        const method = options?.method ?? 'GET';
        let hosts: SeriesHost[] = series.hosts ?? [];
        if (method === 'POST') {
          const id = (JSON.parse(String(options?.body)) as { user_id: number }).user_id;
          const a = ACCOUNTS.find((x) => x.id === id)!;
          hosts = [...hosts, { user_id: id, username: a.username, role: 'cohost' }];
          hostCalls.push(`POST ${id}`);
        } else if (method === 'DELETE') {
          hosts = hosts.filter((h) => h.user_id !== Number(hostsOf[2]));
          hostCalls.push(`DELETE ${hostsOf[2]}`);
        }
        mySeries = mySeries.map((s) => (s.slug === series.slug ? { ...s, hosts } : s));
        return Response.json(hosts);
      }
      const ownerOf = url.match(/^\/api\/series\/([^/]+)\/owner$/);
      if (ownerOf && options?.method === 'PUT') {
        const id = (JSON.parse(String(options.body)) as { user_id: number }).user_id;
        const series = mySeries.find((s) => s.slug === ownerOf[1])!;
        const rest = (series.hosts ?? []).filter((h) => h.role === 'cohost');
        const owner = rest.find((h) => h.user_id === id)!;
        const hosts: SeriesHost[] = [
          { ...owner, role: 'owner' },
          ...rest.filter((h) => h.user_id !== id),
        ];
        hostCalls.push(`OWNER ${id}`);
        mySeries = mySeries.map((s) => (s.slug === series.slug ? { ...s, hosts } : s));
        return Response.json(hosts);
      }
      const slug = url.match(/^\/api\/series\/([^/]+)$/)?.[1];
      const show = mySeries.find((s) => s.slug === slug);
      if (show && options?.method === 'DELETE') {
        deleted.push(show.slug);
        mySeries = mySeries.filter((s) => s.slug !== show.slug);
        return new Response(null, { status: 204 });
      }
      if (show && options?.method === 'PUT') {
        if (putFails) return Response.json({ error: 'Show name is taken' }, { status: 400 });
        put = options.body as FormData;
        const form = Object.fromEntries(put.entries()) as Record<string, string>;
        return Response.json({
          ...show,
          name: form.name,
        } satisfies Series);
      }
      throw new Error(`Unexpected API request: ${options?.method ?? 'GET'} ${url}`);
    })
  );
});

afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
  vi.unstubAllGlobals();
});

async function mount(path = '/shows', user = { id: 1, username: 'lena' }): Promise<Router> {
  const stub = (text: string) => ({ render: () => h('div', text) });
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', redirect: '/shows' },
      { path: '/shows', component: HostMyShowsPage },
      { path: '/shows/new', component: stub('New Show screen') },
      { path: '/shows/:slug', component: stub('Show page') },
      { path: '/shows/:slug/book', component: stub('Book Slot screen') },
      { path: '/dashboard', component: stub('Dashboard screen') },
    ],
  });
  const pinia = createPinia();
  app = createApp({ render: () => h(RouterView) });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = { ...user, role: 'host' };
  await router.push(path);
  await router.isReady();
  app.mount(root);
  await vi.waitFor(() => expect(root.querySelectorAll('.my-show-card').length).toBeGreaterThan(0));
  await settle();
  return router;
}

/** What the card in edit mode told its page. */
let told: string[];
/** The card's `dirty` model. */
const dirty = ref(false);

/** One card in edit mode, as the Show page shows it. */
async function mountEditing(
  show = BRUNCHTIME,
  user: { id: number; username: string; role?: 'host' | 'admin' } = { id: 1, username: 'lena' }
) {
  told = [];
  dirty.value = false;
  /** The page keeps the Show; a host change comes back in through it. */
  const current = ref(show);
  const page = {
    render: () =>
      h(MyShowCard, {
        show: current.value,
        editing: true,
        dirty: dirty.value,
        'onUpdate:dirty': (value: boolean) => (dirty.value = value),
        onCancel: () => told.push('cancel'),
        onSaved: (saved: Series) => told.push(`saved ${saved.name}`),
        onHosts: (hosts: SeriesHost[]) => (current.value = { ...current.value, hosts }),
        onLeft: () => told.push('left'),
      }),
  };
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/shows/:slug', component: page }],
  });
  const pinia = createPinia();
  app = createApp({ render: () => h(RouterView) });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = { role: 'host', ...user };
  await router.push(`/shows/${show.slug}`);
  await router.isReady();
  app.mount(root);
  await vi.waitFor(() => expect(root.querySelector('.my-show-card.editing')).not.toBeNull());
  await settle();
}

async function settle() {
  for (let i = 0; i < 3; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
}

const cards = () => [...root.querySelectorAll('.my-show-card')];
const card = (name: string) => {
  const found = cards().find((c) => c.getAttribute('aria-label')?.startsWith(name));
  if (!found) throw new Error(`No card "${name}"`);
  return found;
};

function button(text: string, within: Element = root): HTMLButtonElement {
  const found = [...within.querySelectorAll('button')].find((b) => b.textContent?.trim() === text);
  if (!found) throw new Error(`No button "${text}"`);
  return found;
}

const hasButton = (text: string, within: Element = root) =>
  [...within.querySelectorAll('button')].some((b) => b.textContent?.trim() === text);

/** The picked buttons of a rhythm group ("Repeats", "Day"), by name. */
const pressed = (within: Element, group: string) =>
  [...within.querySelectorAll(`[aria-label="${group}"] [aria-pressed="true"]`)].map(
    (b) => b.getAttribute('aria-label') ?? b.textContent?.trim()
  );

/** A form field by its label text, inside one card. */
function field(within: Element, label: string): HTMLInputElement | HTMLSelectElement {
  for (const box of within.querySelectorAll('.form-input, .field')) {
    const text = box.querySelector('.label')?.textContent?.trim();
    const control = box.querySelector('input, select, textarea');
    if (text === label && control) return control as HTMLInputElement;
  }
  throw new Error(`No field "${label}"`);
}

/** The host rows of the Hosts block: "name | role". */
/** The hosts' chips in the Hosts field. */
const rows = (within: Element) =>
  [...within.querySelectorAll('.hosts-field .chip-name')].map((c) => c.textContent?.trim());
const removeButton = (within: Element, name: string) =>
  within.querySelector(`[aria-label="Remove ${name}"]`) as HTMLButtonElement;
/** Focus the Hosts search: the host accounts open below it. */
async function openHosts(within: Element) {
  (within.querySelector('[role="combobox"]') as HTMLInputElement).focus();
  await nextTick();
}
/** The host accounts the open list offers. */
const choices = (within: Element) =>
  [...within.querySelectorAll('[role="option"]')].map((o) => o.textContent?.trim());
const option = (within: Element, name: string) =>
  [...within.querySelectorAll<HTMLElement>('[role="option"]')].find(
    (o) => o.textContent?.trim() === name
  )!;

async function type(el: HTMLInputElement | HTMLSelectElement, value: string) {
  el.value = value;
  el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? 'change' : 'input'));
  await nextTick();
}

const facts = (within: Element) =>
  [...within.querySelectorAll('dl > div')].map(
    (d) => `${d.querySelector('dt')?.textContent} | ${d.querySelector('dd')?.textContent}`
  );

describe('My Show read mode', () => {
  it('opens Book Slot for the Show', async () => {
    const router = await mount();
    button('Book Slot').click();
    await vi.waitFor(() =>
      expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime/book')
    );
  });

  it('opens the Show page from the name', async () => {
    const router = await mount();
    (root.querySelector('.name-link') as HTMLAnchorElement).click();
    await vi.waitFor(() => expect(router.currentRoute.value.fullPath).toBe('/shows/brunchtime'));
  });

  it('has one link, the name, which CSS stretches over the whole card', async () => {
    await mount();
    const links = [...card('Brunchtime').querySelectorAll('a')];
    expect(links.map((a) => a.getAttribute('href'))).toEqual(['/shows/brunchtime']);
  });

  it("shows each Show's next episode, or that none is booked", async () => {
    mySeries = [BRUNCHTIME, UNHEARD];
    await mount();
    expect(facts(card('Brunchtime'))[0]).toBe('Next episode | So 04.01. · 12:00–14:00');
    expect(facts(card('UNHEARD'))[0]).toBe('Next episode | None booked');
  });

  it('puts "in n days" on the cover when the next episode is a week away or less', async () => {
    const today = getBerlinNowISO().slice(0, 10);
    const inDays = (n: number) =>
      new Date(Date.parse(today) + n * 86_400_000).toISOString().slice(0, 10);
    mySeries = [BRUNCHTIME, UNHEARD, { ...UNHEARD, id: 5, slug: 'later', name: 'Later' }];
    upcoming = [
      { ...BRUNCH_31, date: inDays(3) },
      { ...BRUNCH_31, id: 40, series_slug: 'later', date: inDays(8) },
    ];
    await mount();
    expect(card('Brunchtime').querySelector('.cover .soon')?.textContent).toBe('in 3 days');
    expect(card('UNHEARD').querySelector('.soon')).toBeNull();
    expect(card('Later').querySelector('.soon')).toBeNull();
  });

  it('still shows the cards when the episodes cannot load', async () => {
    upcoming = null;
    await mount();
    expect(root.querySelector('[role="alert"]')).toBeNull();
    expect(facts(card('Brunchtime'))[0]).toBe('Next episode | Could not load');
  });

  it('has no Edit: a Show is edited on its Show page', async () => {
    await mount('/shows?edit=brunchtime');
    expect(hasButton('Edit')).toBe(false);
    expect(root.querySelector('.my-show-card.editing')).toBeNull();
    expect(root.querySelectorAll('input, select, textarea')).toHaveLength(0);
  });
});

describe('My Show card in edit mode', () => {
  it('is the form, with a bar and without Book Slot', async () => {
    await mountEditing();
    const c = card('Brunchtime');
    expect(c.querySelector('.edit-title')?.textContent?.trim()).toBe('Editing show details');
    expect(hasButton('Book Slot')).toBe(false);
    expect(hasButton('Edit')).toBe(false);
    expect(hasButton('Cancel')).toBe(true);
    expect(hasButton('Save')).toBe(true);
    expect(c.querySelector('.read-only')).toBeNull();
    expect((field(c, 'Name') as HTMLInputElement).value).toBe('Brunchtime');
    expect(pressed(c, 'Repeats')).toEqual(['Every week']);
    expect(pressed(c, 'Day')).toEqual(['Sunday']);
    // The saved 12:00–14:00 opens as 12:00 PM plus 2 h.
    const spins = [...c.querySelectorAll('[role="spinbutton"] .value')].map((v) =>
      v.textContent?.trim()
    );
    expect(spins).toEqual(['12', '00', 'PM', '2 h']);
    // Instagram is on the episode's Instagram tab, not in the form.
    expect(c.querySelector('.instagram-field')).toBeNull();
    expect(rows(c)).toEqual(['lena', 'jonas']);
    await openHosts(c);
    await vi.waitFor(() => expect(choices(c)).toEqual(['mira']));
  });

  it('tells the page about Cancel and leaves the asking to it', async () => {
    await mountEditing();
    button('Cancel').click();
    expect(told).toEqual(['cancel']);
    expect(confirm).not.toHaveBeenCalled();
  });

  it('is dirty only while the form differs from the saved Show', async () => {
    await mountEditing();
    const name = field(card('Brunchtime'), 'Name');
    await type(name, 'Brunch Club');
    expect(dirty.value).toBe(true);
    await type(name, 'Brunchtime');
    expect(dirty.value).toBe(false);
  });

  it('saves the form and hands the saved Show to the page', async () => {
    await mountEditing();
    await type(field(card('Brunchtime'), 'Name'), 'Brunch Club');
    button('Save').click();
    await vi.waitFor(() => expect(told).toEqual(['saved Brunch Club']));
    expect(Object.fromEntries(put!.entries())).toEqual({
      name: 'Brunch Club',
      repeat_rule: 'weekly',
      weekday: '7',
      start_time: '12:00',
      end_time: '14:00',
    });
  });

  it('keeps the form open and says why when Save fails', async () => {
    putFails = true;
    await mountEditing();
    await type(field(card('Brunchtime'), 'Name'), 'Brunch Club');
    button('Save').click();
    await vi.waitFor(() =>
      expect(root.querySelector('[role="alert"]')?.textContent).toBe('Show name is taken')
    );
    expect(told).toEqual([]);
  });

  it('cannot save an empty name; a click on the grey Save marks Name', async () => {
    await mountEditing();
    expect(button('Save').getAttribute('aria-disabled')).toBe('false');
    await type(field(card('Brunchtime'), 'Name'), ' ');
    expect(button('Save').getAttribute('aria-disabled')).toBe('true');
    expect(root.textContent).not.toContain('Add a name');

    button('Save').click();
    await nextTick();
    expect(root.querySelector('.form-input.has-error [role="alert"]')?.textContent).toBe(
      'Add a name'
    );
    expect(put).toBeUndefined();

    await type(field(card('Brunchtime'), 'Name'), 'Brunch Club');
    expect(root.textContent).not.toContain('Add a name');
    expect(button('Save').getAttribute('aria-disabled')).toBe('false');
  });
});

describe('showFacts', () => {
  it('keeps the same three facts in the same order for every Show', () => {
    expect(showFacts(BRUNCHTIME, BRUNCH_31)).toEqual([
      { label: 'Next episode', value: 'So 04.01. · 12:00–14:00', tone: 'accent' },
      { label: 'Rhythm', value: 'Every week · Sundays · 12:00–14:00' },
      { label: 'Hosts', value: 'lena, jonas', hosts: BRUNCHTIME.hosts },
    ]);
    expect(showFacts(UNHEARD, null)).toEqual([
      { label: 'Next episode', value: 'None booked', tone: 'muted' },
      { label: 'Rhythm', value: 'No fixed rhythm' },
      { label: 'Hosts', value: 'None', tone: 'muted' },
    ]);
  });

  it('says so when the episodes could not load', () => {
    expect(showFacts(BRUNCHTIME, undefined)[0]).toEqual({
      label: 'Next episode',
      value: 'Could not load',
      tone: 'muted',
    });
  });
});

describe('coverCountdown', () => {
  const on = (date: string) => ({ ...BRUNCH_31, date });

  it('counts calendar days up to a week, with Today and Tomorrow', () => {
    expect(coverCountdown(on('2026-11-22'), '2026-11-22')).toBe('Today');
    expect(coverCountdown(on('2026-11-23'), '2026-11-22')).toBe('Tomorrow');
    expect(coverCountdown(on('2026-11-25'), '2026-11-22')).toBe('in 3 days');
    expect(coverCountdown(on('2026-11-29'), '2026-11-22')).toBe('in 7 days');
    // Across the switch to winter time and the turn of the year.
    expect(coverCountdown(on('2026-10-27'), '2026-10-24')).toBe('in 3 days');
    expect(coverCountdown(on('2027-01-02'), '2026-12-30')).toBe('in 3 days');
  });

  it('has no label beyond a week, in the past or without an episode', () => {
    expect(coverCountdown(on('2026-11-30'), '2026-11-22')).toBeNull();
    expect(coverCountdown(on('2026-11-21'), '2026-11-22')).toBeNull();
    expect(coverCountdown(null, '2026-11-22')).toBeNull();
    expect(coverCountdown(undefined, '2026-11-22')).toBeNull();
  });
});

describe('My Show co-hosts (#1047)', () => {
  it('lets the owner add a host at once and remove a co-host after asking', async () => {
    await mountEditing();
    const c = card('Brunchtime');
    await openHosts(c);
    await vi.waitFor(() => expect(choices(c)).toEqual(['mira']));
    option(c, 'mira').click();
    await vi.waitFor(() => expect(rows(c)).toEqual(['lena', 'jonas', 'mira']));
    expect(hostCalls).toEqual(['POST 3']);
    expect(put).toBeUndefined();

    removeButton(c, 'jonas').click();
    expect(confirm).toHaveBeenCalledWith('Remove jonas as co-host?');
    await settle();
    expect(hostCalls).toEqual(['POST 3']);
    confirm.mockReturnValue(true);
    removeButton(c, 'jonas').click();
    await vi.waitFor(() => expect(rows(c)).toEqual(['lena', 'mira']));
    expect(hostCalls).toEqual(['POST 3', 'DELETE 2']);
  });

  it('shows a co-host the hosts as text and Leave show, which drops the Show', async () => {
    await mountEditing(BRUNCHTIME, { id: 2, username: 'jonas' });
    const c = card('Brunchtime');
    expect(c.querySelector('.hosts-field .names')?.textContent).toBe('lena, jonas');
    expect(rows(c)).toEqual([]);
    expect(c.querySelector('.hosts-field [role="combobox"]')).toBeNull();
    expect(c.querySelector('.hosts-field [aria-label^="Remove"]')).toBeNull();
    expect(hasButton('Delete show', c)).toBe(false);

    confirm.mockReturnValue(true);
    button('Leave show', c).click();
    expect(confirm).toHaveBeenCalledWith('Leave this show?');
    await vi.waitFor(() => expect(told).toEqual(['left']));
    expect(hostCalls).toEqual(['DELETE 2']);
  });
});

describe('Hand over a Show', () => {
  const MIRA: SeriesHost = { user_id: 3, username: 'mira', role: 'cohost' };
  const dialog = () => document.body.querySelector('[role="dialog"]');
  const picked = () =>
    (dialog()?.querySelector('input[type="radio"]:checked') as HTMLInputElement | null)?.value;
  async function pick(name: string) {
    const choice = [...dialog()!.querySelectorAll('label')].find(
      (l) => l.textContent?.trim() === name
    )!;
    choice.querySelector('input')!.click();
    await nextTick();
  }

  it('lets the owner leave by picking a co-host as the new owner', async () => {
    const show = { ...BRUNCHTIME, hosts: [...BRUNCHTIME.hosts!, MIRA] };
    mySeries = [show];
    await mountEditing(show);
    const c = card('Brunchtime');

    removeButton(c, 'lena').click();
    await nextTick();
    expect(dialog()?.textContent).toContain('You leave this Show and lose its ownership.');
    expect(picked()).toBe('2');
    button('Cancel', dialog()!).click();
    await vi.waitFor(() => expect(dialog()).toBeNull());
    expect(hostCalls).toEqual([]);

    removeButton(c, 'lena').click();
    await nextTick();
    await pick('mira');
    button('Hand over', dialog()!).click();
    await vi.waitFor(() => expect(told).toEqual(['left']));
    expect(hostCalls).toEqual(['OWNER 3']);
    expect(confirm).not.toHaveBeenCalled();
  });

  it('keeps the owner without a co-host: nobody could take over', async () => {
    const show = { ...BRUNCHTIME, hosts: [BRUNCHTIME.hosts![0]] };
    mySeries = [show];
    await mountEditing(show);
    expect(removeButton(card('Brunchtime'), 'lena')).toBeNull();
  });

  it('lets an admin who is no host manage the hosts, hand the Show over and delete it', async () => {
    await mountEditing(BRUNCHTIME, { id: 9, username: 'ada', role: 'admin' });
    const c = card('Brunchtime');
    expect(c.querySelector('.hosts-field [role="combobox"]')).not.toBeNull();
    expect(hasButton('Delete show', c)).toBe(true);

    removeButton(c, 'lena').click();
    await nextTick();
    expect(dialog()?.textContent).toContain('lena leaves this Show and loses its ownership.');
    button('Hand over', dialog()!).click();
    await vi.waitFor(() => expect(rows(c)).toEqual(['jonas']));
    expect(hostCalls).toEqual(['OWNER 2']);
    expect(told).toEqual([]);
    await vi.waitFor(() => expect(dialog()).toBeNull());
  });
});

describe('Delete show', () => {
  it('lets the owner delete the Show after asking once', async () => {
    await mountEditing();
    const c = card('Brunchtime');

    button('Delete show', c).click();
    expect(confirm).toHaveBeenCalledWith(
      'Delete Brunchtime and all its episodes? This cannot be undone.'
    );
    await settle();
    expect(deleted).toEqual([]);

    confirm.mockReturnValue(true);
    button('Delete show', c).click();
    await vi.waitFor(() => expect(told).toEqual(['left']));
    expect(deleted).toEqual(['brunchtime']);
  });
});
