// API client for admin panel
import type { RecordingEdit, Snippet } from '../components/recording-editor/edit';

// In production, admin panel is hosted at admin.live.moafunk.de (same origin as API)
const API_BASE = '';

interface ApiError {
  error: string;
  details?: string;
}

const LOGIN_ENDPOINT = '/api/auth/login';

/** A failed API call. `body` keeps extra fields of the answer, like `used_by` of a 409. */
export class ApiCallError extends Error {
  status: number;
  body: Record<string, unknown>;

  constructor(message: string, status: number, body: Record<string, unknown>) {
    super(message);
    this.status = status;
    this.body = body;
  }
}

/** The names a 409 gives under `key`, or null for any other error. */
export function conflictNames(e: unknown, key: 'used_by' | 'playlists'): string[] | null {
  if (!(e instanceof ApiCallError) || e.status !== 409) return null;
  const names = e.body[key];
  return Array.isArray(names) ? names.map(String) : null;
}

/** One use of a variant or playlist that blocks its delete. */
export interface Use {
  kind: 'link' | 'time' | 'random' | 'standard';
  /** The linking playlist, "Week plan Fr 20:00–00:00", or "Standard". */
  name: string;
}

/** The `uses` of a 409 for a variant or playlist in use; null for any other error. */
export function conflictUses(e: unknown): Use[] | null {
  if (!(e instanceof ApiCallError) || e.status !== 409 || !Array.isArray(e.body.uses)) return null;
  return e.body.uses as Use[];
}

let onUnauthorized: (() => void) | null = null;

/** Run `handler` when an API call answers 401: the session has expired. */
export function setUnauthorizedHandler(handler: (() => void) | null): void {
  onUnauthorized = handler;
}

/** fetch for API calls. A 401 from the login call is a wrong password, not an expired session. */
async function apiFetch(url: string, init?: RequestInit): Promise<Response> {
  const response = await fetch(url, init);
  if (response.status === 401 && url !== LOGIN_ENDPOINT) onUnauthorized?.();
  return response;
}

class ApiClient {
  private baseUrl: string;

  constructor(baseUrl: string) {
    this.baseUrl = baseUrl;
  }

  private async request<T>(endpoint: string, options: RequestInit = {}): Promise<T> {
    const url = `${this.baseUrl}${endpoint}`;

    const response = await apiFetch(url, {
      ...options,
      credentials: 'include', // Include cookies for auth
      headers: {
        'Content-Type': 'application/json',
        ...options.headers,
      },
    });

    if (!response.ok) {
      const error: ApiError = await response.json().catch(() => ({
        error: `HTTP ${response.status}: ${response.statusText}`,
      }));
      throw new ApiCallError(
        error.error || error.details || 'Unknown error',
        response.status,
        error as unknown as Record<string, unknown>
      );
    }

    // Handle 204 No Content
    if (response.status === 204) {
      return undefined as T;
    }

    return response.json();
  }

  get<T>(endpoint: string): Promise<T> {
    return this.request<T>(endpoint, { method: 'GET' });
  }

  post<T>(endpoint: string, data?: unknown): Promise<T> {
    return this.request<T>(endpoint, {
      method: 'POST',
      body: data ? JSON.stringify(data) : undefined,
    });
  }

  put<T>(endpoint: string, data?: unknown): Promise<T> {
    return this.request<T>(endpoint, {
      method: 'PUT',
      body: data ? JSON.stringify(data) : undefined,
    });
  }

  delete<T>(endpoint: string): Promise<T> {
    return this.request<T>(endpoint, { method: 'DELETE' });
  }
}

export const api = new ApiClient(API_BASE);

// Auth API
export interface User {
  id: number;
  username: string;
  role: 'host' | 'admin' | 'superadmin' | 'guest';
  artist_id?: number;
  artist_name?: string;
  has_show?: boolean;
  must_change_password?: boolean;
  /** Show the one-time welcome form (after the first password). */
  welcome_pending?: boolean;
  /** The profile photo for the nav bar (#1117): a srcset of small copies. */
  photo_srcset?: string | null;
  /** This server has playlists: the nav shows them. */
  playlists?: boolean;
}

export interface LoginResponse {
  user: User;
  redirect_url?: string;
}

export const authApi = {
  login: (username: string, password: string) =>
    api.post<LoginResponse>(LOGIN_ENDPOINT, { username, password }),

  logout: () => api.post<void>('/api/auth/logout'),

  me: () => api.get<User>('/api/auth/me'),

  /** Tell the backend this user's app is open (the Hosts card's online dot).
   *  Plain fetch: a 401 here must not open the login page mid-show. */
  checkIn: () => fetch('/api/auth/me', { credentials: 'include' }),

  // First-login password set: no current password required (session proves
  // identity); only valid while the account has must_change_password set.
  setInitialPassword: (newPassword: string) =>
    api.post<void>('/api/auth/set-initial-password', { new_password: newPassword }),
};

// Overlay types
export interface OverlayShadowParams {
  offsetX: number;
  offsetY: number;
  color: string;
}

export interface OverlayElementParams {
  visible: boolean;
  x: number;
  y: number;
  size: number;
  color: string;
  fontWeight?: string;
  fontStyle?: string;
  shadow?: OverlayShadowParams;
}

export interface OverlayFilterParams {
  brightness: number;
  contrast: number;
  saturate: number;
  hueRotate: number;
  grayscale: number;
  sepia: number;
  blur: number;
}

export interface OverlayParams {
  un: OverlayElementParams;
  heard: OverlayElementParams;
  logo: OverlayElementParams;
  artistName: OverlayElementParams;
  filter: OverlayFilterParams;
  /** Per-tile name colors for show overlays (up to 4 hex strings). */
  tileColors?: string[];
  /** Per-tile shadow colors for show overlays (up to 4 hex strings). */
  tileShadowColors?: string[];
}

export interface OverlayImage {
  key: string;
  url: string;
  last_modified: string;
  size: number;
}

export interface OverlayListResponse {
  overlays: OverlayImage[];
  active_key: string | null;
}

export interface OverlayPreset {
  id: number;
  name: string;
  params: OverlayParams;
  preset_type: 'artist' | 'show';
  created_at: string;
  updated_at: string;
}

// Artists API
export interface Artist {
  id: number;
  name: string;
  status: string;
  created_at: string;
  show_titles?: string;
}

export interface AvailableShow {
  id: number;
  title: string;
  date: string;
  artists_left: number;
}

export interface ArtistDetail {
  id: number;
  name: string;
  pronouns: string;
  status: string;
  created_at: string;
  mentions?: string;
  upcoming_events?: string;
  music_description?: string;
  ai_bio?: string;
  instagram_caption?: string;
  instagram_posted_at?: string;
  soundcloud?: string;
  instagram?: string;
  bandcamp?: string;
  spotify?: string;
  other_social?: string;
  track1_name: string;
  track2_name: string;
  file_urls: Record<string, string>;
  shows: {
    id: number;
    title: string;
    date: string;
    cover_url?: string;
    cover_srcset?: string | null;
    cover_generated_at?: string;
  }[];
  available_shows: AvailableShow[];
  active_overlay_preset_id?: number;
}

export const artistsApi = {
  list: (params?: { filter?: string; sort?: string; dir?: string; unlinked?: boolean }) => {
    const searchParams = new URLSearchParams();
    if (params?.filter) searchParams.set('filter', params.filter);
    if (params?.sort) searchParams.set('sort', params.sort);
    if (params?.dir) searchParams.set('dir', params.dir);
    if (params?.unlinked) searchParams.set('unlinked', 'true');
    const query = searchParams.toString();
    return api.get<{ artists: Artist[]; total: number }>(`/api/artists${query ? `?${query}` : ''}`);
  },

  get: (id: number) => api.get<ArtistDetail>(`/api/artists/${id}`),

  delete: (id: number) => api.delete<void>(`/api/artists/${id}`),

  assignShow: (artistId: number, showId: number) =>
    api.post<void>(`/api/artists/${artistId}/shows`, { show_id: showId }),

  unassignShow: (artistId: number, showId: number) =>
    api.delete<void>(`/api/artists/${artistId}/shows/${showId}`),

  updateDetails: (
    id: number,
    data: {
      mentions?: string;
      upcoming_events?: string;
      music_description?: string;
      soundcloud?: string;
      instagram?: string;
      bandcamp?: string;
      spotify?: string;
      other_social?: string;
    }
  ) => api.put<void>(`/api/artists/${id}/details`, data),

  generateBio: (id: number) =>
    api.post<{ success: boolean; ai_bio: string }>(`/api/artists/${id}/generate-bio`),

  generateInstagramCaption: (id: number) =>
    api.post<{ success: boolean; instagram_caption: string }>(
      `/api/artists/${id}/generate-instagram-caption`
    ),

  updateInstagramCaption: (id: number, instagram_caption: string) =>
    api.put<{ success: boolean; instagram_caption: string }>(
      `/api/artists/${id}/instagram-caption`,
      { instagram_caption }
    ),

  postToInstagram: (id: number, force = false, account = 'dev') =>
    api.post<{
      success: boolean;
      media_id?: string;
      error?: string;
      already_posted: boolean;
    }>(`/api/artists/${id}/instagram`, { force, account }),

  generateVideos: (id: number) =>
    api.post<{
      success: boolean;
      track1_video_key?: string | null;
      track2_video_key?: string | null;
    }>(`/api/artists/${id}/generate-videos`),

  sendTelegramPreview: (id: number) =>
    api.post<{ success: boolean }>(`/api/artists/${id}/telegram-preview`),

  /** Fetch an artist image as a same-origin blob (avoids R2 CORS issues). */
  getImageBlob: async (
    id: number,
    type: 'original' | 'cropped' | 'overlay' = 'original'
  ): Promise<Blob> => {
    const response = await apiFetch(`${API_BASE}/api/artists/${id}/image-proxy?type=${type}`, {
      credentials: 'include',
    });
    if (!response.ok) {
      throw new Error(`Failed to fetch image: ${response.status}`);
    }
    return response.blob();
  },

  updatePicture: async (
    id: number,
    data: {
      original: File;
      cropped: Blob;
      branded: Blob;
    }
  ): Promise<void> => {
    const formData = new FormData();
    formData.append('original', data.original);
    formData.append('cropped', data.cropped, 'cropped.jpg');
    formData.append('branded', data.branded, 'branded.jpg');
    const response = await apiFetch(`${API_BASE}/api/artists/${id}/picture`, {
      method: 'PUT',
      credentials: 'include',
      body: formData,
    });
    if (!response.ok) {
      const error = await response.json().catch(() => ({ error: 'Upload failed' }));
      throw new Error(error.error || 'Upload failed');
    }
  },

  listOverlays: (id: number) => api.get<OverlayListResponse>(`/api/artists/${id}/overlays`),

  saveOverlay: async (id: number, blob: Blob): Promise<{ key: string; url: string }> => {
    const formData = new FormData();
    formData.append('image', blob, 'overlay.jpg');
    const response = await apiFetch(`${API_BASE}/api/artists/${id}/overlays`, {
      method: 'POST',
      credentials: 'include',
      body: formData,
    });
    if (!response.ok) {
      const error = await response.json().catch(() => ({ error: 'Upload failed' }));
      throw new Error(error.error || 'Upload failed');
    }
    return response.json();
  },

  setActiveOverlay: (id: number, key: string) =>
    api.put<void>(`/api/artists/${id}/overlays/active`, { key }),

  setActivePreset: (id: number, presetId: number | null) =>
    api.put<{ success: boolean }>(`/api/artists/${id}/active-preset`, { preset_id: presetId }),

  updateAudio: async (
    id: number,
    data: {
      voice?: File;
      track1?: File;
      track2?: File;
      track1_name?: string;
      track2_name?: string;
    }
  ): Promise<void> => {
    const formData = new FormData();

    // Extract peaks for each audio file before upload
    const { extractWaveformPeaksJson } = await import('../../pages/waveformExtractor');

    if (data.voice) {
      formData.append('voice', data.voice);
      try {
        const peaksJson = await extractWaveformPeaksJson(data.voice);
        formData.append('voice_peaks', peaksJson);
      } catch (err) {
        console.warn('Failed to extract voice peaks:', err);
      }
    }
    if (data.track1) {
      formData.append('track1', data.track1);
      try {
        const peaksJson = await extractWaveformPeaksJson(data.track1);
        formData.append('track1_peaks', peaksJson);
      } catch (err) {
        console.warn('Failed to extract track1 peaks:', err);
      }
    }
    if (data.track2) {
      formData.append('track2', data.track2);
      try {
        const peaksJson = await extractWaveformPeaksJson(data.track2);
        formData.append('track2_peaks', peaksJson);
      } catch (err) {
        console.warn('Failed to extract track2 peaks:', err);
      }
    }
    if (data.track1_name) formData.append('track1_name', data.track1_name);
    if (data.track2_name) formData.append('track2_name', data.track2_name);

    const response = await apiFetch(`${API_BASE}/api/artists/${id}/audio`, {
      method: 'PUT',
      credentials: 'include',
      body: formData,
    });
    if (!response.ok) {
      const error = await response.json().catch(() => ({ error: 'Upload failed' }));
      throw new Error(error.error || 'Upload failed');
    }
  },
};

