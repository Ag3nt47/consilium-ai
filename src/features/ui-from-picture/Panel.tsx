import { useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, Dialog, EmptyState, Section, Tabs } from "../kit";
import type { FeatureContext, PanelProps } from "../registry";
import { attach, load, preview, send } from "./api";
import { buildRequest, fixRequest, lockedPage, moved, screens, type Mark, type Screen } from "./screen.mjs";

type View = "over" | "beside" | "difference";
const MOST = 12 * 1024 * 1024;

export function Panel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("ui_from_picture");
  const conversation = ctx.conversation;
  const { data, error, refresh } = useEngine(() => (conversation ? load({ id: conversation }) : Promise.resolve([])), undefined, [conversation, ctx.busy]);
  const all = useMemo(() => screens(data ?? []), [data]);
  const [chosen, setChosen] = useState("");
  const [fresh, setFresh] = useState(false);
  const screen = all.find((one) => one.picture.path === chosen) ?? all[0];
  return (
    <Dialog title="Build a screen from a picture" size="wide" onClose={onClose} note="An AI writes the page. Here you see how close it came, and tell it what still differs.">
      {!on && <CapabilitySwitch id="ui_from_picture" />}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {on && data && (!conversation ? <EmptyState title="Open a conversation first.">The picture and the pages belong to it.</EmptyState> : <>
        {screen && !fresh ? <>
          <div className="kit-row">
            {all.length > 1 && <label className="screen-field"><span>Picture</span><select value={screen.picture.path} onChange={(event) => setChosen(event.target.value)}>{all.map((one) => <option key={one.picture.path} value={one.picture.path}>{one.picture.name}</option>)}</select></label>}
            <button type="button" className="btn ghost" onClick={() => setFresh(true)}>Start with another picture</button>
          </div>
          <Compare key={screen.picture.path} ctx={ctx} conversation={conversation} screen={screen} refresh={refresh} />
        </> : <Start ctx={ctx} conversation={conversation} back={screen ? () => setFresh(false) : undefined} onSent={() => { setFresh(false); setChosen(""); void refresh(); }} />}
      </>)}
    </Dialog>
  );
}

function Who({ ctx, value, onChange }: { ctx: FeatureContext; value: string; onChange: (id: string) => void }) {
  return <label className="screen-field"><span>Ask</span><select value={value} onChange={(event) => onChange(event.target.value)}>{ctx.members.map((member) => <option key={member.id} value={member.id}>{member.name}</option>)}</select></label>;
}

function Start({ ctx, conversation, back, onSent }: { ctx: FeatureContext; conversation: string; back?: () => void; onSent: () => void }) {
  const [picture, setPicture] = useState<{ file: File; url: string; width: number; height: number } | null>(null);
  const [scale, setScale] = useState(1), [notes, setNotes] = useState(""), [who, setWho] = useState(ctx.members[0]?.id ?? "");
  const [error, setError] = useState(""), [busy, setBusy] = useState(false);
  const take = async (file: File | undefined | null) => {
    if (!file) return;
    setError("");
    if (!/^image\/(png|jpeg|webp|gif|bmp)$/.test(file.type)) return setError("Choose a PNG, JPEG, WebP, GIF or BMP picture.");
    if (file.size > MOST) return setError("The picture is larger than 12 MB. Save a smaller one.");
    const url = await new Promise<string>((done, fail) => { const read = new FileReader(); read.onload = () => done(String(read.result)); read.onerror = () => fail(read.error); read.readAsDataURL(file); }).catch(() => "");
    const image = new Image();
    image.onload = () => setPicture({ file, url, width: image.naturalWidth, height: image.naturalHeight });
    image.onerror = () => setError("The picture could not be read.");
    image.src = url;
  };
  const go = async () => {
    if (!picture) return;
    setBusy(true); setError("");
    try {
      const saved = await attach({ id: conversation, name: picture.file.name || "screen.png", data: [...new Uint8Array(await picture.file.arrayBuffer())] });
      await send({ id: conversation, text: buildRequest({ ...picture, scale, notes }), targets: [who], rounds: 1, interrupt: false, attachments: [saved] });
      ctx.toast("The picture is sent. The page appears here when it is written.");
      onSent();
    } catch (reason) { setError(sentence(reason)); } finally { setBusy(false); }
  };
  return (
    <Section title="The picture">
      <div className="screen-drop" onPaste={(event) => void take(event.clipboardData.files[0])} onDragOver={(event) => event.preventDefault()} onDrop={(event) => { event.preventDefault(); void take(event.dataTransfer.files[0]); }}>
        {picture ? <img src={picture.url} alt="The picture to rebuild" /> : <p>Choose a screenshot or a mock-up, or drop one here.</p>}
        <label className="btn ghost screen-choose">{picture ? "Choose another" : "Choose a picture"}<input type="file" className="visually-hidden" accept="image/png,image/jpeg,image/webp,image/gif,image/bmp" onChange={(event) => void take(event.target.files?.[0])} /></label>
      </div>
      {picture && <>
        <div className="kit-row">
          <label className="screen-field"><span>{picture.width} by {picture.height} pixels, taken at</span><select value={scale} onChange={(event) => setScale(Number(event.target.value))}><option value={1}>normal size</option><option value={2}>double size (sharp screen)</option><option value={3}>triple size (phone)</option></select></label>
          <Who ctx={ctx} value={who} onChange={setWho} />
        </div>
        <label className="screen-notes"><span>Anything to add</span><textarea rows={2} value={notes} placeholder="for example: the table must scroll on a phone" onChange={(event) => setNotes(event.target.value)} /></label>
      </>}
      {error && <p className="kit-error" role="alert">{error}</p>}
      <div className="kit-row">
        <button type="button" className="btn primary" disabled={!picture || !who || busy} onClick={() => void go()}>{busy ? "Sending…" : `Send it to ${ctx.members.find((member) => member.id === who)?.name ?? "the AI"}`}</button>
        {back && <button type="button" className="btn ghost" onClick={back}>Back</button>}
      </div>
    </Section>
  );
}

