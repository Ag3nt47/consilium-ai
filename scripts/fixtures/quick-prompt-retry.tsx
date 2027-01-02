// Synthetic conversation controls and desktop bridge. The browser runner inserts
// the actual composer and registration effect from App.tsx at the two markers.
import { forwardRef, memo, useEffect, useImperativeHandle, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { QuickPrompt } from "../../src/QuickPrompt";
import { createQuickPromptReceiver } from "../../src/quick-prompt.mjs";

/* DRAFT_BOX */

const IN_APP = true;
const trace = window.trace = { commands: [], receipts: [], sends: [] };
let listener;
function onQuickSummon(callback) {
  listener = callback;
  return Promise.resolve(() => { listener = undefined; });
}
const api = {
  quickSummonAvailable: async () => true,
  quickPromptReceived: async (id) => {
    trace.receipts.push(id);
    if (trace.receipts.length === 1) throw Error("Dropped acknowledgement");
  },
};

function Host() {
  const draftBox = useRef(null);
  const [, setQuickSummonAvailable] = useState(false);
  const [current, select] = useState("A");
  const [open, show] = useState(false);

  /* SUMMON_EFFECT */

  window.deliver = async (command, note) => {
    trace.commands.push({ current, command, ...note });
    if (command !== "finish_quick_prompt" || !listener) throw Error("Unexpected desktop call");
    const before = trace.receipts.length;
    listener(note);
    if (trace.receipts.length !== before + 1 || trace.receipts[before] !== note.id) {
      throw Error("Missing or mismatched receipt");
    }
    // Simulate the native timeout only after main has accepted the first offer.
    if (before === 0) throw "No confirmation. Check the main draft before trying again.";
    show(false);
  };

  return <>
    {["A", "B"].map(chat => <section key={chat}>
      <button onClick={() => select(chat)}>Conversation {chat}</button>
      <div hidden={chat !== current} data-chat={chat}>
        <DraftBox ref={chat === current ? draftBox : null}
          initial={"Draft " + chat} onEmptyChange={() => {}}
          onSend={() => trace.sends.push(chat)} onPasteFiles={() => {}} />
      </div>
    </section>)}
    <button onClick={() => show(true)} disabled={open}>Open prompt</button>
    {open && <iframe title="Floating prompt" width="520" height="320" src="/editor" />}
  </>;
}

const editor = location.pathname === "/editor";
if (editor) window.__TAURI_INTERNALS__ = { invoke: (command, args) => parent.deliver(command, args) };
createRoot(document.getElementById("root")).render(editor ? <QuickPrompt /> : <Host />);