// Shows API
export interface Show {
  id: number;
  title: string;
  date: string;
  start_time?: string;
  end_time?: string;
  description?: string;
  ai_bio?: string;
  status: string;
  show_type: string;
  /** Intended delivery: 'live' or 'prerecorded' (changeable after creation). */
  stream_mode?: 'live' | 'prerecorded';
  /** Username of the assigned host (external/brunchtime shows), if any. */
  host_username?: string;
  host_has_logged_in: boolean | null;
  artists: readonly { id: number; name: string }[];
  /**
   * Status of the show's most recent live-stream recording, or absent if never
   * recorded. Lets the list badge a recording without fetching its versions.
   */
  recording_status?: RecordingVersionStatus;
}

/**
 * Common shape shared by `Show` (admin `/api/shows`) and `ShowOverviewItem`
 * (read-only `/api/shows-overview`). Schedule widgets (MonthCalendar)
 * accept this so they can render data from either source regardless of role.
 */
export type ScheduleItem = Pick<
  Show,
  | 'id'
  | 'title'
  | 'date'
  | 'start_time'
  | 'end_time'
  | 'status'
  | 'show_type'
  | 'host_username'
  | 'artists'
> & { host_has_logged_in?: boolean | null };

/** Read-only schedule entry returned by GET /api/shows-overview. */
export interface ShowOverviewItem {
  id: number;
  title: string;
  date: string;
  start_time?: string;
  end_time?: string;
  description?: string;
  status: string;
  show_type: string;
  host_username?: string;
  host_has_logged_in: boolean | null;
  artists: { id: number; name: string }[];
}

export interface AssignedArtist {
  id: number;
  name: string;
  pronouns: string;
  pic_url?: string;
  /** `srcset` of small copies of the image (signed `/api/img` links). */
  pic_srcset?: string | null;
  voice_url?: string;
  track1_url?: string;
  track2_url?: string;
  track1_peaks_url?: string;
  track2_peaks_url?: string;
  voice_peaks_url?: string;
  has_pic: boolean;
}

/** A SoundCloud track as SoundCloud has it (the Recording tab preview). */
export interface SoundCloudTrackPreview {
  title: string | null;
  description: string | null;
  genre: string | null;
  /** Tags separated by spaces, a tag with spaces in double quotes. */
  tag_list: string | null;
  /** 500 px cover from SoundCloud's CDN. */
  artwork_url: string | null;
  link: string | null;
  public: boolean;
  /** The host saved the details once; a new upload clears it. */
  saved: boolean;
}

/** What the host can change about the SoundCloud track (no caption in SoundCloud's API). */
export interface SoundCloudTrackDetails {
  title: string;
  description: string;
  genre: string;
  tag_list: string;
}

export interface ShowDetail {
  id: number;
  title: string;
  date: string;
  start_time?: string;
  end_time?: string;
  description?: string;
  ai_bio?: string;
  status: string;
  show_type: string;
  created_at: string;
  updated_at?: string;
  artists: AssignedArtist[];
  available_artists: { id: number; name: string; pronouns: string }[];
  artists_left: number;
  cover_url?: string;
  /** `srcset` of small copies of the image (signed `/api/img` links). */
  cover_srcset?: string | null;
  /** The cover is the episode's own, not a copy of the Show's or the default one. */
  own_cover?: boolean;
  collage_url?: string;
  cover_generated_at?: string;
  active_overlay_preset_id?: number;
  recording_url?: string;
  recording_peaks_url?: string;
  recording_filename?: string;
  instagram_posted_at?: string;
  soundcloud_track_id?: string;
  soundcloud_url?: string;
  soundcloud_uploaded_at?: string;
  soundcloud_public?: boolean;
  /** The Edit recording page (#883): none, draft, rendering, done or failed. */
  recording_edit_status?: string | null;
  /** When the edited file was made (server time, "YYYY-MM-DD HH:MM:SS"). */
  recording_edited_at?: string | null;
  /** Length of the edited file in seconds. */
  recording_edited_seconds?: number | null;
  /** The edited file; Upload to SoundCloud sends it. */
  edited_recording_url?: string | null;
  /** Which file goes to SoundCloud and gets edited (#1082): the show recording or the own file. */
  recording_source?: RecordingFile;
  /** The picked file as it goes to SoundCloud (its edit when there is one), as a download. */
  recording_download_url?: string | null;
  /** The picked file without its edit; only when there is an edit. */
  recording_original_download_url?: string | null;
  /** Which file the SoundCloud track was made from. */
  soundcloud_source?: RecordingFile | null;
  soundcloud_edited?: boolean;
  /** False when SoundCloud has another file than the one that would go up now. */
  soundcloud_current?: boolean | null;
  prerecorded_key?: string;
  prerecorded_filename?: string;
  prerecorded_confirmed_at?: string;
  prerecorded_url?: string;
  // Host assignment (external/brunchtime shows)
  host_user_id?: number;
  host_has_logged_in: boolean | null;
  host_username?: string;
  available_hosts?: { id: number; username: string }[];
  /** The episode's hosts (#1047): the Show's owner and co-hosts, then its own co-hosts. */
  hosts?: SeriesHost[];
  /** The caller hosts this episode: may edit it, open the Studio and go live. */
  can_edit?: boolean;
  /** The caller may also cancel it and change who hosts it (not an episode co-host). */
  can_manage?: boolean;
  /** Intended delivery: 'live' or 'prerecorded' (changeable after creation). */
  stream_mode?: 'live' | 'prerecorded';
  /** The user who created the show (may differ from the assigned host). */
  created_by?: number | null;
  /**
   * Most recent live-stream recording (from `recording_versions`), distinct from
   * the manual `recording_*`/`prerecorded_*` uploads. Absent if never recorded.
   * `download_url` is present as soon as the archive mp3 exists (right after stop)
   * — the finalized mp3 is preferred when available, else the auto-published one.
   */
  latest_recording?: LatestRecording;
  /** The Show (series) of this episode, when it is linked to one. */
  series_slug?: string | null;
  series_name?: string | null;
  /** The Show's Instagram handles, without "@" (Instagram card). */
  series_instagram_handles?: string[];
  /** The Show's cover, for hosts who view another host's episode. */
  series_cover_url?: string | null;
  series_cover_srcset?: string | null;
  /** Same rule as the Show page: upcoming or finished. */
  episode_status?: EpisodeStatus;
  /** "Upcoming" | "Finished" */
  episode_status_label?: string;
  /** True while this episode is on air (recorded or not). */
  on_air?: boolean;
  /** Length of a pre-recorded set booked through Book Slot, in seconds. */
  prerecorded_duration_secs?: number | null;
  /** When the host ended the broadcast with End Episode (RFC 3339). */
  live_ended_at?: string | null;
  /** Whether the broadcast the host ended with End Episode was recorded. */
  live_recorded?: boolean | null;
  /** What the host's browser saved in the Studio and the live panel. */
  studio_log?: StudioLog | null;
  /** Listener counts the server took while the episode was on air, oldest first. */
  listener_samples?: { at: number; count: number }[];
}

/** The soundcheck the Studio saved at Go Live: the input and each check. */
export interface StudioSoundcheckLog {
  /** Unix ms when it was saved. */
  at: number;
  input: string;
  checks: {
    id: 'music' | 'mic' | 'server' | 'return';
    name: string;
    state: 'pending' | 'running' | 'ok' | 'warn' | 'fail' | 'skipped';
    detail: string;
  }[];
}

/** The live panel's values, saved every 15 s while on air and at End Episode. */
export interface StudioOnAirLog {
  /** Unix ms when it was saved. */
  at: number;
  /** Unix ms when this tab went on air. */
  since: number;
  /** Saved by End Episode: the values from the end. */
  ended: boolean;
  input: string;
  /** 0.5..4 (1 = as it comes in). */
  gain: number;
  connection: 'stable' | 'tight' | 'too slow' | 'reconnecting…' | 'lost';
  upload_kbps: number;
  buffer_s: number;
  rtt_ms: number | null;
  /** Upload kbit/s, one sample a second, oldest first. */
  history: number[];
  target_kbps: number;
  quality: 'auto' | number;
}

export interface StudioLog {
  soundcheck?: StudioSoundcheckLog;
  on_air?: StudioOnAirLog;
}

export type RecordingVersionStatus = 'raw' | 'finalizing' | 'finalized' | 'failed';

export interface LatestRecording {
  id: number;
  version: string;
  status: RecordingVersionStatus;
  duration_ms?: number | null;
  finalized_at?: string | null;
  error_message?: string | null;
  download_url?: string | null;
}

