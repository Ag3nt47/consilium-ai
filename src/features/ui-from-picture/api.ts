import type { Attachment, ChatEvent } from "../../api";
import { command } from "../backend";

type Said = Pick<ChatEvent, "id" | "kind" | "sender" | "text" | "attachments">;

// The browser demo: a drawn sign-in screen, and a page that is close to it but not the same.
const PICTURE = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="640" height="420" font-family="sans-serif"><rect width="640" height="420" fill="#f4f1ea"/><rect x="170" y="60" width="300" height="300" rx="14" fill="#fff" stroke="#d8d2c4"/><text x="200" y="112" font-size="24" font-weight="700" fill="#1f2a24">Welcome back</text><text x="200" y="150" font-size="13" fill="#5d6b62">Email</text><rect x="200" y="160" width="240" height="38" rx="6" fill="#fff" stroke="#9aa69e"/><text x="200" y="226" font-size="13" fill="#5d6b62">Password</text><rect x="200" y="236" width="240" height="38" rx="6" fill="#fff" stroke="#9aa69e"/><rect x="200" y="296" width="240" height="42" rx="6" fill="#1d6b4f"/><text x="320" y="322" font-size="15" font-weight="600" text-anchor="middle" fill="#fff">Sign in</text></svg>')}`;
const page = (button: string) => `<!doctype html>\n<html lang="en"><head><title>Sign in</title><style>\nbody{margin:0;height:420px;background:#f4f1ea;font-family:sans-serif;color:#1f2a24}\nmain{position:absolute;left:170px;top:60px;width:300px;height:300px;box-sizing:border-box;padding:28px 30px;background:#fff;border:1px solid #d8d2c4;border-radius:14px}\nh1{margin:0 0 20px;font-size:24px;line-height:32px}label{display:block;margin-bottom:16px;font-size:13px;color:#5d6b62}\ninput{display:block;width:240px;height:38px;box-sizing:border-box;margin-top:6px;border:1px solid #9aa69e;border-radius:6px}\nbutton{width:240px;height:42px;border:0;border-radius:6px;background:${button};color:#fff;font:600 15px sans-serif}\n</style></head><body><main><h1>Welcome back</h1><label>Email<input type="email"></label><label>Password<input type="password"></label><button>Sign in</button></main></body></html>`;
const picture: Attachment = { name: "sign-in.png", path: "/demo/sign-in.png", kind: "image", size: 48_000 };
let said: Said[] = [
  { id: "demo-1", kind: "message", sender: "human", text: "Rebuild the screen in the attached picture as one web page.", attachments: [picture] },
  { id: "demo-2", kind: "message", sender: "claude", text: `Here is the page.\n\n\`\`\`html\n${page("#2f6fd0")}\n\`\`\`` },
];

export const load = command<{ id: string }, Said[]>("load_conversation", () => said);
export const attach = command<{ id: string; name: string; data: number[] }, Attachment>("attach_data", ({ name, data }) => ({ name, path: `/demo/${name}`, kind: "image", size: data.length }));
export const preview = command<{ id: string; attachment: Attachment }, { content: string }>("preview_attachment", () => ({ content: PICTURE }));
export const send = command<{ id: string; text: string; targets: string[]; rounds: number; interrupt: boolean; attachments: Attachment[] }, unknown>("send_message", ({ text, targets, attachments }) => {
  const at = said.length;
  said = [...said, { id: `demo-${at}`, kind: "message", sender: "human", text, attachments }, { id: `demo-${at}a`, kind: "message", sender: targets[0] ?? "claude", text: `Corrected.\n\n\`\`\`html\n${page("#1d6b4f")}\n\`\`\`` }];
  return null;
});
