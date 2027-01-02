import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { verifyPending, withTrialCleanup } from "../scripts/check-installed-local-edit.mjs";
import { verifyApproved, verifyExecution } from "../scripts/local-edit-approval.mjs";

function proof(win) {
  const tool = win ? "C:\\fixture\\tools\\edit-file.ps1" : "/fixture/tools/edit-file.sh";
  const source = '// café\r\nexport const shade = "jade";\r\nexport const count = 7;\r\n';
  const digest = createHash("sha256").update(source).digest("hex");
  const body = 'export const shade = "jade";\n---- replace with ----\nexport const shade = "cyan";';
  const text = win ? "\x60\x60\x60powershell\n@'\n" + body + "\n'@ | & \"" + tool + "\" 'widget.ts' '" + digest + "'\n\x60\x60\x60"
    : "\x60\x60\x60bash\nbash \"" + tool + "\" 'widget.ts' '" + digest + "' <<'EDIT'\n" + body + "\nEDIT\n\x60\x60\x60";
  return { win, tool,
    rows: [
      { seq: 1, id: "one", conversation: "c", sender: "human", to: ["quota"], kind: "message",
        text: "Edit widget.ts and change only the shade from jade to your choice of blue, cyan or navy. Use one EDIT with SEARCH and REPLACE." },
      { seq: 2, id: "two", conversation: "c", sender: "consilium", kind: "system", text: "Qwen is on and is taking Quota's turn." },
      { seq: 3, id: "three", conversation: "c", sender: "qwen", kind: "message", trigger: "one", text },
    ],
    response: 'EDIT: widget.ts\n<<<<<<< SEARCH\nexport const shade = "jade";\n=======\nexport const shade = "cyan";\n>>>>>>> REPLACE',
    usage: { prompt_tokens: 1042, completion_tokens: 33 },
    log: [{ conversation: "c", requests: 1, agent: "Qwen", model: "qwen2.5-coder-0.5b-instruct",
      window_tokens: 8192, outcome: "answered", boxes_posted: 1, prompt_tokens: 1042, reply_tokens: 33 }],
  };
}

for (const win of [false, true]) {
  test("match the exact " + (win ? "PowerShell" : "Bash") + " proposal and preserve unrelated bytes", () => {
    assert.deepEqual(verifyPending(proof(win)), {
      input: 'export const shade = "jade";\n---- replace with ----\nexport const shade = "cyan";',
      edited: '// café\r\nexport const shade = "cyan";\r\nexport const count = 7;\r\n',
    });
  });
  test("reject altered " + (win ? "PowerShell" : "Bash") + " proof before running the helper", () => {
    for (const mutate of [
      p => p.rows[2].text += "\nextra",
      p => p.rows[2].text = p.rows[2].text.replace(/[a-f0-9]{64}/, "0".repeat(64)),
      p => p.rows[2].text = p.rows[2].text.replace("widget.ts", "another.ts"),
      p => p.rows[2].text = p.rows[2].text.replace("edit-file.", "other."),
      p => p.rows[2].trigger = "two",
      p => p.rows.push({ ...p.rows[2], seq: 4 }),
      p => p.rows[1].text = "Qwen is off.",
      p => p.rows[1].conversation = "other",
      p => p.response = p.response.replace("cyan", "navy"),
      p => p.response += "\nTASK: done #1",
      p => p.log[0].requests++,
      p => p.log[0].boxes_posted++,
      p => p.log[0].reply_tokens--,
      p => p.log[0].agent = "Quota",
      p => p.log.splice(0),
    ]) {
      const input = proof(win);
      mutate(input);
      assert.throws(() => verifyPending(input));
    }
  });
}

function approved() {
  const earlier = proof(false).rows;
  const original = '// café\r\nexport const shade = "jade";\r\nexport const count = 7;\r\n';
  const edited = original.replace("jade", "cyan");
  const hash = value => createHash("sha256").update(value.replaceAll("\r\n", "\n")).digest("hex");
  const reply = "The edit to widget.ts succeeded.";
  return {
    earlier, original, edited, actual: edited, reply,
    rows: [...structuredClone(earlier),
      { seq: 4, id: "four", conversation: "c", sender: "human", kind: "message", trigger: "three", to: ["qwen"],
        text: "Ran command from Qwen's message (exit 0, succeeded, 0.1 s):\n\x60\x60\x60text\n" +
          "Changed widget.ts at line 2. Check it: git diff -- widget.ts\n\x60\x60\x60\n(command ref three#0)" },
      { seq: 5, id: "five", conversation: "c", sender: "qwen", kind: "message", trigger: "four", text: reply },
    ],
    starts: [{ name: "c_three_0", body: "started" }],
    receipt: { path: hash("widget.ts"), before: hash(original), after: hash(edited) },
  };
}

test("a native result proves execution but leaves the model response outstanding", () => {
  const data = approved();
  data.rows.pop();
  delete data.reply;
  verifyExecution(data);
  assert.throws(() => verifyApproved(data), assert.AssertionError);
  data.rows[3].to = [];
  assert.throws(() => verifyExecution(data), assert.AssertionError);
});

test("the desktop ties the reviewed command, persisted result, exact bytes and Qwen receipt answer together", () => {
  verifyApproved(approved());
});

test("refuse incomplete, altered or replayed desktop approval evidence", () => {
  const controls = [
    p => p.starts.splice(0),
    p => p.starts.push(p.starts[0]),
    p => p.starts[0].name = "c_three_1",
    p => p.starts[0].body = "pending",
    p => p.rows[2].text += "extra",
    p => p.rows[3].trigger = "one",
    p => p.rows[3].text = p.rows[3].text.replace("exit 0", "exit 1"),
    p => p.rows[3].text = p.rows[3].text.replace("line 2", "line 3"),
    p => p.rows[3].text = p.rows[3].text.replace("three#0", "two#0"),
    p => p.rows[3].to.push("quota"),
    p => p.rows[3].sender = "qwen",
    p => p.rows[3].via = "peer",
    p => p.rows[3].conversation = "another",
    p => p.rows[4].trigger = "three",
    p => p.rows[4].text = "I changed widget.ts at line 2.",
    p => p.rows[4].text = p.reply = "another",
    p => p.rows.pop(),
    p => p.rows.push(p.rows[3]),
    p => p.actual = p.edited.replaceAll("\r\n", "\n"),
    p => p.receipt.path = "wrong",
    p => p.receipt.before = p.receipt.after,
    p => p.receipt.after = p.receipt.before,
  ];
  for (const mutate of controls) {
    const data = approved();
    mutate(data);
    assert.throws(() => verifyApproved(data), assert.AssertionError, String(mutate));
  }
});

test("profile removal cannot mask an earlier desktop failure or skip model disposal", async t => {
  t.mock.method(console, "log", () => {});
  const warning = t.mock.method(console, "warn", () => {});
  const driver = Error("desktop");
  const locked = Object.assign(Error("profile"), { code: "EPERM" });
  for (const first of [driver, null]) {
    const attempts = [];
    await assert.rejects(withTrialCleanup(async () => { if (first) throw first; }, [
      ["files", () => { attempts.push("files"); throw locked; }],
      ["inference", async () => { attempts.push("inference"); throw Error("dispose"); }],
      ["runtime", async () => { attempts.push("runtime"); }],
    ]), error => error === (first ?? locked));
    assert.deepEqual(attempts, ["files", "inference", "runtime"]);
  }
  assert.equal(warning.mock.callCount(), 4);
});
