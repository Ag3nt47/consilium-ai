import { useContext, useMemo, useState } from "react";
import { CardFocus } from "./card-focus";
import type { FormData, KanbanData, MatrixData, PollData, SentAction, StatsData, StepsData, TableData, TimelineData } from "./genui.mjs";

// The everyday widget cards (see genui.mjs for what each one's data is). Like every widget, they
// are drawn from checked data: text goes in as text, and a click is sent as a typed action.

type Send = (action: string, payload?: Record<string, unknown>) => Promise<boolean>;

export function TableWidget({ data }: { data: TableData }) {
  const [sort, setSort] = useState<{ column: number; down: boolean } | null>(null);
  const rows = useMemo(() => {
    if (!sort) return data.rows;
    const order = [...data.rows].sort((a, b) => {
      const left = a[sort.column], right = b[sort.column];
      return typeof left === "number" && typeof right === "number" ? left - right : String(left).localeCompare(String(right), undefined, { numeric: true });
    });
    return sort.down ? order.reverse() : order;
  }, [data, sort]);
  return (
    <div className="genui-table">
      <table>
        {data.caption && <caption>{data.caption}</caption>}
        <thead>
          <tr>
            {data.columns.map((column, index) => (
              <th key={index} aria-sort={sort?.column === index ? (sort.down ? "descending" : "ascending") : "none"}>
                <button type="button" onClick={() => setSort((now) => (now?.column === index ? (now.down ? null : { column: index, down: true }) : { column: index, down: false }))}>
                  {column}{sort?.column === index ? (sort.down ? " ▾" : " ▴") : ""}
                </button>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, index) => <tr key={index}>{row.map((value, at) => <td key={at} data-number={typeof value === "number" || undefined}>{value}</td>)}</tr>)}
        </tbody>
      </table>
    </div>
  );
}

export function KanbanWidget({ data, sent, locked, send }: { data: KanbanData; sent: readonly SentAction[]; locked: boolean; send: Send }) {
  // A card you moved shows where you asked for it to go until the AI posts the board again.
  const asked = new Map(sent.filter((taken) => taken.action === "move_card").map((taken) => [taken.payload.card as string, taken.payload.to as string]));
  return (
    <div className="genui-board">
      {data.columns.map((column) => (
        <section key={column.id} aria-label={column.title}>
          <h4>{column.title} <small>{column.cards.length}</small></h4>
          {column.cards.map((card) => (
            <article key={card.id} className="genui-board-card">
              <b>{card.title}</b>
              {(card.owner || card.tag) && <small>{[card.owner, card.tag].filter(Boolean).join(" · ")}</small>}
              {card.note && <p>{card.note}</p>}
              {asked.has(card.id)
                ? <small className="genui-asked">Move to {data.columns.find((other) => other.id === asked.get(card.id))?.title ?? asked.get(card.id)} sent</small>
                : !locked && data.columns.length > 1 && (
                  <select aria-label={`Move ${card.title} to`} value="" onChange={(event) => { if (event.target.value) void send("move_card", { card: card.id, to: event.target.value }); }}>
                    <option value="">Move to…</option>
                    {data.columns.filter((other) => other.id !== column.id).map((other) => <option key={other.id} value={other.id}>{other.title}</option>)}
                  </select>
                )}
            </article>
          ))}
        </section>
      ))}
    </div>
  );
}

const DAY_MS = 86_400_000;
const dayOf = (value: string) => Date.parse(`${value}T00:00:00Z`);

