// One way to make a video, for every card that makes one: each frame is drawn and encoded in its
// own time, so the video is smooth at any size on any computer, and the sound is rendered beside
// it rather than recorded. Used where the browser engine has WebCodecs.
import { brightness, FLASH_HEIGHT, FLASH_WIDTH, flashMeter, flashWarning } from "./flash-check.mjs";
import { stagedWriter, type MadeFile, type StagedWriter } from "./made-file";
import { VIDEO_SIZES, type VideoSize } from "./video-sizes";

export const VIDEO_FPS = 30;
export const VIDEO_STOPPED = "The video was stopped: the card was closed or replaced before it finished.";
const VIDEO_TYPES = ["video/webm;codecs=vp9,opus", "video/webm;codecs=vp8,opus", "video/webm", "video/mp4"];
const VP9 = (size: VideoSize) => (size === "4K" ? "vp09.00.51.08" : "vp09.00.41.08");
const H264 = (size: VideoSize) => (size === "4K" ? "avc1.640033" : "avc1.640028");
const BITRATE = (size: VideoSize) => (size === "4K" ? 32e6 : size === "1080p" ? 12e6 : 6e6);

const settings = (codec: string, size: VideoSize): VideoEncoderConfig => {
  const [width, height] = VIDEO_SIZES[size];
  return { codec, width, height, framerate: VIDEO_FPS, bitrate: BITRATE(size) };
};
const supports = async (config: VideoEncoderConfig) => Boolean((await VideoEncoder.isConfigSupported(config).catch(() => ({ supported: false }))).supported);

/**
 * How this engine should write the video. H.264 first: it plays everywhere and keeps to its rate.
 * WebKitGTK's VP9 encoder ignores the rate it is given, which made a detailed 4K film four times
 * the size asked for, all of it held in memory.
 */
async function videoConfig(size: VideoSize): Promise<VideoEncoderConfig | null> {
  for (const codec of [H264(size), VP9(size)]) {
    const config = settings(codec, size);
    if (await supports(config)) return config;
  }
  return null;
}

/** Whether this engine can encode a video of this size by itself. */
export async function canEncode(size: VideoSize): Promise<boolean> {
  if (typeof VideoEncoder === "undefined" || typeof AudioEncoder === "undefined") return false;
  return Boolean(await videoConfig(size));
}

/** How much of the file is gathered before it goes to disk. */
const DISK_PIECE = 6 * 1024 * 1024;
const AAC: AudioEncoderConfig = { codec: "mp4a.40.2", sampleRate: 48_000, numberOfChannels: 2, bitrate: 192_000 };
const OPUS: AudioEncoderConfig = { ...AAC, codec: "opus" };

/**
 * The file being written: MP4 for H.264, WebM for VP9, with the same steps. In the app it goes to
 * disk as it is made; in a browser it is kept in memory until it is downloaded.
 */
async function container(config: VideoEncoderConfig, sound: boolean, disk: StagedWriter | null) {
  const [width, height] = [config.width, config.height];
  if (config.codec.startsWith("avc1")) {
    const { Muxer, ArrayBufferTarget, StreamTarget } = await import("mp4-muxer");
    const memory = new ArrayBufferTarget();
    const target = disk ? new StreamTarget({ chunked: true, chunkSize: DISK_PIECE, onData: (bytes, position) => disk.write(bytes, position) }) : memory;
    const aac = Boolean((await AudioEncoder.isConfigSupported(AAC).catch(() => ({ supported: false }))).supported);
    const muxer = new Muxer({
      target, fastStart: disk ? false : "in-memory", video: { codec: "avc", width, height, frameRate: VIDEO_FPS },
      ...(sound ? { audio: { codec: aac ? "aac" as const : "opus" as const, sampleRate: 48_000, numberOfChannels: 2 } } : {}),
    });
    return { muxer, memory, voice: aac ? AAC : OPUS, type: "video/mp4", extension: "mp4" };
  }
  const { Muxer, ArrayBufferTarget, StreamTarget } = await import("webm-muxer");
  const memory = new ArrayBufferTarget();
  const target = disk ? new StreamTarget({ chunked: true, chunkSize: DISK_PIECE, onData: (bytes, position) => disk.write(bytes, position) }) : memory;
  const muxer = new Muxer({
    target, video: { codec: "V_VP9", width, height, frameRate: VIDEO_FPS },
    ...(sound ? { audio: { codec: "A_OPUS", sampleRate: 48_000, numberOfChannels: 2 } } : {}),
  });
  return { muxer, memory, voice: OPUS, type: "video/webm", extension: "webm" };
}

export interface VideoJob {
  canvas: HTMLCanvasElement;
  size: VideoSize;
  seconds: number;
  /** Draws the frame at a time, in seconds from the start, on the canvas. */
  frame(at: number): void;
  /** Puts every sound of the video on the board, or nothing at all when there is none. */
  sound?: (board: OfflineAudioContext, level: GainNode) => void;
  progress(done: number, of: number): void;
  /** False once the card is gone: the video is given up. */
  alive(): boolean;
}

