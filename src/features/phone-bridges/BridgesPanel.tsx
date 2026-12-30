import { useState } from "react";
import { clockShort, dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, Section, Tabs, type Tone } from "../kit";
import { Field } from "../reach/Field";
import type { PanelProps } from "../registry";
import { bridgesView, bridgeStep, type Bridge, type BridgeStep, type Follow, type Service } from "./api";

interface Words { name: string; token: string; person?: { label: string; placeholder: string }; server?: { label: string; placeholder: string; note: string }; steps: string[]; privacy: string }
const WORDS: Record<Service, Words> = {
  telegram: {
    name: "Telegram", token: "Bot token",
    steps: ["In Telegram, write to @BotFather and send /newbot. It gives you a token.", "Paste the token here and choose Connect.", "Open your new bot in Telegram and send it the code that appears here."],
    privacy: "Telegram can read what passes through a bot.",
    server: { label: "Your own Bot API server (optional)", placeholder: "http://127.0.0.1:8081", note: "Only on this computer. Leave it empty for Telegram's own." },
  },
  discord: {
    name: "Discord", token: "Bot token", person: { label: "Your user id", placeholder: "A long number" },
    steps: ["On Discord's developer page, make an application with a bot and copy its token. Never use the token of your own account.", "Add the bot to a server that you are in, so that it may write to you. It needs no permissions.",
      "Turn on Developer Mode in Discord's settings, right-click your name and copy your user id.", "Choose Connect. The bot writes to you: answer it with the code that appears here."],
    privacy: "Discord can read what passes through a bot.",
  },
  matrix: {
    name: "Matrix", token: "Access token", person: { label: "Your name on Matrix", placeholder: "@you:example.org" },
    steps: ["Make a second Matrix account for Consilium and copy its access token.", "Choose Connect, and then make a new room with encryption off and invite the bot's account.", "Send the code that appears here in that room."],
    privacy: "The room is not encrypted, so your homeserver can read it.",
    server: { label: "Homeserver", placeholder: "https://matrix.example.org", note: "The server of the bot's account." },
  },
};
const STATES: Record<Bridge["state"], { text: string; tone: Tone }> = {
  off: { text: "Not connected", tone: "off" }, pairing: { text: "Waits for your code", tone: "info" }, connecting: { text: "Connecting", tone: "busy" }, on: { text: "Connected", tone: "good" }, failed: { text: "Stopped", tone: "bad" },
};
const FOLLOW: { id: Follow; label: string }[] = [
  { id: "asked", label: "Answers to what I wrote from there" },
  { id: "requests", label: "Also what waits for my yes or no" },
  { id: "all", label: "Everything the AIs say" },
];

export function BridgesPanel({ onClose }: PanelProps) {
  const { on } = useCapability("phone_bridges");
  const { data, error, refresh } = useEngine(bridgesView, "phone-bridges/changed", [on]);
  const [tab, setTab] = useState<Service>("telegram");
  const bridge = data?.bridges.find((one) => one.service === tab);
  return (
    <Dialog title="Phone bridges" size="normal" note="Write to your AIs from your phone. Signal has a setup of its own in Settings." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="phone_bridges" />
      {error && <p className="kit-error" role="alert">The bridges could not be read: {error}</p>}
      {data && bridge && (
        <Tabs label="Services" value={tab} onChange={(next) => setTab(next as Service)} tabs={data.bridges.map((one) => ({ id: one.service, label: WORDS[one.service].name, badge: one.state === "failed" ? "!" : undefined }))}>
          <One key={tab} bridge={bridge} blocked={data.blocked} refresh={refresh} />
        </Tabs>
      )}
      <Section title="What a phone may do">
        <ul className="reach-steps">
          <li>Give your AIs work in the newest conversation on this computer, stop them, and ask for the status.</li>
          <li>Answer what an AI asked in words, by its mark, once the chat was shown it. The AI then acts with the access it has here. Command boxes, tool calls, installs, administrator rights and what an optional feature asks are answered at the computer only.</li>
          <li>Messages from anyone else, repeats, forwards and anything older than ten minutes are not acted on.</li>
        </ul>
      </Section>
    </Dialog>
  );
}