export function TimelineWidget({ data }: { data: TimelineData }) {
  const first = Math.min(...data.items.map((item) => dayOf(item.start)));
  const last = Math.max(...data.items.map((item) => dayOf(item.end))) + DAY_MS;
  const span = Math.max(DAY_MS, last - first);
  return (
    <div className="genui-timeline">
      <div className="genui-timeline-ends"><span>{data.items.reduce((low, item) => (item.start < low ? item.start : low), data.items[0].start)}</span><span>{data.items.reduce((high, item) => (item.end > high ? item.end : high), data.items[0].end)}</span></div>
      {data.items.map((item) => (
        <div key={item.id} className="genui-timeline-row">
          <span className="genui-timeline-label" title={item.label}>{item.label}{item.owner && <small> · {item.owner}</small>}</span>
          <span className="genui-timeline-track">
            <i data-status={item.status} data-milestone={item.milestone || undefined}
              title={`${item.start}${item.end !== item.start ? ` to ${item.end}` : ""} · ${item.status}`}
              style={{ left: `${((dayOf(item.start) - first) / span) * 100}%`, width: item.milestone ? undefined : `${Math.max(1.5, ((dayOf(item.end) + DAY_MS - dayOf(item.start)) / span) * 100)}%` }} />
          </span>
        </div>
      ))}
    </div>
  );
}

const CELL_MARKS = { pass: "✓", fail: "✕", warn: "!", skip: "–", running: "…", none: "" } as const;