export const showsApi = {
  list: () => api.get<{ shows: Show[]; artists: Artist[] }>('/api/shows'),

  /** Read-only list of all shows (incl. other users') for any authenticated user. */
  overview: () => api.get<{ shows: ShowOverviewItem[] }>('/api/shows-overview'),

  get: (id: number) => api.get<ShowDetail>(`/api/shows/${id}`),

  /** The host's browser saves the Studio's or the live panel's values (each part replaces its own). */
  saveStudioLog: (id: number, part: StudioLog) =>
    api.put<void>(`/api/shows/${id}/studio-log`, part),

  create: (data: Partial<Show> & { template_id?: number; host_user_id?: number }) =>
    api.post<Show>('/api/shows', data),

  update: (id: number, data: Partial<Show>) => api.put<Show>(`/api/shows/${id}`, data),

  delete: (id: number) => api.delete<void>(`/api/shows/${id}`),

  uploadCover: async (
    showId: number,
    file: File
  ): Promise<{ success: boolean; cover_url?: string; cover_generated_at?: string }> => {
    const formData = new FormData();
    formData.append('file', file);
    const token = localStorage.getItem('auth_token');
    const resp = await apiFetch(`/api/shows/${showId}/upload-cover`, {
      method: 'POST',
      headers: token ? { Authorization: `Bearer ${token}` } : {},
      body: formData,
    });
    if (!resp.ok) throw new Error(await resp.text());
    return resp.json();
  },

  assignArtist: (showId: number, artistId: number) =>
    api.post<{ success: boolean; artist: AssignedArtist }>(`/api/shows/${showId}/artists`, {
      artist_id: artistId,
    }),

  unassignArtist: (showId: number, artistId: number) =>
    api.delete<{ success: boolean }>(`/api/shows/${showId}/artists/${artistId}`),

  assignHost: (showId: number, userId: number) =>
    api.post<{ success: boolean; host_user_id: number; host_username: string }>(
      `/api/shows/${showId}/host`,
      {
        user_id: userId,
      }
    ),

  unassignHost: (showId: number) => api.delete<{ success: boolean }>(`/api/shows/${showId}/host`),

  regenerateBio: (showId: number) =>
    api.post<{ success: boolean; ai_bio: string | null }>(`/api/shows/${showId}/regenerate-bio`),

  uploadRecording: async (
    showId: number,
    file: File,
    onProgress?: (progress: {
      phase: 'extracting' | 'uploading' | 'finalizing';
      percent: number;
      chunkIndex?: number;
      totalChunks?: number;
    }) => void
  ): Promise<{
    success: boolean;
    key: string;
    recording_url?: string;
    recording_peaks_url?: string;
  }> => {
    // Use chunked upload for files > 50MB to stay under Cloudflare's 100MB limit
    const CHUNK_SIZE = 50 * 1024 * 1024; // 50MB chunks
    const useChunked = file.size > CHUNK_SIZE;

    // Extract waveform peaks before upload
    let peaksJson: string | undefined;
    try {
      onProgress?.({ phase: 'extracting', percent: 0 });
      const { extractWaveformPeaksJson } = await import('../../pages/waveformExtractor');
      peaksJson = await extractWaveformPeaksJson(file);
      onProgress?.({ phase: 'extracting', percent: 100 });
    } catch (err) {
      console.warn('Failed to extract waveform peaks:', err);
      // Continue without peaks - not critical
    }

    if (!useChunked) {
      // Small file: use single request upload
      const formData = new FormData();
      formData.append('file', file);
      if (peaksJson) {
        formData.append('peaks', peaksJson);
      }

      onProgress?.({ phase: 'uploading', percent: 0 });
      const response = await apiFetch(`${API_BASE}/api/shows/${showId}/upload-recording`, {
        method: 'POST',
        credentials: 'include',
        body: formData,
      });

      if (!response.ok) {
        const error = await response.json().catch(() => ({ error: 'Upload failed' }));
        throw new Error(error.error || 'Upload failed');
      }

      onProgress?.({ phase: 'uploading', percent: 100 });
      return response.json();
    }

    // Large file: use chunked upload
    const totalChunks = Math.ceil(file.size / CHUNK_SIZE);

    // Step 1: Initialize upload
    onProgress?.({ phase: 'uploading', percent: 0, chunkIndex: 0, totalChunks });
    const initResponse = await apiFetch(`${API_BASE}/api/shows/${showId}/upload-recording/init`, {
      method: 'POST',
      credentials: 'include',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        filename: file.name,
        total_size: file.size,
        total_chunks: totalChunks,
        peaks: peaksJson,
      }),
    });

    if (!initResponse.ok) {
      const error = await initResponse.json().catch(() => ({ error: 'Init failed' }));
      throw new Error(error.error || error.message || 'Failed to initialize upload');
    }

    const { session_id } = await initResponse.json();

    // Step 2: Upload chunks sequentially
    for (let i = 0; i < totalChunks; i++) {
      const start = i * CHUNK_SIZE;
      const end = Math.min(start + CHUNK_SIZE, file.size);
      const chunk = file.slice(start, end);

      const chunkFormData = new FormData();
      chunkFormData.append('chunk', chunk);

      const chunkResponse = await apiFetch(
        `${API_BASE}/api/shows/${showId}/upload-recording/chunk/${session_id}?index=${i}`,
        {
          method: 'POST',
          credentials: 'include',
          body: chunkFormData,
        }
      );

      if (!chunkResponse.ok) {
        const error = await chunkResponse.json().catch(() => ({ error: 'Chunk upload failed' }));
        throw new Error(
          error.error || error.message || `Failed to upload chunk ${i + 1}/${totalChunks}`
        );
      }

      const percent = Math.round(((i + 1) / totalChunks) * 100);
      onProgress?.({ phase: 'uploading', percent, chunkIndex: i + 1, totalChunks });
    }

    // Step 3: Finalize upload
    onProgress?.({ phase: 'finalizing', percent: 0 });
    const finalizeResponse = await apiFetch(
      `${API_BASE}/api/shows/${showId}/upload-recording/finalize/${session_id}`,
      {
        method: 'POST',
        credentials: 'include',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({}),
      }
    );

    if (!finalizeResponse.ok) {
      const error = await finalizeResponse.json().catch(() => ({ error: 'Finalize failed' }));
      throw new Error(error.error || error.message || 'Failed to finalize upload');
    }

    onProgress?.({ phase: 'finalizing', percent: 100 });
    return finalizeResponse.json();
  },

  deleteRecording: (showId: number) =>
    api.delete<{ success: boolean }>(`/api/shows/${showId}/recording`),

  postToInstagram: (showId: number, force = false, account = 'dev') =>
    api.post<{
      success: boolean;
      media_id?: string;
      error?: string;
      already_posted: boolean;
    }>(`/api/shows/${showId}/instagram`, { force, account }),

  sendTelegramPreview: (showId: number) =>
    api.post<{ success: boolean; error?: string }>(`/api/shows/${showId}/telegram-preview`),

  uploadToSoundCloud: (showId: number) =>
    api.post<{
      success: boolean;
      track_id?: string;
      track_url?: string;
      error?: string;
    }>(`/api/shows/${showId}/soundcloud/upload`),

  /** The show's track as it is on SoundCloud now; 404 without a track. */
  soundCloudTrack: (showId: number) =>
    api.get<SoundCloudTrackPreview>(`/api/shows/${showId}/soundcloud/track`),

  /** Replace the cover of the SoundCloud track only (PNG or JPEG). */
  setSoundCloudArtwork: async (
    showId: number,
    file: File
  ): Promise<{ success: boolean; artwork_url?: string | null }> => {
    const form = new FormData();
    form.append('file', file);
    const resp = await apiFetch(`/api/shows/${showId}/soundcloud/artwork`, {
      method: 'POST',
      credentials: 'include',
      body: form,
    });
    if (!resp.ok) throw await errorOf(resp);
    return resp.json();
  },

  /** Change the track's title, genre, tags and description on SoundCloud. */
  setSoundCloudTrackDetails: (showId: number, details: SoundCloudTrackDetails) =>
    api.put<{ success: boolean }>(`/api/shows/${showId}/soundcloud/track`, details),

  setSoundCloudPrivacy: (showId: number, isPublic: boolean) =>
    api.post<{
      success: boolean;
      track_id?: string;
      track_url?: string;
      error?: string;
    }>(`/api/shows/${showId}/soundcloud/privacy`, { public: isPublic }),

  setActivePreset: (id: number, presetId: number | null) =>
    api.put<{ success: boolean }>(`/api/shows/${id}/active-preset`, { preset_id: presetId }),

  /** Trigger server-side cover regeneration (plain collage + overlay if preset is set). */
  regenerateCover: (id: number) =>
    api.post<{ success: boolean; cover_url?: string }>(`/api/shows/${id}/regenerate-cover`),

  /** Fetch a show image as a same-origin blob (avoids R2 CORS issues).
   *  @param type 'cover' (default, with overlay) or 'collage' (plain 2×2 grid) */
  getImageBlob: async (id: number, type: 'cover' | 'collage' = 'cover'): Promise<Blob> => {
    const response = await apiFetch(`${API_BASE}/api/shows/${id}/image-proxy?type=${type}`, {
      credentials: 'include',
    });
    if (!response.ok) {
      throw new Error(`Failed to fetch show image: ${response.status}`);
    }
    return response.blob();
  },

  listOverlays: (id: number) => api.get<OverlayListResponse>(`/api/shows/${id}/overlays`),
};

// Announcements: the three Instagram slots of an episode (CONTEXT.md "Promotion").
export type AnnouncementSlot = 'pre' | 'onair' | 'post';
export type AnnouncementState =
  | 'draft'
  | 'pending_approval'
  | 'scheduled'
  | 'armed'
  | 'waiting_soundcloud'
  | 'sent'
  | 'failed'
  | 'cancelled';
export type AnnouncementImage = 'cover' | 'upload' | 'guest';

export interface Announcement {
  id: number;
  show_id: number;
  slot: AnnouncementSlot;
  channel: string;
  state: AnnouncementState;
  /** RFC 3339; null while no time is booked (`draft`, `waiting_soundcloud`). */
  scheduled_at: string | null;
  /**
   * RFC 3339; the time the host picked. Differs from `scheduled_at` when the post was moved.
   * With no `scheduled_at`: the booked time that was unset because the post could not go out.
   */
  requested_at: string | null;
  headline: string;
  caption: string;
  image_source: AnnouncementImage;
  image_key: string | null;
  layout: 'band' | 'split';
  /** Invite the show's own Instagram account as collaborator. */
  collaborator: boolean;
  /** More collaborator accounts (handles without "@"). Post-announcement only. */
  extra_collaborators: string[];
  /** Accounts tagged on the image (handles without "@"). Post-announcement only. */
  user_tags: string[];
  sent_at: string | null;
  permalink: string | null;
  error: string | null;
  /** The host chose "Post now". */
  send_now: boolean;
  /** Changes with every save: the version of the slot's picture. */
  updated_at: string;
}

export interface AnnouncementInput {
  headline: string;
  caption: string;
  image_source: AnnouncementImage;
  image_key?: string;
  layout: 'band' | 'split';
  collaborator: boolean;
  extra_collaborators?: string[];
  user_tags?: string[];
  scheduled_at?: string;
  /** Send within a minute instead of at `scheduled_at` (pre slot only). */
  send_now?: boolean;
}

/** A post slot the composer offers. A taken one carries the reason. */
export interface AnnouncementTime {
  scheduled_at: string;
  free: boolean;
  reason?: string | null;
  default?: boolean;
}

/** What the host's Promotion card and composer must say before a post is saved. */
export interface AnnouncementMeta {
  /** An admin has paused all posting. */
  paused: boolean;
  /** This host's posts wait for an admin first. */
  needs_approval: boolean;
  /** "Post now" is offered (staging always; production when no time is left before the show). */
  post_now?: boolean;
  /** Admin switches; a service that is off is "temporarily not available". */
  services: ServiceSettings;
  /** The Telegram on-air message can be saved (bot, channel and admin switch). */
  telegram?: boolean;
}

