export interface AttachmentFailure {
  path: string;
  error: string;
}

export interface AttachmentBatchResult<Attachment> {
  stale: boolean;
  attachments: Attachment[];
  failures: AttachmentFailure[];
}

export function attachPathBatch<Attachment>(
  paths: string[],
  attach: (path: string) => Promise<Attachment[]>,
  isCurrent: () => boolean,
): Promise<AttachmentBatchResult<Attachment>>;

export function attachmentFailureMessage(failures: AttachmentFailure[]): string | null;
