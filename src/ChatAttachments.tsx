import { useEffect, useRef, useState } from "react";
import { api, type Attachment, type AttachmentPreview } from "./api";

function fileSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

function icon(kind: string): string {
  if (kind === "image") return "▧";
  if (kind === "pdf") return "PDF";
  if (kind === "text") return "▤";
  return "◇";
}

function AttachmentCard({ conversation, attachment, onError }: {
  conversation: string;
  attachment: Attachment;
  onError: (error: string) => void;
}) {
  const card = useRef<HTMLDivElement>(null);
  const [preview, setPreview] = useState<AttachmentPreview | null>(null);
  const [loading, setLoading] = useState(false);
  const [expanded, setExpanded] = useState(attachment.kind === "image");
  const [previewError, setPreviewError] = useState("");

  const load = async () => {
    if (preview || loading || previewError) return;
    setLoading(true);
    try {
      setPreview(await api.previewAttachment(conversation, attachment));
    } catch (error) {
      setPreviewError(String(error));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (attachment.kind !== "image" || preview || loading || previewError) return;
    const element = card.current;
    if (!element || !("IntersectionObserver" in window)) {
      void load();
      return;
    }
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        observer.disconnect();
        void load();
      }
    }, { rootMargin: "400px" });
    observer.observe(element);
    return () => observer.disconnect();
  // The attachment path is its durable identity; state resets when the keyed card changes.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attachment.kind, attachment.path]);

  const toggleText = () => {
    const next = !expanded;
    setExpanded(next);
    if (next) void load();
  };
  const open = () => void api.openAttachment(conversation, attachment).catch((error) => onError(String(error)));

  return (
    <div ref={card} className={`chat-attachment-card attachment-${attachment.kind}`}>
      <div className="chat-card-expansion" data-open={attachment.kind === "image" && expanded && preview?.kind === "image" ? "true" : "false"}>
        <div className="chat-card-expansion-inner">
          {attachment.kind === "image" && preview?.kind === "image" && (
            <button type="button" className="chat-image-preview" onClick={open} title={`Open ${attachment.name}`}>
              <img src={preview.content} alt={attachment.name} loading="lazy" />
            </button>
          )}
        </div>
      </div>
      <div className="chat-attachment-head">
        <span className="chat-attachment-icon" aria-hidden="true">{icon(attachment.kind)}</span>
        <span className="chat-attachment-name" title={attachment.name}>{attachment.name}</span>
        <small>{fileSize(attachment.size)}</small>
        {attachment.kind === "text" && (
          <button type="button" className="btn small-btn" data-chat-expands onClick={toggleText}>{expanded ? "Hide" : "Preview"}</button>
        )}
        <button type="button" className="btn small-btn" onClick={open}>Open</button>
      </div>
      {loading && <div className="chat-attachment-note" role="status">Loading preview…</div>}
      {previewError && <div className="chat-attachment-note">{previewError}</div>}
      <div className="chat-card-expansion" data-open={attachment.kind === "text" && expanded && preview?.kind === "text" ? "true" : "false"}>
        <div className="chat-card-expansion-inner">
          {attachment.kind === "text" && preview?.kind === "text" && (
            <pre className="chat-document-preview">{preview.content}</pre>
          )}
        </div>
      </div>
    </div>
  );
}

export function ChatAttachments({ conversation, attachments, onError }: {
  conversation: string;
  attachments: Attachment[];
  onError: (error: string) => void;
}) {
  return (
    <div className="attachments generative-attachments">
      {attachments.map((attachment) => (
        <AttachmentCard key={attachment.path} conversation={conversation} attachment={attachment} onError={onError} />
      ))}
    </div>
  );
}