/** The episode's Telegram on-air message (#1056): sent to the channel at go-live. */
export interface TelegramOnAir {
  id: number;
  show_id: number;
  state: 'scheduled' | 'sent' | 'failed' | 'cancelled';
  text: string;
  image_source: 'cover' | 'upload' | 'none';
  image_key: string | null;
  silent: boolean;
  pin: boolean;
  sent_at: string | null;
  permalink: string | null;
  error: string | null;
}

export type TelegramOnAirInput = Pick<TelegramOnAir, 'text'> &
  Partial<Pick<TelegramOnAir, 'image_source' | 'image_key' | 'silent' | 'pin'>>;

const telegramOnAirPath = (showId: number) => `/api/shows/${showId}/telegram/onair`;

export const telegramOnAirApi = {
  /** null while the episode has none. */
  get: (showId: number) => api.get<TelegramOnAir | null>(telegramOnAirPath(showId)),
  /** Create or edit; refused once sent. */
  save: (showId: number, input: TelegramOnAirInput) =>
    api.put<TelegramOnAir>(telegramOnAirPath(showId), input),
  cancel: (showId: number) => api.delete<TelegramOnAir>(telegramOnAirPath(showId)),
};

/** Waveform data of a recording: the loudest sample per bucket, 0..1. */
export interface RecordingPeaks {
  duration: number;
  per_second: number;
  peaks: number[];
}

export type RecordingEditStatus = 'none' | 'draft' | 'rendering' | 'done' | 'failed';

/** The two files of an episode (#1082): recorded on air, or uploaded by the host. */
export type RecordingFile = 'show' | 'own';

/** GET /api/shows/:id/recording/edit — the Edit recording page (#883). */
export interface RecordingEditState {
  /** The original recording; null when the episode has none. */
  source: { url: string; duration: number | null } | null;
  /** The picked file this edit belongs to, and its name. */
  file?: RecordingFile;
  /** The number of the one recording it belongs to; null for the picked file. */
  recording?: number | null;
  filename?: string | null;
  edit: RecordingEdit | null;
  /** The snippets for the post-announcement, in slot order. Saved apart from the edit. */
  snippets: Snippet[];
  status: RecordingEditStatus;
  error: string | null;
  edited_url: string | null;
  rendered_at: string | null;
}

const partQuery = (part?: string) => (part ? `?part=${encodeURIComponent(part)}` : '');

/** The edit of the picked file, or with `part` of one recording (RecordingPart). */
export const recordingEditApi = {
  get: (showId: number, part?: string) =>
    api.get<RecordingEditState>(`/api/shows/${showId}/recording/edit${partQuery(part)}`),

  /** 202 `{status: 'processing'}` while the server still computes them. */
  peaks: (showId: number, part?: string) =>
    api.get<RecordingPeaks | { status: 'processing' }>(
      `/api/shows/${showId}/recording/peaks${partQuery(part)}`
    ),

  save: (showId: number, edit: RecordingEdit, part?: string) =>
    api.put<RecordingEditState>(`/api/shows/${showId}/recording/edit${partQuery(part)}`, edit),

  /** Saves the picked file's snippets; the edit and its file stay as they are. */
  saveSnippets: (showId: number, snippets: Snippet[]) =>
    api.put<RecordingEditState>(`/api/shows/${showId}/recording/snippets`, { snippets }),

  /** Starts the render on the server: 202 `{status: 'rendering'}`. */
  apply: (showId: number, part?: string) =>
    api.post<{ status: RecordingEditStatus }>(
      `/api/shows/${showId}/recording/edit/apply${partQuery(part)}`
    ),

  /** Picks the file for SoundCloud and Edit recording (#1082). */
  setSource: (showId: number, source: RecordingFile) =>
    api.put<{ source: RecordingFile }>(`/api/shows/${showId}/recording/source`, { source }),
};

/** A stretch of the show that the server recorded without a break: "Recording 1". It is never deleted. */
export interface RecordingPart {
  id: string;
  started_at: string;
  /** Null for an old recording whose length was not stored. */
  duration_ms: number | null;
  /** The show recording has this part. */
  covered: boolean;
  /** Its applied edit, and how long it is with it. */
  edit: RecordingEdit | null;
  edited_seconds: number | null;
  /** Null without an edit. */
  edit_status: RecordingEditStatus | null;
  edit_error: string | null;
}

export interface RecordingPartsState {
  /** In time order. */
  parts: RecordingPart[];
  /** The host made the show recording from them. */
  picked: boolean;
  /** The last time the server put recordings together. */
  join: { status: 'joining' | 'ready' | 'failed'; error: string | null } | null;
}

const partsPath = (showId: number) => `/api/shows/${showId}/recording/parts`;

export const recordingPartsApi = {
  get: (showId: number) => api.get<RecordingPartsState>(partsPath(showId)),

  /** One recording as a file, with its edit. The first call makes it, so it can take some seconds. */
  audio: (showId: number, part: string) =>
    api.get<{ url: string; download_url: string }>(
      `${partsPath(showId)}/${encodeURIComponent(part)}/audio`
    ),

  /**
   * Makes the show recording from these, with their edits. `ready`: that file is
   * there already. 409 while the server makes one or an edit.
   */
  use: (showId: number, parts: string[]) =>
    api.post<{ status: 'joining' | 'ready' }>(`${partsPath(showId)}/use`, { parts }),
};

/**
 * Where an announcement is, without its text, image or error: what every host
 * may see on another host's episode (GET …/announcements/status). Drafts are left out.
 */
export type AnnouncementStatus = Pick<
  Announcement,
  'slot' | 'channel' | 'state' | 'scheduled_at' | 'sent_at' | 'permalink'
> & {
  /** Set for a sent post: its picture may be loaded (see `imageUrl`). */
  image_version?: string | null;
};

const announcementsPath = (showId: number) => `/api/shows/${showId}/announcements`;

export const announcementsApi = {
  /** Read-only status of the slots, for every signed-in user. */
  status: (showId: number) => api.get<AnnouncementStatus[]>(`${announcementsPath(showId)}/status`),

  list: async (showId: number): Promise<Announcement[]> => {
    const r = await api.get<Announcement[] | { announcements: Announcement[] }>(
      announcementsPath(showId)
    );
    return Array.isArray(r) ? r : r.announcements;
  },

  /** Create or replace a slot. 409 when the slot or a limit is taken. */
  save: (showId: number, slot: AnnouncementSlot, input: AnnouncementInput) =>
    api.put<Announcement>(`${announcementsPath(showId)}/${slot}`, input),

  /** Cancel a slot; refused once it is sent. */
  cancel: (showId: number, slot: AnnouncementSlot) =>
    api.delete<Announcement>(`${announcementsPath(showId)}/${slot}`),

  /** Book or change a feed post's time, also before the post is set up. 409 when taken. */
  book: (showId: number, slot: AnnouncementSlot, scheduledAt: string) =>
    api.put<Announcement>(`${announcementsPath(showId)}/${slot}/time`, {
      scheduled_at: scheduledAt,
    }),

  times: async (showId: number, slot: AnnouncementSlot): Promise<AnnouncementTime[]> => {
    const r = await api.get<AnnouncementTime[] | { slots: AnnouncementTime[] }>(
      `${announcementsPath(showId)}/slots?slot=${slot}`
    );
    return Array.isArray(r) ? r : r.slots;
  },

  meta: (showId: number) => api.get<AnnouncementMeta>(`${announcementsPath(showId)}/meta`),

  /** Upload a JPEG or PNG photo for an announcement; save it with `image_source: 'upload'`. */
  upload: async (showId: number, file: File): Promise<{ image_key: string }> => {
    const formData = new FormData();
    formData.append('file', file);
    const response = await apiFetch(`${API_BASE}${announcementsPath(showId)}/uploads`, {
      method: 'POST',
      credentials: 'include',
      body: formData,
    });
    if (!response.ok) {
      const error = await response.json().catch(() => ({ error: 'Upload failed' }));
      throw new Error(error.error || 'Upload failed');
    }
    return response.json();
  },

  previewUrl: (
    showId: number,
    slot: AnnouncementSlot,
    headline: string,
    layout: string,
    image: AnnouncementImage = 'cover',
    imageKey: string | null = null
  ) =>
    `${API_BASE}${announcementsPath(showId)}/${slot}/preview.jpg?${new URLSearchParams({
      headline,
      layout,
      image_source: image,
      ...(imageKey ? { image_key: imageKey } : {}),
    })}`,

  /**
   * The picture of a set-up slot (the episode's hosts) or a sent post (every
   * host). `version` changes with the slot, so the browser may cache it.
   */
  imageUrl: (showId: number, slot: AnnouncementSlot, version: string, size?: 'thumb') =>
    `${API_BASE}${announcementsPath(showId)}/${slot}/image.jpg?${new URLSearchParams({
      v: version,
      ...(size ? { size } : {}),
    })}`,
};

// Show Templates API — per-user reusable (name + cover + description) bundles
export interface ShowTemplate {
  id: number;
  name: string;
  description?: string;
  cover_url?: string;
  created_at: string;
}

export const showTemplatesApi = {
  /** List the current user's templates (with presigned cover URLs). */
  list: () => api.get<{ templates: ShowTemplate[] }>('/api/show-templates'),

  create: (data: { name: string; description?: string }) =>
    api.post<{ id: number; name: string; description?: string }>('/api/show-templates', data),

  uploadCover: async (
    templateId: number,
    file: File
  ): Promise<{ success: boolean; cover_url?: string }> => {
    const formData = new FormData();
    formData.append('file', file);
    const resp = await apiFetch(`/api/show-templates/${templateId}/cover`, {
      method: 'POST',
      credentials: 'include',
      body: formData,
    });
    if (!resp.ok) throw new Error(await resp.text());
    return resp.json();
  },
};

// Show series: a host's "Show" in the flow, with dated episodes.
export type RepeatRule = 'weekly' | 'biweekly' | 'fourweekly';

export interface SeriesRhythm {
  repeat_rule: RepeatRule;
  /** ISO weekday: 1 = Monday … 7 = Sunday. */
  weekday: number;
  start_time: string;
  end_time: string;
}

export interface Series {
  id: number;
  slug: string;
  name: string;
  cover_url: string | null;
  /** `srcset` of small copies of the image (signed `/api/img` links). */
  cover_srcset?: string | null;
  rhythm: SeriesRhythm | null;
  /** e.g. "Sundays · 12:00–14:00" */
  rhythm_line: string | null;
  /** The Show's Instagram accounts, without "@"; its posts start with them as collaborators. */
  instagram_handles?: string[];
  /** The owner first, then the co-hosts (#1047). */
  hosts?: SeriesHost[];
}

export type EpisodeStatus = 'upcoming' | 'finished';

export interface SeriesEpisode {
  id: number;
  title: string;
  date: string;
  start_time: string | null;
  end_time: string | null;
  mode: 'live' | 'prerecorded';
  mode_label: string;
  status: EpisodeStatus;
  status_label: string;
  /** A pre-recorded episode has its set file. */
  has_file?: boolean;
  /** Set once the recording is on SoundCloud. */
  soundcloud?: 'public' | 'private' | null;
  /** Its Instagram posts (no drafts), pre → onair → post. */
  instagram?: Pick<Announcement, 'slot' | 'state' | 'scheduled_at' | 'sent_at'>[];
  /** Its reruns, not removed ones; left out when it has none. */
  reruns?: RerunBrief[];
  /** Its own cover; left out when it has the Show's. */
  cover_url?: string;
  cover_srcset?: string;
}

