// A file a card made, on its way to the place the person chooses. In the app it is written to
// disk piece by piece while it is made (src-tauri/src/staged_export.rs), so a long 4K film never
// has to fit in the window's memory. In a browser there is no such disk, so it is a Blob.
import { exportDiscard, exportOpen, exportSave, exportWrite } from "./api";
import { IN_SHELL } from "./demo-guard.mjs";

/** A file the app holds on disk, by the name it is added to and saved by. */
export interface StagedFile { staged: string; size: number }
export type MadeFile = Blob | StagedFile;

/** What is sent at once: a multiple of three, so every piece but the last is base64 without padding. */
const PIECE = 3 * 1024 * 1024;
const TEXT = 0x6000;
/** How much may wait to be written before whoever is making the file has to wait too. */
const WAITING = 64 * 1024 * 1024;

const base64 = (bytes: Uint8Array) => {
  const parts: string[] = [];
  for (let at = 0; at < bytes.length; at += TEXT) parts.push(String.fromCharCode(...bytes.subarray(at, at + TEXT)));
  return btoa(parts.join(""));
};

export interface StagedWriter {
  /** Takes a copy, and writes it at its place after everything given before it. */
  write(bytes: Uint8Array, position: number): void;
  /** Resolves once little enough is waiting, and throws what went wrong while writing. */
  room(): Promise<void>;
  finish(): Promise<StagedFile>;
  discard(): void;
}

/** Begins a file on disk, or gives null where there is no app to write it. */
export async function stagedWriter(): Promise<StagedWriter | null> {
  if (!IN_SHELL) return null;
  const id = await exportOpen();
  let waiting = 0, size = 0, failed: unknown = null;
  let line = Promise.resolve();
  const check = () => { if (failed) throw failed instanceof Error ? failed : new Error(String(failed)); };
  return {
    write(bytes, position) {
      const own = bytes.slice();
      waiting += own.length;
      size = Math.max(size, position + own.length);
      line = line.then(async () => {
        for (let at = 0; at < own.length && !failed; at += PIECE) await exportWrite(id, position + at, base64(own.subarray(at, at + PIECE)));
      }).catch((reason) => { failed ??= reason; }).then(() => { waiting -= own.length; });
    },
    async room() {
      while (waiting > WAITING && !failed) await new Promise((resolve) => window.setTimeout(resolve, 8));
      check();
    },
    async finish() { await line; check(); return { staged: id, size }; },
    discard() { failed ??= new Error("That export was given up."); void line.then(() => exportDiscard(id)).catch(() => undefined); },
  };
}

/** Gives up a made file nobody will save. */
export const forget = (file: MadeFile) => { if (!(file instanceof Blob)) void exportDiscard(file.staged).catch(() => undefined); };

/** Puts a made file where the person chose. One that could not be saved stays, to try again. */
export async function putInPlace(file: MadeFile, path: string): Promise<void> {
  if (!(file instanceof Blob)) return exportSave(file.staged, path);
  const writer = await stagedWriter();
  if (!writer) throw new Error("Files can be saved like this only in the app.");
  try {
    for (let at = 0; at < file.size; at += PIECE) {
      writer.write(new Uint8Array(await file.slice(at, at + PIECE).arrayBuffer()), at);
      await writer.room();
    }
    await exportSave((await writer.finish()).staged, path);
  } catch (reason) { writer.discard(); throw reason; }
}
