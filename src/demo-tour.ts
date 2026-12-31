// What a demo that plays by itself is made of. Each one (demo-trex-script.ts, demo-anime-script.ts)
// is a scripted conversation, a full-screen card to open and one to close, and a tour: which
// message arrives at which words, and which of the pinned card's own buttons are pressed.
// DemoDirector.tsx plays any of them.

export interface ScriptLine { sender: string; text: string; minutes: number; to?: string[]; kind?: "message" | "system" }

/**
 * A press of one of the pinned card's own buttons, named by the words on it, and how long to watch
 * the result. `pin` pins another card first, by its `widget_id`. `whole` is the finished work shown
 * by itself: no caption is over it.
 */
export interface TourPress { press?: string; pin?: string; seconds: number; say?: string; voice?: number; whole?: boolean }
/**
 * One beat of the demo as it plays by itself: what the caption says (the video's voice reads the
 * same words), which line of the script arrives, and which buttons are pressed afterwards.
 * `voice` is how long those words take to say, so the demo never runs ahead of them.
 */
export interface TourBeat { id: string; say: string; voice: number; line: number; type?: boolean; pin?: string; presses?: TourPress[]; point?: string[]; listen?: boolean }
export interface TourCard { title: string; kicker: string; lines: string[]; say: string; voice: number }

export interface DemoTour {
  /** What the conversation is called, and the folder it says it works in. */
  title: string;
  workspace: string;
  prompt: string;
  script: () => ScriptLine[];
  /** The task board that goes with it: who took which step, and after which messages it was taken and done. */
  tasks: [string, string, number, number][];
  intro: TourCard;
  outro: TourCard;
  tour: TourBeat[];
}