/** A host of a Show or an episode (#1047). */
export interface SeriesHost {
  user_id: number;
  username: string;
  /** The Show's owner, a Show co-host, or a co-host of one episode. */
  role: 'owner' | 'cohost' | 'episode';
  /** Profile photo (a srcset); only on a Show's hosts. */
  photo_srcset?: string | null;
}

export interface SeriesDetail extends Series {
  /** The caller may book and manage its episodes: its owner or a co-host (not other admins). */
  can_edit?: boolean;
  /** Newest first. */
  episodes: SeriesEpisode[];
}

/** A row of the host Dashboard: an upcoming episode of any host. */
export interface UpcomingEpisode {
  id: number;
  /** The episode's own title, e.g. "Brunchtime #31". */
  title: string;
  date: string;
  start_time: string | null;
  end_time: string | null;
  show_name: string;
  /** The Show's slug: its page and its cover in the Shows grid. */
  series_slug: string;
  host_username: string;
  /** Every host by name: the owner, the Show's co-hosts, the episode's co-hosts. */
  hosts?: string[];
  mode: 'live' | 'prerecorded';
  mode_label: string;
  /** Its reruns, not removed ones; left out when it has none. */
  reruns?: RerunBrief[];
  /** Its own cover; left out when it has the Show's. */
  cover_url?: string;
  cover_srcset?: string;
}

/** A past row of the host Dashboard: an episode of any host whose broadcast is over. */
export interface PastEpisode extends UpcomingEpisode {
  status: Exclude<EpisodeStatus, 'upcoming'>;
  /** "Finished" */
  status_label: string;
  /** "public" | "private" once the recording is on SoundCloud, else null. */
  soundcloud: 'public' | 'private' | null;
  /** The track's link (a secret link while private), else null. */
  soundcloud_url?: string | null;
}

/** A tile of the host Dashboard's Shows grid: a Show of any host. */
export interface SeriesOverviewItem {
  id: number;
  slug: string;
  name: string;
  cover_url: string | null;
  cover_srcset?: string | null;
  host_username: string;
  /** The owner, then the co-hosts. */
  hosts?: string[];
  /** Episodes whose broadcast is over. */
  finished_episodes: number;
}

export interface NewSeries {
  name: string;
  cover: File | null;
  /** null: "No fixed rhythm"; each episode books a free date and time. */
  rhythm: SeriesRhythm | null;
}

/** A bookable date and time of a series' rhythm. */
export interface SeriesSlot {
  date: string;
  start_time: string;
  end_time: string;
}

/** A booked show's date, times and name (Book Slot marks them as taken and lists them). */
export interface BookedTime {
  /** The episode, at /shows/<id>. */
  id?: number;
  date: string;
  start_time: string;
  end_time: string | null;
  /** The Show's name, else the episode title. */
  name?: string;
  /** Started 10+ min ago and not on air for 10 min: Book Slot may book over it after a confirm. */
  take_over?: boolean;
  /** For the Schedule: the episode's own title, its mode, its hosts and whether it is the caller's. */
  title?: string;
  mode?: 'live' | 'prerecorded';
  mode_label?: string;
  hosts?: string[];
  mine?: boolean;
}

/** planned, waits (its file is not ready yet), onair, aired, missed or removed. */
export type RerunState = 'planned' | 'waits' | 'onair' | 'aired' | 'missed' | 'removed';
export type RerunKind = 'day' | 'night';

/** A rerun on an episode row: its Berlin date and start. */
export interface RerunBrief {
  date: string;
  start_time: string;
  state: Exclude<RerunState, 'removed'>;
  /** Missed: no_file or late. */
  reason: 'no_file' | 'late' | null;
}

/** A rerun of an episode: when the app plays it again. */
export interface Rerun {
  id: number;
  /** 1 or 2, then on for added ones. */
  number: number;
  starts_at: string;
  ends_at: string;
  /** Berlin date, start and end. */
  date: string;
  start_time: string;
  end_time: string;
  state: RerunState;
  kind: RerunKind;
  /** A host set its time; else the app planned it. */
  set_by_host: boolean;
  reason: 'no_file' | 'late' | null;
}

/** A free rerun time the Change box offers. */
export interface RerunFree {
  starts_at: string;
  date: string;
  start_time: string;
  kind: RerunKind;
}

export interface EpisodeReruns {
  /** The episode's hosts and admins change its reruns. */
  can_edit: boolean;
  /** Fewer than 2 are planned or aired. */
  can_add: boolean;
  reruns: Rerun[];
  /** The next free rerun times, soonest first (only with `can_edit`). */
  free: RerunFree[];
}

/** A time a host sets for a rerun: Berlin date and start. */
export interface RerunTime {
  date: string;
  start_time: string;
  /** A premiere after it may end it early. */
  cut?: boolean;
}

/** Where a rerun would end at the asked hour; `cut` when a premiere stops it early. */
export interface RerunFit {
  end_time: string;
  cut: boolean;
}

/** An episode on Timetable · Rerun, for one hour. */
export interface RerunCandidate {
  show_id: number;
  /** The Show's name, else the episode title. */
  name: string;
  title: string;
  /** Berlin date, start and end of the premiere. */
  date: string;
  start_time: string;
  end_time: string;
  minutes: number;
  cover_srcset: string | null;
  /** The premiere ends after the hour: no rerun there. */
  after: boolean;
  /** Fewer than 2 are planned or aired. */
  can_add: boolean;
  /** A new rerun at the hour; null when it cannot play there. */
  fit: RerunFit | null;
  /** Not removed ones; a planned one has `fit` for a move to the hour. */
  reruns: (Rerun & { fit?: RerunFit | null })[];
}

/** A rerun on the Schedule, with its episode. */
export interface WeekRerun extends Rerun {
  show_id: number;
  /** Its episode's reruns, not removed ones. */
  total: number;
  /** The Show's name, else the episode title. */
  name: string;
  title: string;
  mine: boolean;
  /** When the episode first aired. */
  first: {
    date: string;
    start_time: string | null;
    end_time: string | null;
    mode: 'live' | 'prerecorded';
    mode_label: string;
  };
}

/** A free time Book Slot proposes, with a short tag ("Rhythm", "12:00 taken", "Your usual", "Often on air"). */
export interface SlotProposal extends SeriesSlot {
  tag: string;
  /** The one Book Slot picks first. */
  picked: boolean;
}

export interface BookedEpisode extends SeriesSlot {
  id: number;
  title: string;
  mode: 'live' | 'prerecorded';
  prerecorded_filename: string | null;
  duration: number | null;
}

/** A finished upload-first set; `duration` is in seconds. */
export interface UploadedSet {
  upload_id: string;
  filename: string;
  duration: number;
}

/** Upload chunks stay under Cloudflare's 100 MB request limit. */
const SET_CHUNK_SIZE = 50 * 1024 * 1024;

async function errorOf(resp: Response): Promise<Error> {
  const body = await resp.json().catch(() => null);
  return new ApiCallError(body?.error || `HTTP ${resp.status}`, resp.status, body ?? {});
}

const seriesPath = (slug: string) => `/api/series/${encodeURIComponent(slug)}`;

export const seriesApi = {
  list: () => api.get<{ series: Series[] }>('/api/series'),

  /** All hosts' upcoming episodes, by date and start time. */
  upcoming: () => api.get<{ episodes: UpcomingEpisode[] }>('/api/upcoming-episodes'),

  /** A series with its episodes, any host's (read-only unless `can_edit`); null when unknown (404). */
  get: async (slug: string): Promise<SeriesDetail | null> => {
    const resp = await apiFetch(seriesPath(slug), { credentials: 'include' });
    if (resp.status === 404) return null;
    if (!resp.ok) throw await errorOf(resp);
    return resp.json();
  },

  /** Free slots of the rhythm for the next weeks (none without a rhythm). */
  slots: (slug: string) => api.get<{ slots: SeriesSlot[] }>(`${seriesPath(slug)}/slots`),

  /** Free times to propose, in date order: rhythm dates and usual on-air times. */
  proposals: (slug: string) =>
    api.get<{ proposals: SlotProposal[] }>(`${seriesPath(slug)}/proposals`),

  /** Every booked show from the day before `from` to `to` ("YYYY-MM-DD"), with its name. */
  bookedTimes: (from: string, to: string) =>
    api.get<{ times: BookedTime[] }>(`/api/booked-times?from=${from}&to=${to}`),

  /** Book a slot. A slot someone else took in the meantime is rejected. A
   * pre-recorded episode may come without `upload_id`: its set follows later. */
  book: (
    slug: string,
    body: SeriesSlot & { mode: 'live' | 'prerecorded'; upload_id?: string; take_over?: boolean }
  ) => api.post<BookedEpisode>(`${seriesPath(slug)}/episodes`, body),

  /** Chunked upload of a pre-recorded set before it is booked. */
  uploadSet: async (
    slug: string,
    file: File,
    onProgress?: (percent: number) => void
  ): Promise<UploadedSet> => {
    const totalChunks = Math.max(1, Math.ceil(file.size / SET_CHUNK_SIZE));
    const { session_id } = await api.post<{ session_id: string }>(
      `${seriesPath(slug)}/upload/init`,
      { filename: file.name, total_chunks: totalChunks }
    );
    for (let index = 0; index < totalChunks; index++) {
      const form = new FormData();
      form.append('chunk', file.slice(index * SET_CHUNK_SIZE, (index + 1) * SET_CHUNK_SIZE));
      const resp = await apiFetch(
        `${seriesPath(slug)}/upload/chunk/${encodeURIComponent(session_id)}?index=${index}`,
        { method: 'POST', credentials: 'include', body: form }
      );
      if (!resp.ok) throw await errorOf(resp);
      onProgress?.(Math.round(((index + 1) / totalChunks) * 100));
    }
    return api.post<UploadedSet>(
      `${seriesPath(slug)}/upload/finalize/${encodeURIComponent(session_id)}`
    );
  },

  /** Cancel an episode before it starts; the slot is free again. */
  cancelBooking: (showId: number) =>
    api.delete<{ success: boolean; series_slug: string | null }>(`/api/shows/${showId}/booking`),

  /** Swap the set of a booked pre-recorded episode; the booking stays. */
  replaceFile: (showId: number, uploadId: string) =>
    api.put<{ id: number; prerecorded_filename: string; duration: number | null }>(
      `/api/shows/${showId}/prerecorded`,
      { upload_id: uploadId }
    ),

  /** Create a series; the cover goes up in the same request. */
  create: (input: NewSeries) => sendSeries('POST', '/api/series', input),

  /** The owner edits a Show. The slug stays; a missing cover keeps the old one. */
  update: (slug: string, input: NewSeries) => sendSeries('PUT', seriesPath(slug), input),

  /** Delete a Show with all its episodes (owner only). */
  remove: (slug: string) => api.delete<void>(seriesPath(slug)),

  /** Set the Show's Instagram handles (owner, co-host); returns the cleaned list. */
  setInstagram: (slug: string, handles: string[]) =>
    api.put<string[]>(`${seriesPath(slug)}/instagram`, { handles }),

  /** All hosts' past episodes, newest first, at most 50. */
  past: () => api.get<{ episodes: PastEpisode[] }>('/api/past-episodes'),

  /** All hosts' Shows with cover, host and finished episodes, most episodes first. */
  overview: () => api.get<{ series: SeriesOverviewItem[] }>('/api/series-overview'),
};

