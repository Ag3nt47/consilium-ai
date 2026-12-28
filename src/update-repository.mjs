/** Accept only a canonical GitHub owner/repository slug, matching the native setting. */
export function validRepository(repo) {
  if (typeof repo !== "string" || repo.length > 140) return false;
  const [owner, project, ...extra] = repo.split("/");
  return !extra.length && /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$/.test(owner)
    && !owner.includes("--") && !!project && /^[A-Za-z0-9._-]{1,100}$/.test(project)
    && project !== "." && project !== ".." && !/\.git$/i.test(project);
}
