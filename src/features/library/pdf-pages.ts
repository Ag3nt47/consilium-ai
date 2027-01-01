import { getDocument, GlobalWorkerOptions } from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";

GlobalWorkerOptions.workerSrc = workerUrl;

/** Extract text only. No viewer, remote file URL, JavaScript actions or rendered page. */
export async function pdfPages(data: Uint8Array, signal: AbortSignal): Promise<string[]> {
  signal.throwIfAborted();
  const task = getDocument({
    data, useWorkerFetch: false, useWasm: false, disableFontFace: true, useSystemFonts: false,
    stopAtErrors: true, maxImageSize: 0, enableXfa: false,
  });
  let closed: Promise<void> | undefined;
  const close = () => { closed ??= task.destroy().catch(() => {}); };
  signal.addEventListener("abort", close, { once: true });
  try {
    const doc = await task.promise;
    if (doc.numPages > 300) throw Error("Choose a PDF of at most 300 pages.");
    let total = 0;
    const pages: string[] = [];
    for (let i = 1; i <= doc.numPages; i++) {
      signal.throwIfAborted();
      const page = await doc.getPage(i);
      const stream = page.streamTextContent().getReader();
      const chunks: string[] = [];
      try {
        while (true) {
          signal.throwIfAborted();
          const next = await stream.read();
          if (next.done) break;
          for (const item of next.value.items) {
            if (!("str" in item)) continue;
            total += item.str.length + 1;
            if (total > 1_000_000) throw Error("PDF text exceeds one million characters.");
            chunks.push(item.str);
          }
        }
      } finally {
        await stream.cancel().catch(() => {});
        page.cleanup();
      }
      pages.push(chunks.join(" "));
    }
    return pages;
  } finally {
    signal.removeEventListener("abort", close);
    close();
    await closed;
  }
}
