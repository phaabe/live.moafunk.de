import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// A WebSocket that the test drives: open, server frames, server close.
class FakeWebSocket {
  static OPEN = 1;
  static instances: FakeWebSocket[] = [];
  readyState = 0;
  binaryType = '';
  bufferedAmount = 0;
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onerror: (() => void) | null = null;
  onclose: ((event: { code: number; reason: string }) => void) | null = null;
  sent: unknown[] = [];
  closeCode: number | null = null;
  constructor(public url: string) {
    FakeWebSocket.instances.push(this);
  }
  send(data: unknown) {
    this.sent.push(data);
  }
  close(code?: number) {
    this.closeCode = code ?? null;
    this.readyState = 3;
  }
  open() {
    this.readyState = FakeWebSocket.OPEN;
    this.onopen?.();
  }
  frame(data: string) {
    this.onmessage?.({ data });
  }
  serverClose(code: number) {
    this.readyState = 3;
    this.onclose?.({ code, reason: '' });
  }
}

type SocketModule = typeof import('../useStreamSocket');
let mod: SocketModule;

beforeEach(async () => {
  FakeWebSocket.instances = [];
  vi.stubGlobal('WebSocket', FakeWebSocket);
  vi.spyOn(console, 'log').mockImplementation(() => {});
  // The composable keeps singleton state; every test gets a fresh module.
  vi.resetModules();
  mod = await import('../useStreamSocket');
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function goLive(showId: number) {
  const socket = mod.useStreamSocket();
  const connected = socket.connect(false, showId, false, true);
  const ws = FakeWebSocket.instances.at(-1)!;
  ws.open();
  await connected;
  ws.frame('connected');
  return { socket, ws };
}

describe('the live session owns the callbacks (#1063)', () => {
  it('keeps them while live, so another page cannot take them', async () => {
    const { ws } = await goLive(7);
    const session = { onError: vi.fn() };
    mod.ownStreamCallbacks(session);
    // A page opened while live, e.g. a Studio with its soundcheck.
    const page = { onError: vi.fn() };
    mod.useStreamSocket(page);
    mod.useStreamSocket();

    ws.frame('error: Another connection took over the stream');
    expect(session.onError).toHaveBeenCalledWith('Another connection took over the stream');
    expect(page.onError).not.toHaveBeenCalled();
  });

  it('lets Go back on air take them after a lost connection', async () => {
    const { socket, ws } = await goLive(7);
    mod.ownStreamCallbacks({ onError: vi.fn() });
    ws.frame('error: Another connection took over the stream');
    ws.serverClose(1000);
    // Lost, but not stopped: the show is still this tab's.
    expect(mod.liveStreamShowId()).toBeNull();
    expect(mod.streamShowId()).toBe(7);

    const goBack = { onLive: vi.fn() };
    mod.useStreamSocket(goBack);
    const again = socket.connect(false, 7, false, true);
    const ws2 = FakeWebSocket.instances.at(-1)!;
    ws2.open();
    await again;
    ws2.frame('connected');
    expect(goBack.onLive).toHaveBeenCalledOnce();
  });

  it('knows the show until the stream is stopped, and none for a test broadcast', async () => {
    const { socket } = await goLive(7);
    expect(mod.streamShowId()).toBe(7);
    socket.stopStream();
    expect(mod.streamShowId()).toBeNull();

    const test = socket.connect(false, undefined, true);
    FakeWebSocket.instances.at(-1)!.open();
    await test;
    expect(mod.streamShowId()).toBeNull();
  });
});

describe('a stuck connection is dropped and reconnected (show 66, 12.12.2026)', () => {
  beforeEach(() => {
    vi.useFakeTimers({
      toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'performance'],
    });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  /** The recorder's first chunk: a WebM header, then the start of its first Cluster. */
  function firstChunk(size: number): ArrayBuffer {
    const bytes = new Uint8Array(size);
    bytes.set([0x1a, 0x45, 0xdf, 0xa3, 0x01, 0x02, 0x1f, 0x43, 0xb6, 0x75]);
    return bytes.buffer;
  }

  it('reconnects a live socket that carries nothing, and re-sends the unsent audio', async () => {
    const { socket, ws } = await goLive(7);
    const chunk = firstChunk(4000);
    socket.send(chunk, true);
    // Nothing leaves the browser and no pong comes back.
    ws.bufferedAmount = 4000;

    vi.advanceTimersByTime(mod.STALL_TIMEOUT_MS);
    expect(ws.closeCode).toBeNull();
    vi.advanceTimersByTime(2000);
    expect(ws.closeCode).toBe(4000);

    // The old socket's own late close changes nothing.
    ws.onclose?.({ code: 1006, reason: '' });
    vi.advanceTimersByTime(1000);
    expect(FakeWebSocket.instances).toHaveLength(2);
    const ws2 = FakeWebSocket.instances[1];
    expect(ws2.url).toContain('show_id=7');
    expect(ws2.url).toContain('resume=');

    ws2.open();
    // Header first, then from the start every chunk the server has not confirmed.
    expect(ws2.sent[0]).toEqual(new Uint8Array(chunk).slice(0, 6));
    expect(ws2.sent[1]).toBe('at:0');
    expect(ws2.sent[2]).toBe(chunk);
    ws2.frame('connected');
    expect(mod.liveStreamShowId()).toBe(7);
  });

  it('keeps a socket that has no pong but still uploads (a backlog after a reconnect)', async () => {
    const { socket, ws } = await goLive(7);
    socket.send(firstChunk(40_000), true);
    ws.bufferedAmount = 40_000;
    for (let i = 0; i < 15; i++) {
      ws.bufferedAmount -= 1000;
      vi.advanceTimersByTime(2000);
    }
    expect(ws.closeCode).toBeNull();
    expect(FakeWebSocket.instances).toHaveLength(1);
  });

  it('keeps a socket that answers pings', async () => {
    const { socket, ws } = await goLive(7);
    socket.send(firstChunk(4000), true);
    ws.bufferedAmount = 4000;
    for (let i = 0; i < 15; i++) {
      vi.advanceTimersByTime(2000);
      ws.frame(`pong:${JSON.stringify({ echo: performance.now() })}`);
    }
    expect(ws.closeCode).toBeNull();
  });

  it('does not watch a socket that is not live yet', async () => {
    const socket = mod.useStreamSocket();
    const connected = socket.connect(false, 7, false, true);
    const ws = FakeWebSocket.instances.at(-1)!;
    ws.open();
    await connected;
    vi.advanceTimersByTime(30_000);
    expect(ws.closeCode).toBeNull();
  });
});
