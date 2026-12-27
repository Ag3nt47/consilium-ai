import { useEffect, useRef, useState } from "react";
import { drawDrawing } from "./cel-draw.mjs";
import type { Drawing, DrawingsData } from "./genui.mjs";
import { PENCIL } from "./WidgetAnime";

/** One drawing on its own piece of paper. It moves a little by itself when a part of it sways. */
function Sheet({ data, drawing, cels, pencil, wide, moving }: { data: DrawingsData; drawing: Drawing; cels: Record<string, string>; pencil: boolean; wide: number; moving: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [x, y, width, height] = drawing.box;
  useEffect(() => {
    const element = canvas.current, pen = element?.getContext("2d");
    if (!element || !pen) return;
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    const sways = moving && drawing.parts.some((part) => part.sway) && !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let frame = 0, last = -1;
    const draw = (now: number) => {
      pen.setTransform(1, 0, 0, 1, 0, 0);
      pen.fillStyle = pencil ? PENCIL.paper : data.paper;
      pen.fillRect(0, 0, element.width, element.height);
      pen.scale(element.width / width, element.width / width);
      pen.translate(-x, -y);
      drawDrawing(pen, data, drawing, { cels, wind: 1 }, now, ...(pencil ? [PENCIL] : []));
    };
    // Twelve drawings a second.
    const tick = (now: number) => { const step = Math.floor(now / 83); if (step !== last) { last = step; draw(step / 12); } frame = requestAnimationFrame(tick); };
    // A film has dozens of drawings, and a browser engine keeps only so many pictures: one is made
    // as it comes into view and let go as it leaves. The frames would not stop by themselves.
    const observer = new IntersectionObserver((entries) => {
      cancelAnimationFrame(frame);
      if (!entries[entries.length - 1].isIntersecting) { element.width = 0; return; }
      element.width = Math.round(wide * ratio);
      element.height = Math.round((element.width * height) / width);
      draw(0);
      if (sways) frame = requestAnimationFrame(tick);
    }, { rootMargin: "300px" });
    observer.observe(element);
    return () => { observer.disconnect(); cancelAnimationFrame(frame); };
  }, [data, drawing, cels, pencil, wide, moving, x, y, width, height]);
  // Its size on the page never comes from the picture, which is not always there.
  const size = moving ? { width: `min(100%, ${wide}px, calc(min(62vh, 600px) * ${width / height}))` } : {};
  return <canvas ref={canvas} style={{ aspectRatio: `${width} / ${height}`, ...size }} />;
}

const PLAIN = {};

/** A sheet of drawings: all of them side by side, or one large with a choice for each part that has more than one drawing. */
export default function WidgetDrawings({ data }: { data: DrawingsData }) {
  const [pencil, setPencil] = useState(false);
  const [open, setOpen] = useState<string | null>(data.drawings.length === 1 ? data.drawings[0].id : null);
  const [cels, setCels] = useState<Record<string, string>>({});
  const drawing = data.drawings.find((each) => each.id === open);
  const show = (id: string | null) => { setOpen(id); setCels({}); };
  return (
    <div className="genui-drawings">
      {drawing ? (
        <figure className="genui-drawing-one">
          <Sheet data={data} drawing={drawing} cels={cels} pencil={pencil} wide={960} moving />
          <figcaption><b>{drawing.name}</b>{drawing.note && <span>{drawing.note}</span>}</figcaption>
        </figure>
      ) : (
        <ul className="genui-drawing-all" aria-label="Drawings">
          {data.drawings.map((each) => (
            <li key={each.id}>
              <button type="button" onClick={() => show(each.id)} aria-label={`Open ${each.name}`}><Sheet data={data} drawing={each} cels={PLAIN} pencil={pencil} wide={260} moving={false} /></button>
              <b>{each.name}</b>
            </li>
          ))}
        </ul>
      )}
      <div className="genui-model-row" role="group" aria-label="View">
        {drawing && data.drawings.length > 1 && <button type="button" className="btn small-btn" onClick={() => show(null)}>All drawings</button>}
        <button type="button" className="btn small-btn" aria-pressed={pencil} data-chat-hint="Show the drawings in pencil, without colour." onClick={() => setPencil(!pencil)}>Pencil</button>
        {drawing?.parts.filter((part) => part.cels && Object.keys(part.cels).length > 1).map((part) => (
          <label key={part.id} className="genui-drawing-cel">{part.id}
            <select value={cels[part.id] ?? part.shows} onChange={(event) => setCels({ ...cels, [part.id]: event.target.value })}>
              {Object.keys(part.cels ?? {}).map((cel) => <option key={cel} value={cel}>{cel}</option>)}
            </select>
          </label>
        ))}
        <span className="genui-model-facts">{data.drawings.length} drawing{data.drawings.length === 1 ? "" : "s"} · {Object.keys(data.palette).length} colours</span>
      </div>
      {data.note && <small>{data.note}</small>}
    </div>
  );
}