/** A host account that Add host offers. */
export interface HostAccount {
  id: number;
  username: string;
  photo_srcset?: string | null;
  /** Their app checked in within the last few minutes. */
  online?: boolean;
}

/** An Instagram handle the station knows: on a host's profile or on a Show. */
export interface KnownHandle {
  handle: string;
  /** The host whose profile links it. */
  username?: string;
  /** The Show that lists it (when no host profile does). */
  show?: string;
}

/** Co-hosts of a Show and of one episode (#1047). Each change returns the new host list. */
export const hostsApi = {
  /** Every active host account (no guests); with `admins` the admins too. */
  list: (opts: { admins?: boolean } = {}) =>
    api.get<HostAccount[]>(opts.admins ? '/api/hosts?admins=true' : '/api/hosts'),
  /** Every Instagram handle on a host profile or a Show, for the Instagram card. */
  instagramHandles: () => api.get<KnownHandle[]>('/api/instagram-handles'),
  addToSeries: (slug: string, userId: number) =>
    api.post<SeriesHost[]>(`${seriesPath(slug)}/hosts`, { user_id: userId }),
  /** The owner removes a co-host, or a co-host leaves (their own id). */
  removeFromSeries: (slug: string, userId: number) =>
    api.delete<SeriesHost[]>(`${seriesPath(slug)}/hosts/${userId}`),
  /** The owner or an admin hands the Show to a co-host; the old owner leaves it. */
  setSeriesOwner: (slug: string, userId: number) =>
    api.put<SeriesHost[]>(`${seriesPath(slug)}/owner`, { user_id: userId }),
  addToEpisode: (showId: number, userId: number) =>
    api.post<SeriesHost[]>(`/api/shows/${showId}/hosts`, { user_id: userId }),
  /** The owner or a Show co-host removes an episode co-host, or one leaves. */
  removeFromEpisode: (showId: number, userId: number) =>
    api.delete<SeriesHost[]>(`/api/shows/${showId}/hosts/${userId}`),
};

async function sendSeries(method: 'POST' | 'PUT', url: string, input: NewSeries): Promise<Series> {
  const form = new FormData();
  form.append('name', input.name);
  if (input.rhythm) {
    form.append('repeat_rule', input.rhythm.repeat_rule);
    form.append('weekday', String(input.rhythm.weekday));
    form.append('start_time', input.rhythm.start_time);
    form.append('end_time', input.rhythm.end_time);
  } else {
    form.append('repeat_rule', 'none');
  }
  if (input.cover) form.append('cover', input.cover);
  const resp = await apiFetch(url, { method, credentials: 'include', body: form });
  if (!resp.ok) throw await errorOf(resp);
  return resp.json();
}

// SoundCloud API
export interface SoundCloudStatus {
  configured: boolean;
  authorized: boolean;
  auth_url?: string;
}

export const soundcloudApi = {
  getStatus: () => api.get<SoundCloudStatus>('/api/soundcloud/status'),
  disconnect: () => api.post<{ success: boolean }>('/api/soundcloud/disconnect'),
};

// Settings API
/** Moafunkbot switches: technical alerts (`enabled`), the On Air live chat
 * and the on-air message to the channel. */
export interface NotificationSettings {
  enabled: boolean;
  live_chat: boolean;
  onair_message: boolean;
}

/** Admin switches for the outside services. Off blocks every post there. */
export interface ServiceSettings {
  soundcloud: boolean;
  instagram: boolean;
  /** Off hides the playlists and stops AzuraCast. Missing: this server has none. */
  playlists?: boolean;
}

/** An admin's edit of one help tour step; missing fields keep the app's default. */
export interface StepText {
  title?: string;
  text?: string;
  off?: boolean;
}

/** Admin edits of the help tours, by tour key, then by step key (its target, or `intro`). */
export type TourTexts = Record<string, { off?: boolean; steps?: Record<string, StepText> }>;

/** An admin's edit of the start message; missing fields keep the app's default. */
export interface WelcomeText {
  emoji?: string;
  title?: string;
  text?: string;
  /** Raised by an admin: users who saw the message get it again on their next login. */
  version?: number;
}

export const settingsApi = {
  getNotifications: () => api.get<NotificationSettings>('/api/settings/notifications'),

  /** Sends only the switches it is given; the server keeps the others. */
  setNotifications: (changes: Partial<NotificationSettings>) =>
    api.put<NotificationSettings>('/api/settings/notifications', changes),

  getServices: () => api.get<ServiceSettings>('/api/settings/services'),

  setServices: (services: ServiceSettings) =>
    api.put<ServiceSettings>('/api/settings/services', services),

  getTours: () => api.get<TourTexts>('/api/settings/tours'),

  /** Admins only; replaces all edits. */
  setTours: (texts: TourTexts) => api.put<TourTexts>('/api/settings/tours', texts),

  getWelcome: () => api.get<WelcomeText>('/api/settings/welcome'),

  /** Admins only; replaces the edit. */
  setWelcome: (welcome: WelcomeText) => api.put<WelcomeText>('/api/settings/welcome', welcome),

  /** The help tours the signed-in user opened once. */
  getToursSeen: () => api.get<string[]>('/api/tours/seen'),

  /** Adds to the signed-in user's seen list. */
  markToursSeen: (keys: string[]) => api.post<void>('/api/tours/seen', keys),

  /** Admins only: every user gets the tour again on their next visit; answers how many had seen it. */
  resetTourSeen: (key: string) =>
    api.delete<{ reset: number }>(`/api/settings/tours/seen/${encodeURIComponent(key)}`),
};

// Users API
export interface AdminUser {
  id: number;
  username: string;
  role: string;
  expires_at?: string;
  created_at: string;
  /** UTC, `YYYY-MM-DD HH:MM:SS`. Null: never logged in. */
  last_online_at?: string | null;
  linked_artist_id?: number;
  linked_artist_name?: string;
}

export const usersApi = {
  list: () => api.get<{ users: AdminUser[] }>('/api/users'),

  create: (data: { username: string; role: string }) =>
    api.post<{ user: AdminUser; password: string }>('/api/users', data),

  update: (id: number, data: { role?: string; expires_at?: string; artist_id?: number | null }) =>
    api.put<{ user: AdminUser }>(`/api/users/${id}`, data),

  resetPassword: (id: number) =>
    api.post<{ password: string }>(`/api/users/${id}/reset-password`, {}),

  delete: (id: number) => api.delete<void>(`/api/users/${id}`),

  changePassword: (currentPassword: string, newPassword: string) =>
    api.post<void>('/api/auth/change-password', {
      current_password: currentPassword,
      new_password: newPassword,
    }),
};

// Guest accounts — date-restricted logins created during show setup.
export interface GuestCredentials {
  user_id: number;
  username: string;
  /** One-time bootstrap password; the guest must replace it on first login. */
  password: string;
  login_date: string;
}

export const guestsApi = {
  /** Create a guest who may only log in on `login_date` (the show date). */
  create: (data: { username: string; login_date: string }) =>
    api.post<GuestCredentials>('/api/guests', data),
};

// Stream API
export interface StreamStatus {
  active: boolean;
  user?: string;
  /** What plays when no show is live; missing while one is, and without playlists. */
  playlist?: PlaylistStatus;
}

/** The track on the stream. While a jingle plays it is the last one. */
export interface PlaylistTrack {
  title: string;
  artist: string;
  song_id: string;
  /** The playlist's name. */
  playlist: string;
  /** Its id, for the pattern cover; null for a name the server does not know. */
  playlist_id?: number | null;
  /** The variants that play, ", "-joined; null = the whole playlist. Admins only. */
  variant?: string | null;
  /** The variant was picked at random for this week plan entry. */
  random?: boolean;
  elapsed: number;
  duration: number;
  jingle: string | null;
  next: { title: string; artist: string } | null;
}

/** Down: only the state, listeners hear the backup track. */
export type PlaylistStatus = { state: 'starting' | 'ok' | 'down' } & Partial<PlaylistTrack>;

/** Per-mount Icecast telemetry (#177). */
export interface StreamMountMetrics {
  mount: string;
  listeners: number;
  listener_peak?: number;
  bitrate?: number;
  samplerate?: number;
  channels?: number;
  server_name?: string;
}

/** Cached Icecast listener/quality snapshot from `GET /api/stream/metrics`. */
export interface StreamMetrics {
  online: boolean;
  total_listeners: number;
  mounts: StreamMountMetrics[];
  polled_at_ms?: number;
  error?: string;
}

export const streamApi = {
  status: () => api.get<StreamStatus>('/api/stream/status'),

  metrics: () => api.get<StreamMetrics>('/api/stream/metrics'),

  stop: () => api.post<void>('/api/stream/stop'),
};

// Playlists API: the music when no show is live
export interface Playlist {
  id: number;
  name: string;
  created_by: string | null;
  tracks: number;
  seconds: number;
  shuffle: boolean;
  jingles: boolean;
  /** One jingle after this many minutes. */
  jingle_minutes: number;
  /** The jingles it plays, null = all; empty = none. */
  jingle_picks: number[] | null;
  /** A new jingle is ticked here by itself. Always true with all jingles. */
  jingle_new: boolean;
  /** Plays when nothing is planned. At most one is; none = off air then. */
  standard: boolean;
  /** The last change to its tracks, variants, links or settings: SQLite's "2026-12-15 23:30:00", UTC. */
  updated_at: string;
  can_delete: boolean;
  variants: PlaylistVariant[];
  /** Other playlists or variants it includes, after its own tracks. */
  links: PlaylistLink[];
}

/** A named part of a playlist's All tracks. */
export interface PlaylistVariant {
  id: number;
  name: string;
  tracks: number;
  seconds: number;
  created_by: string | null;
  /** Every variant has its own Shuffle; All tracks has the playlist's. */
  shuffle: boolean;
  /** Rename and delete. */
  can_edit: boolean;
}

/** A read-only include of another playlist or one of its variants. */
export interface PlaylistLink {
  id: number;
  source_playlist_id: number;
  source_variant_id: number | null;
  /** "House" or "House · Warm-up". */
  name: string;
  tracks: number;
  can_remove: boolean;
}

/** How the jingles play in one playlist. Without `jingle_new` the playlist keeps it. */
export type JingleSet = Pick<Playlist, 'jingle_minutes' | 'jingle_picks'> &
  Partial<Pick<Playlist, 'jingle_new'>>;

/** Playlist settings for the whole station, admins only. */
export interface PlaylistSettings {
  /** The playlist for the empty hours; null = nothing plays then, off air. */
  standard: number | null;
  /** Variants of the standard that play together; [] = the whole playlist. */
  standard_variants: number[];
  /** How a new playlist starts. */
  shuffle: boolean;
  jingles: boolean;
  jingle_minutes: number;
  /** Seconds one track runs into the next, 0 = off. */
  fade: number;
  same_loudness: boolean;
  /** Minutes until the same artist plays again, 0 = off. */
  artist_minutes: number;
}

