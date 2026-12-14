import { ref, shallowRef } from 'vue';

export interface AudioDevice {
  deviceId: string;
  label: string;
}

/** `first` is true for the first chunk of each new MediaRecorder. */
export type AudioDataCallback = (data: ArrayBuffer, first: boolean) => void;

export interface UseAudioCaptureOptions {
  onData?: AudioDataCallback;
  onError?: (error: string) => void;
}

/**
 * Default encoder target for live/test broadcasts: the top of the quality
 * ladder. The live target is the `streamBitsPerSecond` ref (selectable/auto,
 * #276); this constant seeds it, so Auto starts here and steps down when the
 * upload falls behind. It stays the fixed rate for the soundcheck test.
 */
export const STREAM_AUDIO_BITS_PER_SECOND = 320_000;

/**
 * The recorder emits a chunk every 250 ms. If it has sent nothing this long
 * after start, no audio leaves the browser and listeners hear silence.
 */
export const NO_AUDIO_DATA_MS = 5_000;
export const NO_AUDIO_DATA_MESSAGE =
  'No audio is being sent. Check that your audio input is active, then reconnect.';

export const DEVICE_ENDED_MESSAGE = 'Audio device is no longer active. Re-select your device.';

export const BROWSER_UNSUPPORTED_MESSAGE =
  "This browser can't stream. Use Chrome or Firefox, or update Safari to 18.4 or newer.";

export const MIC_BLOCKED_MESSAGE =
  'The browser blocks your microphone. Allow it in the address bar, then pick your input again.';

/** A getUserMedia error as the host should read it, not the browser's "Permission denied". */
function micError(e: unknown, fallback: string): string {
  if ((e as { name?: string } | null)?.name === 'NotAllowedError') return MIC_BLOCKED_MESSAGE;
  return e instanceof Error ? e.message : fallback;
}

/**
 * Raw audio for every getUserMedia call. Browser processing harms music, and
 * its auto gain control changes the device's system input volume.
 */
const NO_PROCESSING = {
  echoCancellation: false,
  noiseSuppression: false,
  autoGainControl: false,
} as const satisfies MediaTrackConstraints;

/**
 * The MIME type to record the broadcast with, or null when this browser can't.
 * The backend producer reads WebM (`ffmpeg -f webm`). Safari records WebM only
 * from 18.4; older Safari (and iOS) throws on `new MediaRecorder`.
 */
export function streamRecordingMimeType(): string | null {
  if (typeof MediaRecorder === 'undefined') return null;
  for (const type of ['audio/webm;codecs=opus', 'audio/webm']) {
    if (MediaRecorder.isTypeSupported(type)) return type;
  }
  return null;
}

/**
 * Pick AudioContext options that match the capture device's real sample rate.
 *
 * Pro interfaces (e.g. Allen & Heath Xone:23C) run at 96/44.1 kHz and ignore the
 * 48 kHz getUserMedia hint. Firefox refuses to `createMediaStreamSource` when the
 * context's sample rate differs from the stream's ("Connecting AudioNodes from
 * AudioContexts with different sample-rate is currently not supported"); Chrome
 * silently resamples, which is why it only breaks on some machines/browsers.
 * Building the context at the track's actual rate works on both. Returns
 * `undefined` (→ default context) when the rate is unknown.
 */
export function audioContextOptionsForStream(stream: MediaStream): AudioContextOptions | undefined {
  const rate = stream.getAudioTracks()[0]?.getSettings().sampleRate;
  return rate ? { sampleRate: rate } : undefined;
}

// ─── Singleton state (shared across components / route navigations) ─────────
const devices = ref<AudioDevice[]>([]);
const selectedDeviceId = ref<string>('');
const isCapturing = ref(false);
const isRecording = ref(false);
const error = ref<string | null>(null);

// Volume control (0-2, where 1 is normal, 0 is muted, 2 is 2x gain)
const inputVolume = ref(1);

// Encoder target (bits/s). audioBitsPerSecond is fixed at MediaRecorder
// construction, so changing this mid-broadcast restarts the recorder — the
// sub-second gap is covered by the harbor's mksafe (#276).
const streamBitsPerSecond = ref(STREAM_AUDIO_BITS_PER_SECOND);