export interface MadeVideo {
  file: MadeFile;
  extension: string;
  /** Said to the person when the video flashes faster than is safe; empty when it does not. */
  warning: string;
}

export async function encodeVideo({ canvas, size, seconds, frame, sound, progress, alive }: VideoJob): Promise<MadeVideo> {
  const config = await videoConfig(size);
  if (!config) throw new Error("This computer's browser engine cannot make a video of this size.");
  const disk = await stagedWriter();
  const { muxer, memory, voice: voiceConfig, type, extension } = await container(config, Boolean(sound), disk).catch((reason) => { disk?.discard(); throw reason; });
  const small = document.createElement("canvas");
  [small.width, small.height] = [FLASH_WIDTH, FLASH_HEIGHT];
  const look = small.getContext("2d", { willReadFrequently: true });
  if (look) look.imageSmoothingQuality = "high";
  const meter = flashMeter(VIDEO_FPS);
  let failed: unknown = null;
  const pictures = new VideoEncoder({ output: (chunk, meta) => muxer.addVideoChunk(chunk, meta), error: (reason) => { failed = reason; } });
  pictures.configure(config);
  try {
    // The sound goes first: a WebM is woven from both, and would hold every picture until its sound came.
    if (sound) {
      const board = new OfflineAudioContext(2, Math.ceil(48_000 * seconds), 48_000);
      const level = board.createGain();
      level.gain.value = 0.8;
      level.connect(board.destination);
      sound(board, level);
      const mixed = await board.startRendering();
      const voice = new AudioEncoder({ output: (chunk, meta) => muxer.addAudioChunk(chunk, meta), error: (reason) => { failed = reason; } });
      voice.configure(voiceConfig);
      const left = mixed.getChannelData(0), right = mixed.getChannelData(1);
      for (let at = 0; at < mixed.length; at += 4800) {
        const length = Math.min(4800, mixed.length - at);
        const both = new Float32Array(length * 2);
        both.set(left.subarray(at, at + length), 0);
        both.set(right.subarray(at, at + length), length);
        const sample = new AudioData({ format: "f32-planar", sampleRate: 48_000, numberOfFrames: length, numberOfChannels: 2, timestamp: Math.round((at / 48_000) * 1e6), data: both });
        voice.encode(sample);
        sample.close();
      }
      await voice.flush();
      voice.close();
    }
    const frames = Math.round(seconds * VIDEO_FPS);
    for (let index = 0; index < frames && alive(); index += 1) {
      const now = index / VIDEO_FPS;
      frame(now);
      const picture = new VideoFrame(canvas, { timestamp: Math.round(now * 1e6), duration: Math.round(1e6 / VIDEO_FPS) });
      pictures.encode(picture, { keyFrame: index % (VIDEO_FPS * 2) === 0 });
      picture.close();
      if (look) {
        look.fillRect(0, 0, FLASH_WIDTH, FLASH_HEIGHT);
        look.drawImage(canvas, 0, 0, FLASH_WIDTH, FLASH_HEIGHT);
        meter.add(brightness(look.getImageData(0, 0, FLASH_WIDTH, FLASH_HEIGHT).data));
      }
      if (failed) throw failed;
      await disk?.room();
      // Let the encoder catch up, and the page breathe.
      while (pictures.encodeQueueSize > 2) await new Promise((resolve) => window.setTimeout(resolve, 4));
      if (index % 5 === 0) { progress(index, frames); await new Promise((resolve) => window.setTimeout(resolve, 0)); }
    }
    if (!alive()) throw new Error(VIDEO_STOPPED);
    await pictures.flush();
    if (failed) throw failed;
    muxer.finalize();
    const file = disk ? await disk.finish() : new Blob([memory.buffer], { type });
    progress(frames, frames);
    return { file, extension, warning: flashWarning(meter.worst()) };
  } catch (reason) {
    disk?.discard();
    throw reason;
  } finally {
    if (pictures.state !== "closed") pictures.close();
  }
}

/**
 * The plain way, for an engine that cannot encode by itself: the screen is recorded while
 * `show` plays it. It is only as smooth as this computer can draw at that size.
 */
export async function recordScreen(canvas: HTMLCanvasElement, sound: MediaStream, size: VideoSize, show: () => Promise<void>): Promise<MadeVideo> {
  const type = VIDEO_TYPES.find((name) => MediaRecorder.isTypeSupported(name));
  if (!type) throw new Error("This computer's browser engine cannot record video.");
  const stream = new MediaStream([...canvas.captureStream(VIDEO_FPS).getVideoTracks(), ...sound.getAudioTracks()]);
  const recorder = new MediaRecorder(stream, { mimeType: type, videoBitsPerSecond: BITRATE(size) });
  const chunks: Blob[] = [];
  recorder.ondataavailable = (event) => { if (event.data.size) chunks.push(event.data); };
  const stopped = new Promise<void>((resolve) => { recorder.onstop = () => resolve(); });
  try {
    recorder.start(250);
    await show();
  } finally {
    if (recorder.state !== "inactive") recorder.stop();
    await stopped;
  }
  return { file: new Blob(chunks, { type }), extension: type.startsWith("video/mp4") ? "mp4" : "webm", warning: "" };
}
