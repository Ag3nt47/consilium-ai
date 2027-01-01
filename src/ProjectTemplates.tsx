import { useState } from "react";
import { firstAnswers, missionFrom, templateSteps, PROJECT_TEMPLATES, type ProjectTemplate } from "./project-templates.mjs";

/** Picks a kind of project and writes the mission from a few answers. What it writes can still be changed. */
export function ProjectTemplates({ folder, onFill }: { folder: boolean; onFill: (goal: string, conditions: string) => void }) {
  const [open, setOpen] = useState<ProjectTemplate | null>(null);
  const [answers, setAnswers] = useState<Record<string, string>>({});
  const made = open && missionFrom(open, answers, folder);
  const steps = made ? templateSteps(made.goal) : [];
  const pick = (template: ProjectTemplate) => {
    if (open?.id === template.id) return setOpen(null);
    setOpen(template);
    // What was already typed for the same question is kept.
    const first = firstAnswers(template);
    setAnswers((before) => (before.subject ? { ...first, subject: before.subject } : first));
  };
  const fill = () => { if (made) { onFill(made.goal, made.conditions); setOpen(null); } };
  return (
    <div className="mission-templates">
      <div className="mission-ask" role="group" aria-label="Project templates">
        <span className="muted small">Start from a template:</span>
        {PROJECT_TEMPLATES.map((template) => (
          <button key={template.id} type="button" className="btn small-btn" aria-pressed={open?.id === template.id} title={template.hint} onClick={() => pick(template)}>{template.name}</button>
        ))}
      </div>
      {open && (
        <div className="mission-template" role="group" aria-label={open.name}
          onKeyDown={(event) => { if (event.key === "Enter" && (event.target as HTMLElement).tagName === "INPUT") { event.preventDefault(); fill(); } }}>
          <p className="muted small">{open.hint}.{open.folder && !folder ? " This chat has no project folder: choose one first, or there is nowhere to put the files." : ""}</p>
          {open.asks.map((each) => (
            <label key={each.id}>{each.label}
              {each.choices ? (
                <select value={answers[each.id]} onChange={(event) => setAnswers({ ...answers, [each.id]: event.target.value })}>
                  {each.choices.map((choice) => <option key={choice}>{choice}</option>)}
                </select>
              ) : (
                <input type="text" value={answers[each.id]} maxLength={400} required={each.needed} placeholder={each.placeholder}
                  onChange={(event) => setAnswers({ ...answers, [each.id]: event.target.value })} />
              )}
            </label>
          ))}
          <button type="button" className="btn small-btn" disabled={!made} onClick={fill}>Write the mission</button>
          <small className="muted">You can edit the mission before it starts.</small>
          {steps.length > 0 && (
            <details className="mission-step-picker">
              <summary>Work one step at a time ({steps.length})</summary>
              <p className="muted small">Choose a step to draft just that part of the project. Review its requirements below, then start it as a mission.</p>
              <ol>
                {steps.map((step, i) => (
                  <li key={i}>
                    <p>{step.task}</p>
                    <button type="button" className="btn small-btn" disabled={!!open.folder && !folder}
                      onClick={() => { onFill(step.goal, step.conditions); setOpen(null); }}>
                      Draft step {i + 1}
                    </button>
                  </li>
                ))}
              </ol>
            </details>
          )}
        </div>
      )}
    </div>
  );
}
