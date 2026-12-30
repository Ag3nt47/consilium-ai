// What a check of an evidence pack means, in words that promise no more than it shows.

export function findingsText(findings) {
  const parts = [["serious", "serious"], ["warning", "warnings"], ["note", "notes"]].filter(([id]) => findings[id]).map(([id, many]) => `${findings[id]} ${findings[id] === 1 ? id : many}`);
  return parts.length ? parts.join(", ") : "No findings";
}

/** A pack that is whole but signed by another key is not an error, and not a confirmation either. */
export function checkedText(checked) {
  if (!checked.good) return { tone: "bad", text: "Not as it was signed", note: "Do not rely on it. Something was changed, added or taken out after it was made." };
  if (checked.ours) return { tone: "good", text: "Unchanged, signed here", note: "Every file is as this Consilium wrote it." };
  return { tone: "warn", text: "Unchanged, signed by another key", note: "Every file is as it was signed. Compare the fingerprint with the one shown in the Consilium that made it: anybody can sign with a key of their own." };
}

/** Groups of four, so that two people can compare it aloud. */
export const grouped = (fingerprint) => fingerprint.match(/.{1,4}/g)?.join(" ") ?? "";