export function MatrixWidget({ data }: { data: MatrixData }) {
  const all = data.rows.flatMap((row) => row.cells);
  const count = (state: string) => all.filter((value) => value.state === state).length;
  return (
    <div className="genui-table genui-matrix">
      <table>
        <caption>{count("pass")} passed · {count("fail")} failed{count("warn") ? ` · ${count("warn")} warnings` : ""}{count("running") ? ` · ${count("running")} running` : ""}</caption>
        <thead><tr><th />{data.columns.map((column, index) => <th key={index}>{column}</th>)}</tr></thead>
        <tbody>
          {data.rows.map((row, index) => (
            <tr key={index}>
              <th scope="row">{row.label}</th>
              {row.cells.map((value, at) => <td key={at} data-cell={value.state} aria-label={`${data.columns[at]}: ${value.state}${value.text ? `, ${value.text}` : ""}`}>{CELL_MARKS[value.state]}{value.text && <small> {value.text}</small>}</td>)}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function StatsWidget({ data }: { data: StatsData }) {
  return (
    <div className="genui-stats">
      {data.items.map((item, index) => (
        <div key={index} className="genui-stat" data-state={item.state}>
          <small>{item.label}</small>
          <b>{item.value}{item.unit && <span>{item.unit}</span>}</b>
          {item.percent !== null && <span className="genui-meter" role="meter" aria-label={item.label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={item.percent}><i style={{ width: `${item.percent}%` }} /></span>}
          {item.note && <small>{item.note}</small>}
        </div>
      ))}
    </div>
  );
}

export function PollWidget({ data, answer, locked, send }: { data: PollData; answer: SentAction | undefined; locked: boolean; send: Send }) {
  const target = useContext(CardFocus);
  const [picked, setPicked] = useState<readonly string[]>([]);
  const chosen = answer ? (answer.payload.options as string[] | undefined) ?? [] : picked;
  const done = Boolean(answer) || locked;
  return (
    <div className="genui-poll">
      <div className="genui-ask">{data.question}</div>
      <div role={data.multiple ? "group" : "radiogroup"} aria-label={data.question}>
        {data.options.map((option) => (
          <label key={option.id} {...target(option.id)} className="genui-option" data-picked={chosen.includes(option.id) || undefined}>
            <input type={data.multiple ? "checkbox" : "radio"} name={`poll-${data.question}`} disabled={done} checked={chosen.includes(option.id)}
              onChange={() => setPicked((now) => (data.multiple ? (now.includes(option.id) ? now.filter((id) => id !== option.id) : [...now, option.id]) : [option.id]))} />
            <span>{option.label}{option.note && <small> {option.note}</small>}</span>
          </label>
        ))}
      </div>
      {answer ? <div className="genui-answered">Your vote was sent.</div> : !locked && (
        <div className="genui-actions"><button type="button" className="btn small-btn genui-primary" disabled={!picked.length} onClick={() => void send("vote", { options: picked })}>Send vote</button></div>
      )}
    </div>
  );
}

export function FormWidget({ data, answer, locked, send }: { data: FormData; answer: SentAction | undefined; locked: boolean; send: Send }) {
  const target = useContext(CardFocus);
  const [values, setValues] = useState<Record<string, string | number | boolean>>(() => Object.fromEntries(data.fields.map((field) => [field.id, field.value])));
  const shown = answer ? (answer.payload.values as Record<string, string | number | boolean> | undefined) ?? values : values;
  const done = Boolean(answer) || locked;
  const missing = data.fields.some((field) => field.required && (shown[field.id] === "" || shown[field.id] === false));
  const set = (id: string, value: string | number | boolean) => setValues((now) => ({ ...now, [id]: value }));
  return (
    <form className="genui-form" onSubmit={(event) => { event.preventDefault(); if (!done && !missing) void send("submit", { values }); }}>
      {data.intro && <p>{data.intro}</p>}
      {data.fields.map((field) => (
        <label key={field.id} {...target(field.id)} className="genui-field" data-kind={field.kind}>
          <span>{field.label}{field.required && <em aria-label="required"> *</em>}</span>
          {field.kind === "checkbox" && <input type="checkbox" disabled={done} checked={shown[field.id] === true} onChange={(event) => set(field.id, event.target.checked)} />}
          {field.kind === "select" && <select disabled={done} value={String(shown[field.id])} onChange={(event) => set(field.id, event.target.value)}>{field.options.map((option) => <option key={option}>{option}</option>)}</select>}
          {field.kind === "textarea" && <textarea rows={3} disabled={done} maxLength={2000} placeholder={field.placeholder} value={String(shown[field.id])} onChange={(event) => set(field.id, event.target.value)} />}
          {(field.kind === "text" || field.kind === "number") && (
            <input type={field.kind} disabled={done} maxLength={300} placeholder={field.placeholder} autoComplete="off" value={String(shown[field.id])}
              onChange={(event) => set(field.id, field.kind === "number" && event.target.value !== "" && Number.isFinite(event.target.valueAsNumber) ? event.target.valueAsNumber : event.target.value)} />
          )}
        </label>
      ))}
      {answer ? <div className="genui-answered">Sent.</div> : !locked && (
        <div className="genui-actions">
          <button type="submit" className="btn small-btn genui-primary" disabled={missing}>{data.submit}</button>
          <small className="genui-caveat">What you enter is sent to the AI as a chat message. Do not enter passwords or keys.</small>
        </div>
      )}
    </form>
  );
}

const STEP_MARKS = { done: "✓", doing: "▸", todo: "·", failed: "✕", skipped: "–" } as const;

export function StepsWidget({ data, sent, locked, send }: { data: StepsData; sent: readonly SentAction[]; locked: boolean; send: Send }) {
  const [open, setOpen] = useState<string | null>(data.steps.find((step) => step.state === "failed")?.id ?? null);
  return (
    <ol className="genui-steps">
      {data.steps.map((step) => {
        const detail = Boolean(step.command || step.output);
        const asked = sent.some((taken) => taken.action === "retry_step" && taken.payload.step === step.id);
        return (
          <li key={step.id} data-state={step.state}>
            <div className="genui-step">
              <i aria-hidden="true">{STEP_MARKS[step.state]}</i>
              {detail
                ? <button type="button" className="genui-step-title" aria-expanded={open === step.id} onClick={() => setOpen((now) => (now === step.id ? null : step.id))}>{step.title}</button>
                : <span className="genui-step-title">{step.title}</span>}
              <span className="genui-status">{step.state}{step.seconds !== null ? ` · ${step.seconds}s` : ""}</span>
              {step.state === "failed" && !locked && <button type="button" className="btn small-btn" disabled={asked} onClick={() => void send("retry_step", { step: step.id })}>{asked ? "Retry sent" : "Retry"}</button>}
            </div>
            {detail && open === step.id && <pre className="genui-command">{step.command && `$ ${step.command}`}{step.command && step.output && "\n"}{step.output}</pre>}
          </li>
        );
      })}
    </ol>
  );
}
