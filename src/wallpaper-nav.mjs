// Previous/Next stepping through Bing's wallpaper archive (today plus the seven days before it).

/** Oldest archive index Bing serves: index 0 is today, 7 is a week ago. */
export const BING_MAX_INDEX = 7;

/** Moves `index` one day older ("prev") or newer ("next"), staying inside the archive. */
export function stepWallpaperIndex(index, direction) {
  const current = Number.isInteger(index) ? Math.min(Math.max(index, 0), BING_MAX_INDEX) : 0;
  const next = direction === "prev" ? current + 1 : current - 1;
  return Math.min(Math.max(next, 0), BING_MAX_INDEX);
}

/** "Today", "Yesterday" or "N days ago". */
export function wallpaperDayLabel(index) {
  if (!index) return "Today";
  return index === 1 ? "Yesterday" : `${index} days ago`;
}

/** Turns Bing's "YYYYMMDD" start date into "Dec 12, 2026"; anything else is returned unchanged. */
export function formatBingDate(date) {
  const match = /^(\d{4})(\d{2})(\d{2})$/.exec(String(date ?? ""));
  if (!match) return String(date ?? "");
  const [, y, m, d] = match.map(Number);
  const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
  if (m < 1 || m > 12 || d < 1 || d > 31) return String(date);
  return `${months[m - 1]} ${d}, ${y}`;
}