// Use shallowRef for non-reactive objects
const mediaStream = shallowRef<MediaStream | null>(null);
// The processed stream (with gain applied) for MediaRecorder
const processedStream = shallowRef<MediaStream | null>(null);
// Post-gain analyser for the input spectrum display (#274) — taps the same
// signal that is recorded/streamed, so the gain fader shapes what you see.
const analyserNode = shallowRef<AnalyserNode | null>(null);

// Private singleton vars
let mediaRecorder: MediaRecorder | null = null;
let audioContext: AudioContext | null = null;
let gainNode: GainNode | null = null;
let sourceNode: MediaStreamAudioSourceNode | null = null;
let destinationNode: MediaStreamAudioDestinationNode | null = null;
let noAudioTimer: ReturnType<typeof setTimeout> | null = null;
// Each blob read is async; chunks must reach the socket in order, also the
// last chunk of a recorder before the first of the next.
let chunkReads = Promise.resolve();

// Mutable callbacks — updated via options or setOnData()/setOnError()
let currentOnData: AudioDataCallback | null = null;
let currentOnError: ((error: string) => void) | null = null;
// Set while the live session (liveSession.ts) owns the callbacks.
let callbacksOwned = false;

/**
 * Give the callbacks to the live session (null lets go). While it owns them,
 * the options, setOnData() and setOnError() of other callers change nothing:
 * the recorder keeps sending to the broadcast.
 */
export function ownCaptureCallbacks(callbacks: Required<UseAudioCaptureOptions> | null): void {
  callbacksOwned = callbacks !== null;
  if (callbacks) {
    currentOnData = callbacks.onData;
    currentOnError = callbacks.onError;
  }
}

