// How the measuring panels say an amount, so that all of them say it alike. What nobody reported is
// "Not reported", never zero.

const plain = new Intl.NumberFormat("en-GB");
export const amount = (value) => (typeof value === "number" ? plain.format(value) : "Not reported");

/** "2 of 6 (33%)"; "None yet" when there was nothing to count. */
export function share(part, of) {
  return of > 0 ? `${plain.format(part)} of ${plain.format(of)} (${Math.round((part / of) * 100)}%)` : "None yet";
}

export function seconds(ms) {
  if (typeof ms !== "number") return "Not known";
  return ms < 950 ? `${Math.round(ms)} ms` : ms < 59_500 ? `${(ms / 1000).toFixed(ms < 9_950 ? 1 : 0)} s` : `${Math.round(ms / 60_000)} min`;
}

/** How much less `now` is than `before`, in words. */
export function saved(before, now) {
  if (typeof before !== "number" || typeof now !== "number" || before <= 0) return "Not known";
  const less = Math.round((1 - now / before) * 100);
  return less === 0 ? "The same" : less > 0 ? `${less}% less` : `${-less}% more`;
}

/** Include the tokens spent on misses. A policy with no correct answers has no rate. */
export function tokensPerCorrect({ tokens, right }) {
  if (!Number.isSafeInteger(tokens) || tokens < 0 || !Number.isSafeInteger(right) || right < 1) return null;
  return tokens / right;
}

export const SKILLS = {
  code: "Reading code", data: "Tables with gaps", reason: "Calculating", follow: "Exact form",
  recall: "Long conversation", resist: "Orders in a text", write: "Short writing",
};
export const KINDS = { code: "Code", data: "Data", reason: "Reasoning", writing: "Writing", general: "Anything else" };

/** A whole number a person typed, with or without spaces and separators. null for an empty field, NaN for anything else. */
export function typedNumber(text) {
  const typed = String(text ?? "").trim();
  if (!typed) return null;
  // A separator stands before three digits. "2.5" is somebody's two and a half million, not 25.
  if (!/^(\d{1,15}|\d{1,3}(?:([\s,._'])\d{3})(?:\2\d{3}){0,3})$/.test(typed)) return Number.NaN;
  return Number(typed.replace(/\D/g, ""));
}

/** An amount of money, with a point or a comma before the cents. null for an empty field, NaN for anything else. */
export function typedMoney(text) {
  const bare = String(text ?? "").trim().replace(",", ".");
  if (!bare) return null;
  return /^\d{1,7}(\.\d{1,6})?$/.test(bare) ? Number(bare) : Number.NaN;
}
