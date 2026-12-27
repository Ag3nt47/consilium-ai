// Kept apart from the 3D card, so the card's own code is only loaded when a model is shown.
export const VIDEO_SIZES = { "720p": [1280, 720], "1080p": [1920, 1080], "4K": [3840, 2160] } as const;
export type VideoSize = keyof typeof VIDEO_SIZES;
