/**
 * Attach selected paths one at a time. A failed path does not prevent later
 * paths from being tried, and results stay in the user's selection order.
 *
 * @template Attachment
 * @param {string[]} paths
 * @param {(path: string) => Promise<Attachment[]>} attach
 * @param {() => boolean} isCurrent
 * @returns {Promise<{
 *   stale: boolean,
 *   attachments: Attachment[],
 *   failures: Array<{ path: string, error: string }>,
 * }>}
 */
export async function attachPathBatch(paths, attach, isCurrent) {
  const attachments = [];
  const failures = [];

  for (const path of paths) {
    if (!isCurrent()) return { stale: true, attachments, failures };
    try {
      attachments.push(...await attach(path));
    } catch (error) {
      failures.push({ path, error: error instanceof Error ? error.message : String(error) });
    }
    if (!isCurrent()) return { stale: true, attachments, failures };
  }

  return { stale: false, attachments, failures };
}

function fileName(path) {
  return String(path).split(/[\\/]/).filter(Boolean).at(-1) || "file";
}

/** @param {Array<{ path: string, error: string }>} failures */
export function attachmentFailureMessage(failures) {
  if (!failures.length) return null;
  const details = failures.map(({ path, error }) => `${fileName(path)}: ${error}`);
  return failures.length === 1
    ? `Couldn't attach ${details[0]}`
    : `Couldn't attach ${failures.length} files: ${details.join("; ")}`;
}
