export function measuredMeterCadence(reduced: boolean, live: boolean): {
  continuous: boolean;
  sampled: boolean;
};

export function runMeterDrawing(options: {
  draw: (time: number) => void;
  continuous: boolean;
  sampled: boolean;
  requestFrame?: (callback: FrameRequestCallback) => number;
  cancelFrame?: (id: number) => void;
  setTimer?: (callback: () => void) => number;
  clearTimer?: (id: number) => void;
  now?: () => number;
}): () => void;