export function useAudioCapture(options: UseAudioCaptureOptions = {}) {
  // Update callbacks so the currently-mounted component receives events
  if (options.onData && !callbacksOwned) currentOnData = options.onData;
  if (options.onError && !callbacksOwned) currentOnError = options.onError;

  // ─── Public methods ─────────────────────────────────────────────────────

  /**
   * Update the onData callback at runtime.
   * Use this to wire audio chunks to a new sink (e.g. streamSocket.send)
   * after the composable has already been created.
   */
  function setOnData(callback: AudioDataCallback | null): void {
    if (!callbacksOwned) currentOnData = callback;
  }

  /**
   * Update the onError callback at runtime.
   */
  function setOnError(callback: ((error: string) => void) | null): void {
    if (!callbacksOwned) currentOnError = callback;
  }

  /**
   * Change the encoder target. If a recorder is running it is restarted with
   * the new rate (fresh WebM header, <1 s gap — the relay's mksafe covers it,
   * same mechanism restartRecording() already uses for file recordings).
   */
  function setStreamBitsPerSecond(bitsPerSecond: number): void {
    if (bitsPerSecond === streamBitsPerSecond.value) return;
    streamBitsPerSecond.value = bitsPerSecond;
    if (isRecording.value) {
      console.log('[AudioCapture] Encoder target →', bitsPerSecond, 'bps; restarting recorder');
      restartRecording();
    }
  }

  function setInputVolume(volume: number): void {
    // The Studio and On Air faders go 50..400 %; RecordingPage's goes 0..200 %.
    inputVolume.value = Math.max(0, Math.min(4, volume));
    if (gainNode) {
      gainNode.gain.value = inputVolume.value;
    }
  }

  /**
   * Map raw device descriptors to our AudioDevice shape. Virtual devices
   * such as BlackHole stay: a DJ program (e.g. Mixxx) sends its mix there.
   */
  function mapInputDevices(all: MediaDeviceInfo[]): AudioDevice[] {
    return all
      .filter((d) => d.kind === 'audioinput')
      .map((device, index) => ({
        deviceId: device.deviceId,
        label: device.label || `Audio Input ${index + 1}`,
      }));
  }

  /**
   * Full refresh: requests mic permission first so device labels are populated,
   * then enumerates. Use this once on entry (it may prompt the user).
   */
  async function refreshDevices(): Promise<void> {
    try {
      // Request permission first to get device labels. Processing off: with the
      // defaults the browser's auto gain control turns the default input's
      // system volume down (seen on BlackHole: 100 % → 44 %).
      const tempStream = await navigator.mediaDevices.getUserMedia({ audio: NO_PROCESSING });
      tempStream.getTracks().forEach((track) => track.stop());

      const allDevices = await navigator.mediaDevices.enumerateDevices();
      devices.value = mapInputDevices(allDevices);

      console.log('[AudioCapture] Found devices:', devices.value);
    } catch (e) {
      const msg = micError(e, 'Failed to list devices');
      error.value = msg;
      currentOnError?.(msg);
    }
  }

  /**
   * Lightweight refresh: enumerates devices without requesting a new stream.
   * Safe to call on a timer or `devicechange` event — labels persist once
   * permission has been granted, so this never re-prompts or disturbs an
   * active capture.
   */
  async function listDevices(): Promise<void> {
    try {
      const allDevices = await navigator.mediaDevices.enumerateDevices();
      devices.value = mapInputDevices(allDevices);
    } catch (e) {
      console.warn('[AudioCapture] listDevices failed:', e);
    }
  }

  async function captureDevice(deviceId: string): Promise<boolean> {
    stopCapture();
    error.value = null;

    if (!deviceId) {
      error.value = 'Please select an audio device';
      return false;
    }

    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: {
          deviceId: { exact: deviceId },
          ...NO_PROCESSING,
          sampleRate: 48000,
          channelCount: 2,
        },
      });

      // Set up audio processing chain with gain control
      setupAudioProcessing(stream);
      warnWhenDeviceEnds(stream);

      mediaStream.value = stream;
      selectedDeviceId.value = deviceId;
      isCapturing.value = true;

      console.log('[AudioCapture] Capturing from device:', deviceId);
      return true;
    } catch (e) {
      const msg = micError(e, 'Failed to capture audio');
      error.value = msg;
      currentOnError?.(msg);
      return false;
    }
  }

  // Set up audio processing chain with gain node
  function setupAudioProcessing(stream: MediaStream): void {
    // Clean up previous audio context
    cleanupAudioProcessing();

    audioContext = new AudioContext(audioContextOptionsForStream(stream));
    sourceNode = audioContext.createMediaStreamSource(stream);
    gainNode = audioContext.createGain();
    destinationNode = audioContext.createMediaStreamDestination();

    // Apply current volume
    gainNode.gain.value = inputVolume.value;

    // Connect: source -> gain -> destination (+ analyser tap, post-gain)
    sourceNode.connect(gainNode);
    gainNode.connect(destinationNode);

    const analyser = audioContext.createAnalyser();
    analyser.fftSize = 2048;
    analyser.smoothingTimeConstant = 0.7;
    gainNode.connect(analyser);
    analyserNode.value = analyser;

    // Use the processed stream for recording
    processedStream.value = destinationNode.stream;

    resumeAudioContext();
  }

  /**
   * The device's track ends when the input is unplugged or stops, or the
   * shared tab closes. The processed stream stays 'live' and the recorder
   * keeps sending silence, so tell the host while on air. The recorder keeps
   * running, so the recording keeps its timeline until a new input is picked.
   * A track the page stops itself (stopCapture) fires no 'ended'.
   */
  function warnWhenDeviceEnds(stream: MediaStream): void {
    for (const track of stream.getAudioTracks()) {
      track.addEventListener('ended', () => {
        if (mediaStream.value !== stream || !isRecording.value) return;
        if (stream.getAudioTracks().some((t) => t.readyState === 'live')) return;
        error.value = DEVICE_ENDED_MESSAGE;
        currentOnError?.(DEVICE_ENDED_MESSAGE);
      });
    }
  }

  /**
   * A context created without a user gesture (or after the await on
   * getUserMedia, on Safari) starts 'suspended'. The gain chain then produces
   * no audio, so the recorder sends nothing. Resume it; this only works from
   * a user gesture, so it is also called again at go-live.
   */
  function resumeAudioContext(): void {
    if (audioContext?.state !== 'suspended') return;
    audioContext.resume().catch((e) => {
      console.warn('[AudioCapture] AudioContext resume failed:', e);
    });
  }

  // Clean up audio processing nodes
  function cleanupAudioProcessing(): void {
    if (sourceNode) {
      sourceNode.disconnect();
      sourceNode = null;
    }
    if (gainNode) {
      gainNode.disconnect();
      gainNode = null;
    }
    if (analyserNode.value) {
      analyserNode.value.disconnect();
      analyserNode.value = null;
    }
    if (destinationNode) {
      destinationNode = null;
    }
    if (audioContext) {
      audioContext.close();
      audioContext = null;
    }
    processedStream.value = null;
  }

  async function captureScreenAudio(): Promise<boolean> {
    stopCapture();
    error.value = null;

    try {
      // getDisplayMedia requires video: true on most browsers
      const stream = await navigator.mediaDevices.getDisplayMedia({
        audio: {
          echoCancellation: false,
          noiseSuppression: false,
          autoGainControl: false,
          sampleRate: 48000,
          channelCount: 2,
        } as MediaTrackConstraints,
        video: true,
      });

      // Check for audio track
      const audioTracks = stream.getAudioTracks();
      if (audioTracks.length === 0) {
        stream.getTracks().forEach((track) => track.stop());
        error.value = 'No audio track. Make sure to check "Share audio" in the dialog.';
        return false;
      }

      // Stop video tracks - we only want audio
      stream.getVideoTracks().forEach((track) => track.stop());

      // Create audio-only stream
      const audioStream = new MediaStream(audioTracks);

      // Set up audio processing chain with gain control
      setupAudioProcessing(audioStream);
      warnWhenDeviceEnds(audioStream);

      mediaStream.value = audioStream;
      selectedDeviceId.value = 'screen';
      isCapturing.value = true;

      console.log('[AudioCapture] Capturing screen audio');
      return true;
    } catch (e) {
      if (e instanceof Error && e.name === 'NotAllowedError') {
        error.value = 'Permission denied. Please allow screen sharing with audio.';
      } else {
        error.value = e instanceof Error ? e.message : 'Failed to capture screen audio';
      }
      currentOnError?.(error.value);
      return false;
    }
  }

  function startRecording(): boolean {
    // Use processed stream (with gain) if available, otherwise raw stream
    const streamToRecord = processedStream.value || mediaStream.value;

    // Every failed start goes to onError too: a caller that ignores the
    // return value (a bitrate restart on air) must not hide it.
    if (!streamToRecord) {
      error.value = 'No audio source available';
      currentOnError?.(error.value);
      return false;
    }

    // The processed stream's track stays 'live' after the device is gone, so
    // check the device's own track.
    const sourceTracks = mediaStream.value?.getAudioTracks() ?? [];
    if (!sourceTracks.some((t) => t.readyState === 'live')) {
      error.value = DEVICE_ENDED_MESSAGE;
      currentOnError?.(error.value);
      return false;
    }

    const mimeType = streamRecordingMimeType();
    if (!mimeType) {
      error.value = BROWSER_UNSUPPORTED_MESSAGE;
      currentOnError?.(error.value);
      return false;
    }

    resumeAudioContext();

    try {
      const recorder = new MediaRecorder(streamToRecord, {
        mimeType,
        audioBitsPerSecond: streamBitsPerSecond.value,
      });
      mediaRecorder = recorder;
      let sentData = false;
      let first = true;

      recorder.ondataavailable = (event) => {
        if (event.data.size > 0 && currentOnData) {
          sentData = true;
          const blob = event.data;
          chunkReads = chunkReads
            .then(async () => {
              const buffer = await blob.arrayBuffer();
              currentOnData?.(buffer, first);
              first = false;
            })
            .catch((e) => console.error('[AudioCapture] Failed to read a chunk:', e));
        }
      };

      recorder.onerror = (e) => {
        console.error('[AudioCapture] Recorder error:', e);
        error.value = 'Recording error';
        currentOnError?.('Recording error');
      };

      // 250ms chunks for low latency
      recorder.start(250);
      isRecording.value = true;

      clearNoAudioTimer();
      noAudioTimer = setTimeout(() => {
        noAudioTimer = null;
        if (mediaRecorder !== recorder || sentData) return;
        console.error('[AudioCapture] Recorder sent no audio data');
        error.value = NO_AUDIO_DATA_MESSAGE;
        currentOnError?.(NO_AUDIO_DATA_MESSAGE);
      }, NO_AUDIO_DATA_MS);

      console.log('[AudioCapture] Recording started');
      return true;
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Failed to start recording';
      error.value = msg;
      currentOnError?.(msg);
      return false;
    }
  }

  function clearNoAudioTimer(): void {
    if (noAudioTimer) {
      clearTimeout(noAudioTimer);
      noAudioTimer = null;
    }
  }

  function stopRecording(): void {
    clearNoAudioTimer();
    if (mediaRecorder && mediaRecorder.state !== 'inactive') {
      mediaRecorder.stop();
      mediaRecorder = null;
    }
    isRecording.value = false;
    console.log('[AudioCapture] Recording stopped');
  }

  /**
   * Stop the recorder and wait until its last chunk went to onData. The
   * recorder sends that chunk after stop(), so a caller that closes the
   * socket right away loses it. Waits at most `timeoutMs`.
   */
  async function stopRecordingAndFlush(timeoutMs = 1000): Promise<void> {
    const recorder = mediaRecorder;
    const stopped =
      recorder && recorder.state !== 'inactive'
        ? new Promise<void>((resolve) =>
            recorder.addEventListener('stop', () => resolve(), { once: true })
          )
        : Promise.resolve();
    stopRecording();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<void>((resolve) => {
      timer = setTimeout(resolve, timeoutMs);
    });
    // The last dataavailable comes before 'stop', so chunkReads holds its read.
    await Promise.race([stopped.then(() => chunkReads), timeout]);
    clearTimeout(timer);
  }

  /**
   * Restart the MediaRecorder to get a fresh WebM container with proper EBML header.
   * Use this when starting a file recording to ensure the WebM is valid from the start.
   * The stream continues uninterrupted.
   */
  function restartRecording(): boolean {
    if (!mediaStream.value) {
      error.value = 'No audio source available';
      return false;
    }

    console.log('[AudioCapture] Restarting MediaRecorder for fresh WebM header');

    // Stop current recorder if active
    if (mediaRecorder && mediaRecorder.state !== 'inactive') {
      mediaRecorder.stop();
      mediaRecorder = null;
    }

    // Start a new recorder - this creates a new WebM container with proper header
    return startRecording();
  }

  function stopCapture(): void {
    stopRecording();
    cleanupAudioProcessing();

    if (mediaStream.value) {
      mediaStream.value.getTracks().forEach((track) => track.stop());
      mediaStream.value = null;
    }

    isCapturing.value = false;
    selectedDeviceId.value = '';
    // Auto/manual bitrate choices are per-broadcast — next show starts fresh.
    streamBitsPerSecond.value = STREAM_AUDIO_BITS_PER_SECOND;
    console.log('[AudioCapture] Capture stopped');
  }

  // NOTE: No onUnmounted hook — callers manage their own lifecycle.
  // This allows audio capture to survive route navigations
  // (e.g. FlowLive → FlowWaiting → FlowStreaming).
  // Call stopCapture() explicitly when done.

  return {
    devices,
    selectedDeviceId,
    isCapturing,
    isRecording,
    error,
    mediaStream,
    processedStream,
    analyserNode,
    inputVolume,
    streamBitsPerSecond,
    setStreamBitsPerSecond,
    setInputVolume,
    setOnData,
    setOnError,
    refreshDevices,
    listDevices,
    captureDevice,
    captureScreenAudio,
    resumeAudioContext,
    startRecording,
    stopRecording,
    stopRecordingAndFlush,
    restartRecording,
    stopCapture,
  };
}