function Compare({ ctx, conversation, screen, refresh }: { ctx: FeatureContext; conversation: string; screen: Screen; refresh: () => Promise<void> }) {
  const { data: picture, error: unread } = useEngine(() => preview({ id: conversation, attachment: screen.picture }), undefined, [conversation, screen.picture.path]);
  const [size, setSize] = useState<{ width: number; height: number } | null>(null), [scale, setScale] = useState(1);
  const [chosen, setChosen] = useState(""), page = screen.pages.find((one) => one.id === chosen) ?? screen.pages[screen.pages.length - 1];
  const [view, setView] = useState<View>("over"), [share, setShare] = useState(50);
  const [marks, setMarks] = useState<Mark[]>([]), [error, setError] = useState(""), [busy, setBusy] = useState(false);
  // Where a mark goes that is made with the keyboard: the arrow keys move it.
  const [spot, setSpot] = useState({ x: 0.5, y: 0.5 }), [aiming, setAiming] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const html = useMemo(() => (page ? lockedPage(page.html) : ""), [page?.html]); // eslint-disable-line react-hooks/exhaustive-deps
  if (unread) return <p className="kit-error" role="alert">{unread}</p>;
  if (!picture) return <p className="kit-note" role="status">Opening the picture…</p>;
  if (!page) return <><img className="screen-only" src={picture.content} alt="The picture to rebuild" /><p role="status">{ctx.busy ? <Badge tone="busy" mark>The page is being written</Badge> : "No page has come for this picture yet. An AI that cannot look at pictures says so in the chat."}</p></>;
  const name = ctx.agents.find((agent) => agent.id === page.who)?.name ?? page.who;
  const mark = (event: MouseEvent) => {
    const at = box.current?.getBoundingClientRect();
    if (!at || marks.length >= 20) return;
    // Enter and Space also click, without a place of their own.
    if (event.detail === 0) return setMarks((now) => [...now, { ...spot, text: "" }]);
    setMarks((now) => [...now, { x: (event.clientX - at.left) / at.width, y: (event.clientY - at.top) / at.height, text: "" }]);
  };
  const aim = (event: KeyboardEvent) => {
    const next = moved(spot, event.key, event.shiftKey);
    if (!next) return;
    event.preventDefault();
    setSpot(next);
  };
  const fix = async () => {
    if (!size) return;
    setBusy(true); setError("");
    try {
      await send({ id: conversation, text: fixRequest(marks, { ...size, scale }), targets: [page.who], rounds: 1, interrupt: false, attachments: [] });
      setMarks([]); setChosen("");
      ctx.toast(`Sent to ${name}.`);
      await refresh();
    } catch (reason) { setError(sentence(reason)); } finally { setBusy(false); }
  };
  const image = <img src={picture.content} alt="The picture" onLoad={(event) => setSize({ width: event.currentTarget.naturalWidth, height: event.currentTarget.naturalHeight })} />;
  // The page is laid out at its own size and then drawn as large as the picture stands here.
  const frame = size && <Fitted width={size.width / scale} height={size.height / scale} html={html} title={`The page by ${name}`} />;
  return <>
    <Tabs label="How to compare" value={view} onChange={setView} tabs={[{ id: "over", label: "One over the other" }, { id: "beside", label: "Side by side" }, { id: "difference", label: "Only what differs" }]}>
      <div className="kit-row screen-tools">
        {screen.pages.length > 1 && <label className="screen-field"><span>Page</span><select value={page.id} onChange={(event) => setChosen(event.target.value)}>{screen.pages.map((one, at) => <option key={one.id} value={one.id}>Version {at + 1}</option>)}</select></label>}
        <label className="screen-field"><span>Picture taken at</span><select value={scale} onChange={(event) => setScale(Number(event.target.value))}><option value={1}>normal size</option><option value={2}>double size</option><option value={3}>triple size</option></select></label>
        {view === "over" && <label className="screen-field"><span>Picture</span><input type="range" min={0} max={100} value={share} aria-label="How much of the page covers the picture" onChange={(event) => setShare(Number(event.target.value))} /><span>Page</span></label>}
      </div>
      {view === "beside" ? <div className="screen-beside"><figure>{image}<figcaption>The picture</figcaption></figure><figure><div className="screen-stage">{frame}</div><figcaption>The page by {name}</figcaption></figure></div> : (
        <div ref={box} className="screen-stage" data-view={view}>
          {image}
          <div className="screen-top" style={view === "over" ? { opacity: share / 100 } : undefined}>{frame}</div>
          <button type="button" className="screen-catch" aria-label={`Mark a place that differs. The arrow keys move the cross: ${Math.round(spot.x * 100)}% from the left, ${Math.round(spot.y * 100)}% from the top`} onClick={mark} onKeyDown={aim} onFocus={(event) => setAiming(event.currentTarget.matches(":focus-visible"))} onBlur={() => setAiming(false)} />
          {aiming && <span className="screen-spot" style={{ left: `${spot.x * 100}%`, top: `${spot.y * 100}%` }} />}
          {marks.map((one, at) => <span key={at} className="screen-mark" style={{ left: `${one.x * 100}%`, top: `${one.y * 100}%` }}>{at + 1}</span>)}
        </div>
      )}
      <p className="kit-note">{view === "difference" ? "Black is the same in both. " : ""}The page is shown without scripts and without any connection.</p>
    </Tabs>
    <Section title="What still differs" note="Click a place in the picture to mark it, or go there with the arrow keys and press Enter. Then say what is wrong there.">
      {marks.length > 0 && <ol className="screen-marks">{marks.map((one, at) => (
        <li key={at}><span aria-hidden="true">{at + 1}</span><input type="text" aria-label={`What differs at mark ${at + 1}`} autoFocus={at === marks.length - 1} value={one.text} placeholder="for example: the button is green in the picture" onChange={(event) => { const text = event.target.value; setMarks((now) => now.map((mark, index) => (index === at ? { ...mark, text } : mark))); }} />
          <button type="button" className="btn ghost" onClick={() => setMarks((now) => now.filter((_, index) => index !== at))}>Remove</button></li>))}</ol>}
      {error && <p className="kit-error" role="alert">{error}</p>}
      <div className="kit-row">
        <button type="button" className="btn primary" disabled={busy || !size || !marks.some((one) => one.text.trim())} onClick={() => void fix()}>{busy ? "Sending…" : `Send to ${name}`}</button>
        <button type="button" className="btn ghost" onClick={() => { navigator.clipboard.writeText(page.html).then(() => ctx.toast("The page is copied."), () => setError("The page could not be copied.")); }}>Copy the page</button>
      </div>
    </Section>
  </>;
}

/** The page at its own size, drawn to fill the width it is given. */
function Fitted({ width, height, html, title }: { width: number; height: number; html: string; title: string }) {
  const [across, setAcross] = useState(0);
  const watch = useRef<ResizeObserver | null>(null);
  const measure = (node: HTMLDivElement | null) => {
    watch.current?.disconnect();
    if (!node) return;
    watch.current = new ResizeObserver(([entry]) => setAcross(entry.contentRect.width));
    watch.current.observe(node);
  };
  const keep = useRef(measure);
  return (
    <div ref={keep.current} className="screen-fit" style={{ aspectRatio: `${width} / ${height}` }}>
      <iframe title={title} sandbox="" referrerPolicy="no-referrer" tabIndex={-1} srcDoc={html} style={{ width, height, transform: `scale(${across / width})` }} />
    </div>
  );
}