/** An entry of the week plan. */
export interface PlaylistSlot {
  id: number;
  playlist_id: number;
  /** 1 = Monday. */
  days: number[];
  start: string;
  /** Before or at `start`: ends on the next day. */
  end: string;
  /** 0 = once (in `week`), 1 = every week, 2 or 4 = every 2 or 4 weeks from `week`. */
  every: 0 | 1 | 2 | 4;
  /** Monday of the week it plays once, or of the first week of every 2 or 4; null = every week. */
  week: string | null;
  /** Starts on time and cuts the current track. */
  cut: boolean;
  /** The whole playlist, its variants together, or one random variant each time. */
  target: 'all' | 'variants' | 'random';
  /** Variants of the playlist: none for all, 1+ for variants, 2+ for random. */
  variant_ids: number[];
  /** Random: the variant picked for the time that starts on this Berlin date, 7 days ahead. */
  picks?: Record<string, number>;
}

export interface PlaylistsInfo {
  state: PlaylistStatus['state'];
  now: PlaylistTrack | null;
  /** The show on air; its name is null outside the schedule. */
  live: { name: string | null } | null;
  next_show: { name: string; date: string; start_time: string } | null;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  jingles: { tracks: number; seconds: number };
  /** The variants the standard plays in the empty hours; none = all of it. */
  standard_variants: number[];
}

export interface TrackItem {
  id: number;
  song_id: string;
  title: string;
  artist: string;
  length: number;
  added_by: string | null;
  can_remove: boolean;
  /** How often it played. */
  plays: number;
  /** Jingles only: how often it played per playlist id. */
  plays_in?: Record<string, number>;
  /** Playlist tracks only: own, or through a link (read only). */
  source?: { own: true; added_by: string | null; can_remove: boolean } | TrackLinkSource;
  /** Playlist tracks only: the ids of its variants that have it. */
  variants?: number[];
  /** Playlist tracks only: UTC, "YYYY-MM-DD HH:MM:SS"; null for old tracks. */
  added_at?: string | null;
  /** Playlist tracks only: the other playlists that have it. */
  also_in?: { id: number; name: string }[];
  /** Playlist tracks only: RFC 3339, null = never played. */
  last_played_at?: string | null;
  /** Playlist tracks only: where it played last. */
  last_playlist?: { id: number; name: string } | null;
}

export interface TrackLinkSource {
  link_id: number;
  /** "House · Warm-up" */
  from: string;
}

/** A file of the track library. */
export interface LibraryTrack {
  id: number;
  song_id: string;
  title: string | null;
  artist: string | null;
  length: number;
  file: string;
  added_by: string | null;
  /** The playlists that have it, links included. */
  playlists: string[];
  /** Per playlist that has it, the names of its variants with it. */
  used_in: { playlist_id: number; playlist: string; variants: string[] }[];
  /** UTC, "YYYY-MM-DD HH:MM:SS". */
  added_at: string;
  /** In no playlist since then (UTC); deleted after 30 days. */
  unused_since: string | null;
  plays: number;
  can_delete: boolean;
}

export interface LibraryPage {
  tracks: LibraryTrack[];
  page: number;
  pages: number;
  total: number;
}

/** The last part of an upload: the track is in the playlist. */
export interface TrackAdded {
  added: boolean;
  /** The same file was in the library already: nothing new is stored. */
  reused?: boolean;
  track_id?: number;
}

/** Whose tracks: a playlist's id, or the jingles. */
export type TrackOwner = number | 'jingles';

const TRACK_PART_SIZE = 2 * 1024 * 1024;

export const playlistsApi = {
  info: () => api.get<PlaylistsInfo>('/api/playlists'),
  create: (name: string) => api.post<{ id: number }>('/api/playlists', { name }),
  update: (
    id: number,
    change: { name?: string; shuffle?: boolean; jingles?: boolean; jingle_set?: JingleSet }
  ) => api.put<void>(`/api/playlists/${id}`, change),
  remove: (id: number) => api.delete<void>(`/api/playlists/${id}`),
  /** Start the next track after a few seconds. */
  skip: () => api.post<void>('/api/playlists/skip'),
  settings: () => api.get<PlaylistSettings>('/api/playlists/settings'),
  saveSettings: (settings: PlaylistSettings) => api.put<void>('/api/playlists/settings', settings),
  /** The file of a track or jingle, for the listen button. */
  audioUrl: (track: number) => `${API_BASE}/api/playlist-tracks/${track}/audio`,

  tracks: (owner: TrackOwner) =>
    api.get<{ tracks: TrackItem[] }>(`/api/playlists/${owner}/tracks`).then((r) => r.tracks),
  /** Without `force` a 409 names the playlists that lose it through links. */
  removeTrack: (owner: TrackOwner, track: number, force = false) =>
    api.delete<void>(`/api/playlists/${owner}/tracks/${track}${force ? '?force=true' : ''}`),
  /** All track ids from top to bottom. */
  setOrder: (owner: TrackOwner, tracks: number[]) =>
    api.put<void>(`/api/playlists/${owner}/order`, { tracks }),

  /** Add one file, sent in parts. Resolves when the track is in the playlist. */
  addTrack: async (
    owner: TrackOwner,
    file: File,
    onProgress?: (percent: number) => void
  ): Promise<TrackAdded> => {
    const parts = Math.max(1, Math.ceil(file.size / TRACK_PART_SIZE));
    const upload = crypto.randomUUID();
    let answer: TrackAdded = { added: false };
    for (let part = 1; part <= parts; part++) {
      const query = new URLSearchParams({
        upload,
        filename: file.name,
        part: String(part),
        parts: String(parts),
        size: String(file.size),
      });
      const resp = await apiFetch(`/api/playlists/${owner}/tracks?${query}`, {
        method: 'POST',
        credentials: 'include',
        body: file.slice((part - 1) * TRACK_PART_SIZE, part * TRACK_PART_SIZE),
      });
      if (!resp.ok) throw await errorOf(resp);
      answer = await resp.json().catch(() => answer);
      onProgress?.(Math.round((part / parts) * 100));
    }
    return answer;
  },

  /** The track library, newest first, 50 a page. */
  library: (q = '', unused = false, page = 1) =>
    api.get<LibraryPage>(
      `/api/library/tracks?${new URLSearchParams({ q, in_no_playlist: String(unused), page: String(page) })}`
    ),
  /** The library track with these bytes (SHA-256, hex), or null. */
  libraryBySha: (sha: string) =>
    api
      .get<{ track: LibraryTrack | null }>(`/api/library/tracks/by-sha256/${sha}`)
      .then((r) => r.track),
  /** Without `force` a 409 names the playlists that still have it. */
  deleteLibraryTrack: (id: number, force = false) =>
    api.delete<void>(`/api/library/tracks/${id}${force ? '?force=true' : ''}`),
  addFromLibrary: (playlist: number, track_ids: number[]) =>
    api.post<{ added: number[]; skipped: number[] }>(`/api/playlists/${playlist}/library-tracks`, {
      track_ids,
    }),

  addLink: (playlist: number, source_playlist_id: number, source_variant_id: number | null) =>
    api.post<{ id: number }>(`/api/playlists/${playlist}/links`, {
      source_playlist_id,
      source_variant_id,
    }),
  removeLink: (playlist: number, link: number) =>
    api.delete<void>(`/api/playlists/${playlist}/links/${link}`),

  addVariant: (playlist: number, name: string) =>
    api.post<{ id: number }>(`/api/playlists/${playlist}/variants`, { name }),
  renameVariant: (id: number, name: string) =>
    api.put<void>(`/api/playlist-variants/${id}`, { name }),
  /** Shuffle of one variant: how it plays, so every host may set it. */
  shuffleVariant: (id: number, shuffle: boolean) =>
    api.put<void>(`/api/playlist-variants/${id}`, { shuffle }),
  /** A 409 names who uses it (`used_by`). */
  removeVariant: (id: number) => api.delete<void>(`/api/playlist-variants/${id}`),
  /** Replaces its tracks. */
  setVariantTracks: (id: number, track_ids: number[]) =>
    api.put<void>(`/api/playlist-variants/${id}/tracks`, { track_ids }),

  /** Add an entry to the week plan, or change the one with this id. */
  saveSlot: ({ id, ...slot }: Omit<PlaylistSlot, 'id' | 'picks'> & { id?: number }) =>
    id
      ? api.put<{ id: number }>(`/api/playlist-slots/${id}`, slot)
      : api.post<{ id: number }>('/api/playlist-slots', slot),
  removeSlot: (id: number) => api.delete<void>(`/api/playlist-slots/${id}`),
  /** Share another playlist's time on `day`: it gets `every` from its next date, `playlist_id` the weeks between. */
  shareSlot: (
    id: number,
    share: Pick<PlaylistSlot, 'playlist_id' | 'target' | 'variant_ids' | 'cut'> & {
      day: number;
      every: 2 | 4;
    }
  ) => api.post<{ id: number }>(`/api/playlist-slots/${id}/share`, share),
};

const rerunsPath = (id: number) => `/api/shows/${id}/reruns`;

export const rerunsApi = {
  /** An episode's reruns; every host may read them. */
  episode: (id: number) => api.get<EpisodeReruns>(rerunsPath(id)),
  /** A new Berlin date and start for a planned rerun. A taken time is a 409;
   * with `cut` a premiere after it may end it early. */
  change: (id: number, rid: number, time: RerunTime) =>
    api.put<EpisodeReruns>(`${rerunsPath(id)}/${rid}`, time),
  remove: (id: number, rid: number) => api.delete<EpisodeReruns>(`${rerunsPath(id)}/${rid}`),
  /** Takes the next free rerun time, or this time (Timetable). */
  add: (id: number, time?: RerunTime) => api.post<EpisodeReruns>(rerunsPath(id), time ?? {}),
  /** The episodes the user may set a rerun of at this Berlin hour (Timetable · Rerun). */
  candidates: (date: string, start_time: string) =>
    api.get<{ episodes: RerunCandidate[] }>(
      `/api/reruns/candidates?date=${date}&start_time=${encodeURIComponent(start_time)}`
    ),
  /** The reruns that play from `from` to `to` ("YYYY-MM-DD", Berlin). */
  week: (from: string, to: string) =>
    api.get<{ reruns: WeekRerun[] }>(`/api/reruns?from=${from}&to=${to}`),
};

// Recording API
export interface RecordingArtist {
  id: number;
  name: string;
  pronouns: string;
  pic_url?: string;
  pic_srcset?: string | null;
  voice_url?: string;
  voice_key?: string;
  track1_url?: string;
  track1_key?: string;
  track1_name: string;
  track2_url?: string;
  track2_key?: string;
  track2_name: string;
}

export interface ShowWithArtists {
  id: number;
  title: string;
  date: string;
  description?: string;
  status: string;
  artists: RecordingArtist[];
}

export interface RecordingStatus {
  is_recording: boolean;
  show_id?: number;
  started_at?: string;
  elapsed_ms?: number;
  marker_count?: number;
}

export interface RecordingVersionInfo {
  id: number;
  show_id: number;
  version: string;
  status: 'raw' | 'finalizing' | 'finalized' | 'failed';
  duration_ms?: number;
  marker_count: number;
  created_at: string;
  finalized_at?: string;
  download_url?: string;
  error_message?: string;
}

