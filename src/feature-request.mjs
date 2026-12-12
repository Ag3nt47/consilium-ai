// Turns the compact Add Button/Feature dialog into an ordinary council request. Keeping this
// outside React makes the exact scope and permission wording easy to test.

export const FEATURE_NAME_MAX = 100;
export const FEATURE_DESCRIPTION_MAX = 4000;

function clean(value, limit, oneLine = false) {
  const text = String(value ?? "").replace(/\0/g, "").replace(/\r\n?/g, "\n").trim();
  return (oneLine ? text.replace(/\s+/g, " ") : text).slice(0, limit).trim();
}

export function buildFeatureRequest(name, description) {
  const cleanName = clean(name, FEATURE_NAME_MAX, true);
  const cleanDescription = clean(description, FEATURE_DESCRIPTION_MAX);
  if (!cleanName || !cleanDescription) throw new Error("Add both a name and description.");
  return [
    "Add Button/Feature request from the human:",
    `Name: ${cleanName}`,
    "Description:",
    cleanDescription,
    "",
    "Please inspect the current app before proposing the implementation. Add this request to the shared task board, agree on one owner and affected files, implement it in an isolated worktree, test the relevant user flow, and use the normal review and CI process before integration. This request does not bypass the council's permission, security, installation, or release rules.",
  ].join("\n");
}
