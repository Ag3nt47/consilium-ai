// A review is read-only. Only the owner of the proposal can ask for a merge, by
// its existing run ID, and the engine still requires approval on a separate card.
export function diffProblem(diff) {
  if (!diff || diff.cut !== false) return "The preview is incomplete. Inspect the full branch before requesting a merge.";
  if (!diff.patch.startsWith("diff --git ")) return "There is no readable Git diff to review.";
  if (/^(?:Binary files |GIT binary patch$)/m.test(diff.patch)) return "The patch contains binary changes. Inspect those files on the branch first.";
  return "";
}

export async function requestReviewedMerge(reviewed, read, request) {
  const problem = diffProblem(reviewed);
  if (problem) throw new Error(problem);
  const latest = await read();
  if (diffProblem(latest) || latest.patch !== reviewed.patch) throw new Error("The patch changed. Close this window and review the latest diff.");
  return request();
}