export const recordingApi = {
  getShowWithArtists: (showId: number) =>
    api.get<ShowWithArtists>(`/api/shows/${showId}/with-artists`),

  start: (showId: number) =>
    api.post<{ success: boolean; started_at: string }>('/api/recording/start', { show_id: showId }),

  stop: () =>
    api.post<{ success: boolean; raw_key: string; markers_key: string }>('/api/recording/stop'),

  status: () => api.get<RecordingStatus>('/api/recording/status'),

  addMarker: (data: {
    artist_id: number;
    track_type: 'voice_message' | 'track1' | 'track2';
    track_key: string;
    duration_ms: number;
    offset_ms: number;
    volume: number;
  }) => api.post<{ success: boolean }>('/api/recording/marker', data),

  listRecordings: (showId: number) =>
    api.get<{ recordings: RecordingVersionInfo[] }>(`/api/shows/${showId}/recordings`),
};

// Overlay Presets API
export const presetsApi = {
  list: (type?: 'artist' | 'show') => {
    const qs = type ? `?type=${type}` : '';
    return api.get<{ presets: OverlayPreset[] }>(`/api/overlay-presets${qs}`);
  },

  create: (name: string, params: OverlayParams, preset_type: 'artist' | 'show' = 'artist') =>
    api.post<OverlayPreset>('/api/overlay-presets', { name, params, preset_type }),

  update: (id: number, data: { name?: string; params?: OverlayParams }) =>
    api.put<OverlayPreset>(`/api/overlay-presets/${id}`, data),

  delete: (id: number) => api.delete<void>(`/api/overlay-presets/${id}`),
};

// Artist Flow API (My Show)
export interface MyShowArtist {
  id: number;
  name: string;
}

export interface MyShowInfo {
  id: number;
  title: string;
  date: string;
  start_time?: string;
  end_time?: string;
  description?: string;
  show_type: string;
  artists: readonly MyShowArtist[];
  cover_url?: string;
  prerecorded_key?: string;
  prerecorded_url?: string;
  prerecorded_filename?: string;
  prerecorded_confirmed_at?: string;
}

export interface MyShowResponse {
  assigned: boolean;
  shows: MyShowInfo[];
}

export interface UploadInitResponse {
  success: boolean;
  session_id: string;
  message: string;
}

export interface UploadChunkResponse {
  success: boolean;
  index: number;
  received_bytes: number;
}

export interface UploadResult {
  success: boolean;
  key: string;
  prerecorded_url?: string;
  filename: string;
}

export interface ConfirmResponse {
  success: boolean;
  confirmed_at: string;
}

export const hostFlowApi = {
  getMyShows: () => api.get<MyShowResponse>('/api/my-show'),

  confirm: (showId: number) => api.post<ConfirmResponse>(`/api/my-show/confirm?show_id=${showId}`),

  goLive: (showId: number) =>
    api.post<{ success: boolean; message: string }>(`/api/my-show/go-live?show_id=${showId}`),

  deleteUpload: (showId: number) =>
    api.delete<{ success: boolean }>(`/api/my-show/upload?show_id=${showId}`),

  /** Upload a small prerecorded file (≤50MB) directly. */
  uploadSmall: async (showId: number, file: File): Promise<UploadResult> => {
    const formData = new FormData();
    formData.append('file', file);

    const response = await apiFetch(`${API_BASE}/api/my-show/upload?show_id=${showId}`, {
      method: 'POST',
      credentials: 'include',
      body: formData,
    });

    if (!response.ok) {
      const error = await response.json().catch(() => ({ error: 'Upload failed' }));
      throw new Error(error.error || 'Upload failed');
    }

    return response.json();
  },

  /** Upload a large prerecorded file via chunked upload with progress callback. */
  uploadFile: async (
    showId: number,
    file: File,
    onProgress?: (progress: {
      phase: 'uploading' | 'finalizing';
      percent: number;
      chunkIndex?: number;
      totalChunks?: number;
    }) => void
  ): Promise<UploadResult> => {
    const CHUNK_SIZE = 50 * 1024 * 1024; // 50MB
    const useChunked = file.size > CHUNK_SIZE;

    if (!useChunked) {
      onProgress?.({ phase: 'uploading', percent: 0 });
      const result = await hostFlowApi.uploadSmall(showId, file);
      onProgress?.({ phase: 'uploading', percent: 100 });
      return result;
    }

    // Chunked upload
    const totalChunks = Math.ceil(file.size / CHUNK_SIZE);

    // Step 1: Init
    onProgress?.({ phase: 'uploading', percent: 0, chunkIndex: 0, totalChunks });
    const initResponse = await apiFetch(`${API_BASE}/api/my-show/upload/init?show_id=${showId}`, {
      method: 'POST',
      credentials: 'include',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        filename: file.name,
        total_size: file.size,
        total_chunks: totalChunks,
      }),
    });

    if (!initResponse.ok) {
      const error = await initResponse.json().catch(() => ({ error: 'Init failed' }));
      throw new Error(error.error || error.message || 'Failed to initialize upload');
    }

    const { session_id } = (await initResponse.json()) as UploadInitResponse;

    // Step 2: Upload chunks
    for (let i = 0; i < totalChunks; i++) {
      const start = i * CHUNK_SIZE;
      const end = Math.min(start + CHUNK_SIZE, file.size);
      const chunk = file.slice(start, end);

      const chunkFormData = new FormData();
      chunkFormData.append('chunk', chunk);

      const chunkResponse = await apiFetch(
        `${API_BASE}/api/my-show/upload/chunk/${session_id}?index=${i}&show_id=${showId}`,
        {
          method: 'POST',
          credentials: 'include',
          body: chunkFormData,
        }
      );

      if (!chunkResponse.ok) {
        const error = await chunkResponse.json().catch(() => ({ error: 'Chunk upload failed' }));
        throw new Error(
          error.error || error.message || `Failed to upload chunk ${i + 1}/${totalChunks}`
        );
      }

      const percent = Math.round(((i + 1) / totalChunks) * 100);
      onProgress?.({ phase: 'uploading', percent, chunkIndex: i + 1, totalChunks });
    }

    // Step 3: Finalize
    onProgress?.({ phase: 'finalizing', percent: 0 });
    const finalizeResponse = await apiFetch(
      `${API_BASE}/api/my-show/upload/finalize/${session_id}?show_id=${showId}`,
      {
        method: 'POST',
        credentials: 'include',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({}),
      }
    );

    if (!finalizeResponse.ok) {
      const error = await finalizeResponse.json().catch(() => ({ error: 'Finalize failed' }));
      throw new Error(error.error || error.message || 'Failed to finalize upload');
    }

    onProgress?.({ phase: 'finalizing', percent: 100 });
    return finalizeResponse.json();
  },
};

// Instagram announcements: admin queue, policy and account status
export type ApprovalMode = 'first_two' | 'always' | 'never';

export interface AnnouncementSettings {
  limit_per_episode: number;
  feed_per_day: number;
  feed_per_week: number;
  stories_per_day: number;
  pre_days_before: number;
  post_days_after: number;
  /** "HH:MM", Berlin time. */
  slots: string[];
  approval_mode: ApprovalMode;
  paused: boolean;
}

export interface QueuedAnnouncement {
  id: number;
  show_id: number;
  show_title: string;
  series_name: string;
  host_handle: string | null;
  slot: AnnouncementSlot;
  state: string;
  scheduled_at: string | null;
  sent_at: string | null;
  permalink: string | null;
  error: string | null;
}

export interface InstagramStatus {
  account: 'dev' | 'prod';
  account_username: string;
  token_expires_at: string | null;
  token_refreshed_at: string | null;
  quota_used: number | null;
  quota_total: number | null;
}

export const instagramAdminApi = {
  getSettings: () => api.get<AnnouncementSettings>('/api/settings/announcements'),
  saveSettings: (settings: AnnouncementSettings) =>
    api.put<AnnouncementSettings>('/api/settings/announcements', settings),
  /** `from` and `to` are Berlin dates, YYYY-MM-DD. */
  list: (from: string, to: string) =>
    api.get<QueuedAnnouncement[]>(`/api/admin/announcements?from=${from}&to=${to}`),
  act: (id: number, action: 'approve' | 'reject' | 'retry') =>
    api.post<QueuedAnnouncement>(`/api/admin/announcements/${id}/${action}`),
  status: () => api.get<InstagramStatus>('/api/admin/instagram/status'),
};

// Profiles (#1117)
export interface ProfileLink {
  platform: string;
  /** The platform's name, or the host's own name for a Custom link. */
  name: string;
  label: string | null;
  /** The handle, or the whole address. */
  value: string;
  url: string;
  /** "@lena.brunch", "soundcloud.com/lena-brunch" */
  text: string;
}

export interface Profile {
  username: string;
  display_name: string | null;
  /** The display name, else the username. */
  name: string;
  role: User['role'];
  about: string | null;
  /** "Also known as": other names, as typed. */
  aka: string | null;
  tagline: string | null;
  /** "Sounds like": at most 8 short tags. */
  tags: string[];
  crew: string | null;
  city: string | null;
  /** When the account was made, "YYYY-MM-DD HH:MM:SS" (UTC). */
  since: string;
  /** Their app checked in within the last few minutes. */
  online: boolean;
  photo_url: string | null;
  photo_srcset: string | null;
  shows: { slug: string; name: string }[];
  links: ProfileLink[];
}

/** A platform a link can point to; prefix "https://" means a whole address. */
export interface ProfilePlatform {
  key: string;
  name: string;
  group: 'common' | 'music' | 'social' | 'other';
  prefix: string;
  suffix: string;
  at: boolean;
  hint: string;
}

export interface ProfileInput {
  display_name: string;
  about: string;
  aka: string;
  tagline: string;
  /** The server splits each entry at commas. */
  tags: string[];
  crew: string;
  city: string;
  links: { platform: string; value: string; label?: string }[];
}

export const profileApi = {
  /** The own profile, with the platform list for the edit form. */
  own: () => api.get<{ profile: Profile; platforms: ProfilePlatform[] }>('/api/profile'),
  /** Another host's profile, read-only; null when there is none (404). */
  of: async (username: string): Promise<Profile | null> => {
    const resp = await apiFetch(`/api/profiles/${encodeURIComponent(username)}`, {
      credentials: 'include',
    });
    if (resp.status === 404) return null;
    if (!resp.ok) throw await errorOf(resp);
    return resp.json();
  },
  save: (body: ProfileInput) => api.put<Profile>('/api/profile', body),
  uploadPhoto: async (file: File): Promise<Profile> => {
    const form = new FormData();
    form.append('photo', file);
    const resp = await apiFetch('/api/profile/photo', {
      method: 'POST',
      credentials: 'include',
      body: form,
    });
    if (!resp.ok) throw await errorOf(resp);
    return resp.json();
  },
  removePhoto: () => api.delete<Profile>('/api/profile/photo'),
};

/** The own calendar feed (flow rev 112–115). */
export interface CalendarSettings {
  /** Subscribe link (https); calendar apps also take it as webcal://. */
  feed_url: string;
  /** Show "Save this episode to your calendar?" after Book. */
  ask_after_booking: boolean;
}

export const calendarApi = {
  get: () => api.get<CalendarSettings>('/api/calendar'),
  /** A new feed link; the old one stops at once. */
  reset: () => api.post<CalendarSettings>('/api/calendar/reset'),
  /** Don't ask again after Book (`false`). */
  setAsk: (ask: boolean) => api.put<CalendarSettings>('/api/calendar/ask', { ask }),
  /** One episode as an .ics file; the session cookie signs the download in. */
  fileUrl: (showId: number) => `${API_BASE}/api/shows/${showId}/calendar.ics`,
};
