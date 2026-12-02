import { useCallback, useEffect, useRef, useState } from "react";
import {
  getTranscriptionStatus,
  installTranscriptionModel,
  type TranscriptionStatus,
} from "./transcription";

export function useLocalDictation(enabled: boolean) {
  const [status, setStatus] = useState<TranscriptionStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [installing, setInstalling] = useState(false);
  const [revision, setRevision] = useState(0);
  const alive = useRef(false);
  const installBusy = useRef(false);
  const checks = useRef(0);

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  useEffect(() => {
    if (!enabled) return;
    const generation = ++checks.current;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const active = () => !disposed && generation === checks.current;

    async function refresh() {
      let downloading = false;
      try {
        const next = await getTranscriptionStatus();
        if (!active()) return;
        downloading = next.downloading;
        setStatus(next);
        setError(null);
      } catch (cause) {
        if (!active()) return;
        setError(cause instanceof Error ? cause.message : String(cause));
      }
      if (active() && (downloading || installing)) {
        timer = setTimeout(() => { void refresh(); }, 800);
      }
    }

    void refresh();
    return () => {
      disposed = true;
      if (timer !== undefined) clearTimeout(timer);
    };
  }, [enabled, installing, revision]);

  // Status polling must not clear a stopped recorder's failure.
  const fail = useCallback((message: string) => {
    if (!alive.current) return;
    ++checks.current;
    setFailure(message);
  }, []);

  const retry = useCallback(() => {
    if (!alive.current || installBusy.current) return;
    ++checks.current;
    // Revalidate the model before another recorder can start.
    setStatus(null);
    setError(null);
    setFailure(null);
    setRevision((value) => value + 1);
  }, []);

  async function install() {
    if (!enabled || installBusy.current || status?.installed) return;
    installBusy.current = true;
    ++checks.current;
    setInstalling(true);
    setError(null);
    setFailure(null);
    try {
      const next = await installTranscriptionModel();
      if (alive.current) setStatus(next);
    } catch (cause) {
      if (alive.current) {
        setFailure(cause instanceof Error ? cause.message : String(cause));
      }
    } finally {
      installBusy.current = false;
      ++checks.current;
      if (alive.current) {
        setInstalling(false);
        setRevision((value) => value + 1);
      }
    }
  }

  return {
    status,
    error: failure ?? error,
    ready: enabled &&
      !installing &&
      status?.installed === true &&
      !status.downloading &&
      error === null &&
      failure === null,
    busy: installing || status?.downloading === true,
    fail,
    install,
    retry,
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
        <button type="button" onClick={dictation.retry}>Try again</button>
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
