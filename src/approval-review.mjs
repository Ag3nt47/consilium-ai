// Re-read the same approval, including its exact content, before using the existing card action.
// A list position alone is unsafe because the inbox refreshes while the dialog is open.
export function commandIsCurrent(waiting, conversation, item) {
  return item.kind === "command" && sameLocalBox(waiting, conversation, item);
}

export function toolIsCurrent(waiting, conversation, item) {
  return item.kind === "tool" && !!item.label && !!item.text && sameLocalBox(waiting, conversation, item);
}

function sameLocalBox(waiting, conversation, item) {
  if (!waiting || item.linked !== false) return false;
  const groups = waiting.groups.filter((group) => group.conversation === conversation);
  if (groups.length !== 1) return false;
  const matches = groups[0].items.filter((entry) =>
    entry.kind === item.kind && entry.event === item.event && entry.index === item.index);
  if (matches.length !== 1) return false;
  const current = matches[0];
  return current.text === item.text && current.ts === item.ts && current.label === item.label
    && current.risk === item.risk && current.sender === item.sender && current.linked === false;
}

export function jobIsCurrent(view, job) {
  if (!view) return false;
  const matches = view.jobs.filter((entry) => entry.id === job.id);
  if (matches.length !== 1) return false;
  const current = matches[0];
  return ["project", "title", "state", "base", "commit", "added", "ended", "tries", "conversation", "checks", "files", "why"]
    .every((field) => current[field] === job[field])
    && current.review?.by === job.review?.by && current.review?.passed === job.review?.passed
    && current.review?.said === job.review?.said;
}

// A truncated preview cannot be compared in full and cannot authorize a merge.
export function patchIsComplete(changes) {
  return !!changes && changes.cut === false && changes.patch.startsWith("diff --git ")
    && !/^(?:Binary files .* differ|GIT binary patch)$/m.test(changes.patch);
}

export async function verifyMerge(job, changes, readJobList, readPatch) {
  if (job.state !== "ready" || !patchIsComplete(changes)) return false;
  if (!jobIsCurrent(await readJobList(), job)) return false;
  const latest = await readPatch(job.id);
  return patchIsComplete(latest) && latest.patch === changes.patch;
}
