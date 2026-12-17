import { describe, it, expect, vi, afterEach } from 'vitest';
import { checkStreamStatus, fetchStreamStatus } from '../streamDetector';

afterEach(() => {
  vi.restoreAllMocks();
});

function mockFetch(impl: () => Promise<Partial<Response>> | Partial<Response>) {
  vi.stubGlobal('fetch', vi.fn(impl as unknown as typeof fetch));
}

describe('checkStreamStatus (legacy NMS HEAD poll)', () => {
  it('is live on HTTP 200', async () => {
    mockFetch(() => ({ status: 200 }));
    expect(await checkStreamStatus('https://stream/x.m3u8')).toBe(true);
  });

  it('is offline on non-200', async () => {
    mockFetch(() => ({ status: 404 }));
    expect(await checkStreamStatus('https://stream/x.m3u8')).toBe(false);
  });

  it('is offline when fetch rejects', async () => {
    mockFetch(() => Promise.reject(new Error('network')));
    expect(await checkStreamStatus('https://stream/x.m3u8')).toBe(false);
  });
});

describe('fetchStreamStatus (Icecast mode, backend /api/stream/status)', () => {
  it('gives the answer of the backend', async () => {
    mockFetch(() => ({ ok: true, json: () => Promise.resolve({ active: true }) }));
    expect(await fetchStreamStatus('https://admin/api/stream/status')).toEqual({ active: true });
  });

  it('knows nothing on a non-ok response (no JSON parse)', async () => {
    const json = vi.fn();
    mockFetch(() => ({ ok: false, json }));
    expect(await fetchStreamStatus('https://admin/api/stream/status')).toBeNull();
    expect(json).not.toHaveBeenCalled();
  });

  it('knows nothing when fetch rejects', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    mockFetch(() => Promise.reject(new Error('network')));
    expect(await fetchStreamStatus('https://admin/api/stream/status')).toBeNull();
  });
});
