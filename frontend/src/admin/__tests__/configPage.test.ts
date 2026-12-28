import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { createApp, nextTick, type App } from 'vue';
import ConfigPage from '../pages/ConfigPage.vue';
import { useAuthStore } from '../stores/auth';

let app: App | undefined;
let root: HTMLDivElement;
let puts: unknown[];
let botPuts: unknown[];
let failPut: boolean;
/** What the server has. Without `playlists` it has no AzuraCast. */
let services: { soundcloud: boolean; instagram: boolean; playlists?: boolean };

beforeEach(() => {
  setActivePinia(createPinia());
  services = { soundcloud: true, instagram: true };
  puts = [];
  botPuts = [];
  failPut = false;
  root = document.createElement('div');
  document.body.appendChild(root);
  let bot = { enabled: true, live_chat: true, onair_message: true };
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      const method = options?.method ?? 'GET';
      if (url === '/api/settings/notifications' && method === 'GET') return Response.json(bot);
      if (url === '/api/settings/notifications' && method === 'PUT') {
        const body = JSON.parse(options!.body as string);
        botPuts.push(body);
        if (failPut) return Response.json({ error: 'nope' }, { status: 500 });
        bot = { ...bot, ...body };
        return Response.json(bot);
      }
      if (url === '/api/settings/services' && method === 'GET') return Response.json(services);
      if (url === '/api/settings/services' && method === 'PUT') {
        const body = JSON.parse(options!.body as string);
        puts.push(body);
        return failPut ? Response.json({ error: 'nope' }, { status: 500 }) : Response.json(body);
      }
      throw new Error(`Unexpected API request: ${method} ${url}`);
    })
  );
});

afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
  vi.unstubAllGlobals();
});

async function settle() {
  for (let i = 0; i < 4; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
}

async function mount() {
  app = createApp(ConfigPage);
  app.mount(root);
  await settle();
}

const box = (label: string) =>
  root.querySelector(`input[aria-label="${label}"]`) as HTMLInputElement;

describe('Config · Connections', () => {
  it('turns SoundCloud off and keeps Instagram on', async () => {
    await mount();
    expect(box('SoundCloud').checked).toBe(true);
    box('SoundCloud').click();
    await settle();
    expect(puts).toEqual([{ soundcloud: false, instagram: true }]);
    expect(box('SoundCloud').checked).toBe(false);
    expect(box('Instagram').checked).toBe(true);
  });

  it('flips back when saving fails', async () => {
    failPut = true;
    vi.spyOn(console, 'error').mockImplementation(() => {});
    await mount();
    box('Instagram').click();
    await settle();
    expect(puts).toEqual([{ soundcloud: true, instagram: false }]);
    expect(box('Instagram').checked).toBe(true);
  });
});

describe('Config · Playlists', () => {
  it('turns the playlists off and hides them in the menu', async () => {
    services.playlists = true;
    const auth = useAuthStore();
    auth.user = { id: 1, username: 'anton', role: 'admin', playlists: true };
    await mount();
    expect(box('Playlists').checked).toBe(true);
    box('Playlists').click();
    await settle();
    expect(puts).toEqual([{ soundcloud: true, instagram: true, playlists: false }]);
    expect(box('Playlists').checked).toBe(false);
    expect(auth.user.playlists).toBe(false);
    box('Playlists').click();
    await settle();
    expect(auth.user.playlists).toBe(true);
  });

  it('keeps the menu when saving fails', async () => {
    failPut = true;
    vi.spyOn(console, 'error').mockImplementation(() => {});
    services.playlists = true;
    const auth = useAuthStore();
    auth.user = { id: 1, username: 'anton', role: 'admin', playlists: true };
    await mount();
    box('Playlists').click();
    await settle();
    expect(box('Playlists').checked).toBe(true);
    expect(auth.user.playlists).toBe(true);
  });

  it('has no switch on a server without playlists', async () => {
    await mount();
    expect(box('SoundCloud')).not.toBeNull();
    expect(box('Playlists')).toBeNull();
  });
});

describe('Config · Moafunkbot', () => {
  it('turns the live chat off and keeps technical alerts on', async () => {
    await mount();
    expect(box('Live chat').checked).toBe(true);
    box('Live chat').click();
    await settle();
    expect(botPuts).toEqual([{ live_chat: false }]);
    expect(box('Live chat').checked).toBe(false);
    expect(box('Technical alerts').checked).toBe(true);
    expect(box('On-air message').checked).toBe(true);
  });

  it('turns the on-air message off on its own', async () => {
    await mount();
    box('On-air message').click();
    await settle();
    expect(botPuts).toEqual([{ onair_message: false }]);
    expect(box('On-air message').checked).toBe(false);
    expect(box('Live chat').checked).toBe(true);
  });

  it('flips back when saving fails', async () => {
    failPut = true;
    vi.spyOn(console, 'error').mockImplementation(() => {});
    await mount();
    box('Technical alerts').click();
    await settle();
    expect(botPuts).toEqual([{ enabled: false }]);
    expect(box('Technical alerts').checked).toBe(true);
  });
});
