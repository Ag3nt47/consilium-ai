import { useFeatureContext } from "../hub";
import { toggleDocked, useDock } from "./store";

/** On a card in the chat: keep this card in the dock, whichever conversation is open. */
export function DockButton({ conversation, id, title }: { conversation: string; id: string; title: string }) {
  const on = useDock().some((card) => card.conversation === conversation && card.id === id);
  const { toast, open } = useFeatureContext();
  const press = () => { const why = toggleDocked({ conversation, id }); if (why) toast(why); else if (!on) open("card-dock"); };
  return (
    <button type="button" className="genui-pin" aria-pressed={on} aria-label={on ? `Take ${title} out of the dock` : `Keep ${title} in the dock`}
      data-chat-hint={on ? "Take this out of the dock." : "Keep this in the dock, where you can see it from any conversation. It changes there when a newer version comes."}
      onClick={press}>{on ? "Docked" : "Dock"}</button>
  );
}
