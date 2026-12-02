import { useEffect, useRef, useState } from "react";
import {
  getTranscriptionStatus,
  installTranscriptionModel,
  type TranscriptionStatus,
} from "./transcription";

export function useLocalDictation(enabled: boolean) {
  const [status, setStatus] = useState<TranscriptionStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [installing, setInstalling] = useState(false);
  const [revision, setRevision] = useState(0);
  const alive = useRef(false);
  const installBusy = useRef(false);

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  useEffect(() => {
    if (!enabled) return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    async function refresh() {
      let downloading = false;
      try {
        const next = await getTranscriptionStatus();
        if (disposed) return;
        downloading = next.downloading;
        setStatus(next);
        setError(null);
      } catch (cause) {
        if (disposed) return;
        setError(cause instanceof Error ? cause.message : String(cause));
      }
      if (!disposed && (downloading || installing)) {
        timer = setTimeout(() => { void refresh(); }, 800);
      }
    }

    void refresh();
    return () => {
      disposed = true;
      if (timer !== undefined) clearTimeout(timer);
    };
  }, [enabled, installing, revision]);

  async function install() {
    if (!enabled || installBusy.current || status?.installed) return;
    installBusy.current = true;
    setInstalling(true);
    setError(null);
    try {
      const next = await installTranscriptionModel();
      if (alive.current) setStatus(next);
    } catch (cause) {
      if (alive.current) {
        setError(cause instanceof Error ? cause.message : String(cause));
      }
    } finally {
      installBusy.current = false;
      if (alive.current) setInstalling(false);
    }
  }

  return {
    status,
    error,
    ready: enabled && status?.installed === true && error === null,
    busy: installing || status?.downloading === true,
    install,
    retry: () => setRevision((value) => value + 1),
  };
}

export function LocalDictationStatus({
  dictation,
  heard,
}: {
  dictation: ReturnType<typeof useLocalDictation>;
  heard: string;
}) {
  if (dictation.error) {
    return (
      <span className="voice-heard" role="status">
        Local dictation: {dictation.error}{" "}
        <button type="button" onClick={dictation.retry}>Check again</button>
      </span>
    );
  }

  if (dictation.ready) {
    return (
      <span className="voice-heard">
        {heard || 'Listening. Speak, then pause to send. Start commands with "Consilium".'}
      </span>
    );
  }

  if (dictation.busy) {
    const downloaded = dictation.status?.downloaded_bytes ?? 0;
    const total = dictation.status?.total_bytes ?? 0;
    const progress = total > 0
      ? ` ${(downloaded / 1048576).toFixed(1)} of ${(total / 1048576).toFixed(1)} MB.`
      : "";
    return (
      <span className="voice-heard" role="status">
        Downloading local speech model.{progress}
      </span>
    );
  }

  if (!dictation.status) {
    return <span className="voice-heard" role="status">Checking local dictation.</span>;
  }

  return (
    <span className="voice-heard">
      Set up local dictation once. Audio is transcribed on this computer.{" "}
      <button type="button" onClick={() => { void dictation.install(); }}>
        Download local speech model
      </button>
    </span>
  );
}