function One({ bridge, blocked, refresh }: { bridge: Bridge; blocked: string; refresh: () => Promise<void> | void }) {
  const words = WORDS[bridge.service];
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const [sure, setSure] = useState(false);
  const [again, setAgain] = useState(false);
  const [typed, setTyped] = useState({ token: "", person: "", server: "" });
  const act = async (step: BridgeStep) => {
    setBusy(true); setFailed("");
    try { await bridgeStep({ step }); return true; } catch (reason) { setFailed(sentence(reason)); return false; } finally { await refresh(); setBusy(false); }
  };
  const state = STATES[bridge.state];
  const set = (part: Partial<typeof typed>) => setTyped((now) => ({ ...now, ...part }));
  const linked = bridge.bot !== "";
  return (
    <div className="reach-form">
      <div className="reach-state">
        <Badge tone={state.tone} mark>{state.text}</Badge>
        <p className="kit-note">{linked ? <>{bridge.bot} on {bridge.server}{bridge.person && <>, for {bridge.person}</>}</> : words.privacy}</p>
        {bridge.state === "on" && <button type="button" className="btn ghost" disabled={busy} onClick={() => void act({ what: "test", service: bridge.service })}>Send a test</button>}
        {linked && <button type="button" className="btn ghost" disabled={busy} onClick={() => setSure(true)}>Disconnect</button>}
      </div>
      {bridge.detail && <p className="kit-error" role="status">{bridge.detail}</p>}
      {failed && <p className="kit-error" role="alert">{failed}</p>}
      {sure && <ApprovalRow title={`Disconnect ${words.name}?`} why="The bot's token is deleted here. To end the bot itself, delete it where you made it." approve="Disconnect" deny="Keep it"
        onOnce={async () => { await act({ what: "disconnect", service: bridge.service }); setSure(false); }} onDeny={() => setSure(false)} />}
      {bridge.state === "pairing" && <div role="status">
        <p className="reach-code">{bridge.code}</p>
        <p className="kit-note">Send this code to {bridge.bot} before {clockShort(bridge.until)}. Whoever sends it first is the one person this bridge listens to.</p>
      </div>}
      {linked && bridge.state !== "pairing" && <>
        <fieldset className="reach-checks"><legend>What is sent to your phone</legend>
          {FOLLOW.map((choice) => <label key={choice.id}><input type="radio" name={`follow-${bridge.service}`} disabled={busy} checked={bridge.follow === choice.id} onChange={() => void act({ what: "follow", service: bridge.service, follow: choice.id })} />{choice.label}</label>)}
        </fieldset>
        <p className="kit-note">Last message in: {bridge.received ? dateAndTime(bridge.received) : "none since Consilium started"}. Last one out: {bridge.sent ? dateAndTime(bridge.sent) : "none since Consilium started"}.</p>
      </>}
      {(!linked || bridge.state === "failed") && (blocked ? <p className="kit-note">{blocked}</p> : linked && !again
        ? <div className="kit-row"><button type="button" className="btn" onClick={() => setAgain(true)}>Connect again</button></div>
        : <form className="reach-form" onSubmit={async (event) => {
          event.preventDefault();
          if (await act({ what: "connect", service: bridge.service, ...typed })) { setTyped({ token: "", person: "", server: "" }); setAgain(false); }
        }}>
          <ol className="reach-steps">{words.steps.map((step) => <li key={step}>{step}</li>)}</ol>
          <div className="reach-fields">
            <Field label={words.token} secret value={typed.token} onChange={(token) => set({ token })} note="It goes into the Secrets vault." />
            {words.person && <Field label={words.person.label} value={typed.person} onChange={(person) => set({ person })} placeholder={words.person.placeholder} />}
            {words.server && <Field label={words.server.label} value={typed.server} onChange={(server) => set({ server })} placeholder={words.server.placeholder} note={words.server.note} />}
          </div>
          <div className="kit-row"><button type="submit" className="btn primary" disabled={busy || !typed.token || (words.person && !typed.person) || (bridge.service === "matrix" && !typed.server)}>{busy ? "Connecting…" : "Connect"}</button></div>
        </form>)}
    </div>
  );
}
