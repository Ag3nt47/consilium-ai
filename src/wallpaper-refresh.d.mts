import type { DailyWallpaper } from "./api";

type Image = DailyWallpaper | null;
export function keepWallpaper(current: Image, next: Image): Image;
export function watchWallpaper(load: () => Promise<Image>, show: (next: Image) => void): () => void;
