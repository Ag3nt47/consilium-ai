import { useLayoutEffect, useReducer, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { Dialog, EmptyState } from "../kit";
import type { PanelProps } from "../registry";
import { takePicture } from "./api";
import { emptyCapture, isSlip, nudge, paint, partOf, result, updateCapture, type Edit, type Part, type Point } from "./marks.mjs";

const TOOLS = [
  { kind: "cut", label: "Cut to", note: "Keeps only the part you draw around." },
  { kind: "cover", label: "Cover", note: "Paints the part black. It is gone from the picture, not only hidden." },
  { kind: "mark", label: "Mark", note: "Draws a red box around the part." },
] as const;
const sentence = (error: unknown) => (error instanceof Error ? error.message : String(error));
const place = (part: Part, width: number, height: number) => ({ left: `${(100 * part.x) / width}%`, top: `${(100 * part.y) / height}%`, width: `${(100 * part.width) / width}%`, height: `${(100 * part.height) / height}%` });

/** One picture with what was done to it. The mouse draws a part; so do the arrow keys and Enter. */
function Editor({ image, tool, edits, add }: { image: HTMLImageElement; tool: Edit["kind"]; edits: Edit[]; add: (edit: Edit) => void }) {
  const { naturalWidth: width, naturalHeight: height } = image;
  const box = useRef<HTMLDivElement>(null);
  const from = useRef<Point | null>(null);
  const [part, setPart] = useState<Part | null>(null);
  const { cut, painted } = result(edits, width, height);
  const point = (event: PointerEvent): Point => {
    const at = box.current!.getBoundingClientRect();
    return { x: ((event.clientX - at.left) / at.width) * width, y: ((event.clientY - at.top) / at.height) * height };
  };
  const done = (made: Part | null) => { if (made && !isSlip(made)) add({ kind: tool, part: made }); setPart(null); };
  const keys = (event: KeyboardEvent) => {
    if (event.key.startsWith("Arrow")) {
      event.preventDefault();
      setPart(nudge(part ?? { x: Math.round(width * 0.35), y: Math.round(height * 0.35), width: Math.round(width * 0.3), height: Math.round(height * 0.3) }, event.key, event.shiftKey, width, height));
    } else if (event.key === "Enter" && part) { event.preventDefault(); done(part); }
    else if (event.key === "Escape" && part) { event.preventDefault(); event.stopPropagation(); setPart(null); }
  };
  return (
    // An application of its own: the arrow keys move the part here instead of reading.
    <div ref={box} className="shot-stage" role="application" tabIndex={0} style={{ aspectRatio: `${width} / ${height}`, "--shape": width / height } as CSSProperties} onKeyDown={keys}
      aria-label={`Picture of the screen, ${width} by ${height}. Arrow keys place a part, with Shift they size it, Enter applies it.`}
      onPointerDown={(event) => { if (event.button) return; event.currentTarget.setPointerCapture(event.pointerId); from.current = point(event); }}
      onPointerMove={(event) => { if (from.current) setPart(partOf(from.current, point(event), width, height)); }}
      onPointerUp={(event) => { if (from.current) done(partOf(from.current, point(event), width, height)); from.current = null; }}
      onPointerCancel={() => { from.current = null; setPart(null); }}>
      <img src={image.src} alt="" draggable={false} />
      {painted.map((edit, at) => <i key={at} className={`shot-${edit.kind}`} style={place(edit.part, width, height)} />)}
      <i className="shot-cut" style={place(cut, width, height)} />
      {part && <i className="shot-part" style={place(part, width, height)} />}
      <span className="visually-hidden" role="status">{part ? `A part ${part.width} by ${part.height}, at ${part.x}, ${part.y}` : ""}</span>
    </div>
  );
}

async function finished(image: HTMLImageElement, edits: Edit[]): Promise<File> {
  const { naturalWidth: width, naturalHeight: height } = image;
  const canvas = document.createElement("canvas");
  const { cut } = result(edits, width, height);
  [canvas.width, canvas.height] = [cut.width, cut.height];
  const context = canvas.getContext("2d");
  if (!context) throw new Error("The picture could not be drawn.");
  paint(context, image, edits, width, height);
  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  if (!blob) throw new Error("The picture could not be made.");
  return new File([blob], `screen-${new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-")}.png`, { type: "image/png" });
}

export function ScreenShotPanel(props: PanelProps) {
  // A different conversation gets a new editor, even if we later return to the same chat.
  return <CaptureSession key={props.ctx.conversation} {...props} />;
}

function CaptureSession({ ctx, onClose }: PanelProps) {
  const [{ id, screens, chosen, note }, dispatch] = useReducer(updateCapture, emptyCapture);
  const image = screens[chosen]?.image;
  const edits = screens[chosen]?.edits ?? [];
  const [tool, setTool] = useState<Edit["kind"]>("cut");
  const [hide, setHide] = useState(true);
  const [wait, setWait] = useState(false);
  const [busy, setBusy] = useState("");
  const [problem, setProblem] = useState("");
  const alive = useRef(true);
  useLayoutEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  const take = async () => {
    setProblem("");
    try {
      if (wait) for (let left = 5; left && alive.current; left--) { setBusy(`Taking it in ${left}…`); await new Promise((go) => setTimeout(go, 1000)); }
      if (!alive.current) return;
      setBusy("Taking the picture…");
      const now = await takePicture({ hide });
      const read = await Promise.all(now.pictures.map(async (src) => { const image = new Image(); image.src = src; await image.decode(); return image; }));
      if (!alive.current) return;
      dispatch({ type: "capture", images: read, note: now.note });
    } catch (error) { setProblem(sentence(error)); }
    setBusy("");
  };
  const attach = async () => {
    if (!image || !ctx.conversation || !alive.current) return;
    setBusy("Adding it…");
    try {
      const file = await finished(image, edits);
      // The feature hub attaches to the current composer, which may have changed during encoding.
      if (!alive.current) return;
      await ctx.attachFiles([file]);
      if (alive.current) onClose();
    } catch (error) {
      if (!alive.current) return;
      setProblem(sentence(error));
      setBusy("");
    }
  };
  return (
    <Dialog title="Picture of the screen" size="full" className="shot" onClose={() => { alive.current = false; onClose(); }}
      note={image ? "Cut it and cover what is private. No AI has it until you send the message." : "Taken when you press the button, and kept only here until you add it to a message."}
      footer={<>
        <span className="shot-options">
          <label><input type="checkbox" checked={hide} onChange={(event) => setHide(event.target.checked)} /> Put Consilium away first</label>
          <label><input type="checkbox" checked={wait} onChange={(event) => setWait(event.target.checked)} /> Wait five seconds</label>
        </span>
        <button type="button" className={image ? "btn ghost" : "btn primary"} data-autofocus disabled={!!busy} onClick={() => void take()}>{image ? "Take another" : "Take the picture"}</button>
        {image && <button type="button" className="btn primary" disabled={!!busy || !ctx.conversation} title={ctx.conversation ? undefined : "Open a conversation first"} onClick={() => void attach()}>Add to the message</button>}
      </>}>
      {problem && <p className="kit-error" role="alert">{problem}</p>}
      {busy && <p className="kit-note" role="status">{busy}</p>}
      {image ? <>
        <div className="shot-tools" role="toolbar" aria-label="What a drawn part does">
          {TOOLS.map((one) => <button key={one.kind} type="button" className="btn small-btn" aria-pressed={tool === one.kind} title={one.note} onClick={() => setTool(one.kind)}>{one.label}</button>)}
          <button type="button" className="btn ghost small-btn" disabled={!edits.length} onClick={() => dispatch({ type: "undo" })}>Undo</button>
          {screens.length > 1 && screens.map((_, at) => <button key={at} type="button" className="btn ghost small-btn" aria-pressed={chosen === at} onClick={() => dispatch({ type: "select", at })}>Screen {at + 1}</button>)}
          <span className="kit-note">{TOOLS.find((one) => one.kind === tool)?.note}</span>
        </div>
        <div className="shot-room"><Editor key={`${id}-${chosen}`} image={image} tool={tool} edits={edits} add={(edit) => dispatch({ type: "add", edit })} /></div>
        {note && <p className="kit-note">{note}</p>}
      </> : !busy && <EmptyState title="No picture yet.">Consilium steps aside, takes the picture and comes back with it here.</EmptyState>}
    </Dialog>
  );
}
