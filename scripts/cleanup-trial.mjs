// The manual trial and disposable Windows runner exercise the same Git and journal checks.
// Always create a new synthetic project and profile. Never accept an existing workspace.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline/promises";
import { pathToFileURL } from "node:url";

const moved = "consilium/night-moved", merged = "consilium/night-merged";

// A note alone is insufficient. Match the conversation, card, one approval and
// the app's own report, in journal order. The trial also checks Git and disk.
export function checkCleanupReceipt(history, id, request) {
  assert.ok(request.startsWith("[HUMAN_ONLY] Clear up after finished work"));
  assert.ok(history.every(row => row.conversation === id));
  const cards = history.filter(row => row.requests?.length);
  assert.equal(cards.length, 1);
  const [card] = cards;
  assert.equal(card.sender, "consilium");
  assert.equal(card.kind, "message");
  assert.deepEqual(card.requests, [request]);
  const answers = history.filter(row => row.sender === "human");
  assert.equal(answers.length, 1);
  const [approval] = answers;
  assert.equal(approval.kind, "message");
  assert.equal(approval.text, "Approved: " + request);
  const reports = history.filter(row => row.sender === "consilium" && row.text.startsWith("Deleted "));
  assert.equal(reports.length, 1);
  const [report] = reports;
  assert.equal(report.kind, "system");
  assert.ok(history.indexOf(card) < history.indexOf(approval) && history.indexOf(approval) < history.indexOf(report));
  const stayed = ["late", moved].map(name => "- " + name + " stays: it has changed since you were asked");
  assert.deepEqual(report.text.split("\n").sort(), ["Deleted 2 pieces.", ...stayed].sort());
}

// Check the actual pending action before telling either driver to approve it.
export function checkPendingCleanup(history, card, { id, project, head }) {
  assert.ok(history.every(row => row.conversation === id && row.sender !== "human"));
  const questions = history.filter(row => row.requests?.length);
  assert.equal(questions.length, 1);
  const [question] = questions;
  assert.equal(question.sender, "consilium");
  assert.equal(question.kind, "message");
  assert.ok(!question.via && !question.source_event);
  assert.equal(card.feature, "stale_files");
  assert.equal(card.conversation, id);
  assert.deepEqual(question.requests, [card.request]);
  assert.ok(card.request.startsWith("[HUMAN_ONLY] Clear up after finished work: "));
  assert.match(card.request, /\(once, ask [0-9a-f]{12}\)$/);
  const expected = ["clean", "late", merged, moved].map(name => name.includes("/")
    ? { kind: "branch", name, project, at: head } : { kind: "copy", name, project: "", at: head });
  const byName = (a, b) => a.name.localeCompare(b.name);
  assert.deepEqual([...card.action.items].sort(byName), expected.sort(byName));
  return card.request;
}

export async function runCleanupTrial(drive, temp = tmpdir()) {
  const root = realpathSync(mkdtempSync(join(temp, "consilium-cleanup-")));
  const project = join(root, "project"), profile = join(root, "profile");
  const id = randomUUID(), conversations = join(profile, "conversations");
  const copy = name => join(profile, "night", name, "project");
  const read = file => readFileSync(file, "utf8");
  const write = (file, data) => writeFileSync(file, data, { flag: "wx" });
  mkdirSync(project);
  mkdirSync(conversations, { recursive: true });
  console.log("Fixture", root);
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^GIT_/i.test(key)));
  Object.assign(env, { GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: join(root, "empty.gitconfig"), GIT_TERMINAL_PROMPT: "0" });
  const git = (cwd, ...args) => execFileSync("git", args, { cwd, env, encoding: "utf8", timeout: 15000 }).trim();
  const run = (...args) => git(project, ...args);
  run("init", "-q", "-b", "main");
  write(join(project, ".gitignore"), "target/\n");
  run("add", ".gitignore");
  const commit = title => run("-c", "user.name=Trial", "-c", "user.email=trial@localhost", "commit", "-qm", title);
  commit("Base");
  const base = run("rev-parse", "HEAD");
  write(join(project, "source.txt"), "Tracked\n");
  run("add", "source.txt");
  commit("Current");
  const head = run("rev-parse", "HEAD");
  run("branch", moved, base);
  run("branch", merged, head);
  run("branch", "personal", head);
  const names = ["clean", "late", "spare", "private", "dirty"];
  for (const name of names) {
    const folder = copy(name);
    run("clone", "-q", "--no-tags", "--no-hardlinks", "--", project, folder);
    git(folder, "remote", "remove", "origin");
    git(folder, "switch", "-qc", "consilium/night-" + name);
    git(folder, "update-ref", "refs/consilium/began", head);
    mkdirSync(join(folder, "target"));
    write(join(folder, "target", "output.txt"), "Build\n");
    utimesSync(join(profile, "night", name), new Date(), new Date(Date.now() - 7200000));
  }
  const secret = join(copy("private"), "target", ".env.local");
  const unsaved = join(copy("dirty"), "pending.txt"), late = join(copy("late"), "new.txt");
  write(secret, "Synthetic\n");
  write(unsaved, "Uncommitted\n");
  write(join(profile, "council.json"), JSON.stringify({ members: [], local_joined: [], auto_install_updates: false, auto_update_agent_clis: false,
    auto_update_switchblade: false,
    auto_run_commands: false, auto_continue: false, auto_local_backup: false }));
  write(join(profile, "features.json"), JSON.stringify({ stale_files: true }));
  const now = Date.now(), journal = join(conversations, id + ".jsonl");
  write(join(conversations, id + ".json"), JSON.stringify({ id, title: "Cleanup trial", workspace: project, created: now, updated: now }));
  write(journal, "");
  const events = () => read(journal).split("\n").filter(Boolean).map(line => JSON.parse(line));
  const requests = () => events().flatMap(row => row.requests ?? []);
  const asks = join(profile, "feature-asks");
  const cards = () => existsSync(asks) ? readdirSync(asks).filter(file => file.endsWith(".json")) : [];
  const refs = () => run("for-each-ref", "--format=%(refname:short) %(objectname)", "refs/heads").split(/\r?\n/);
  function verify(movedAt, done = false) {
    const expected = [moved + " " + movedAt, "main " + head, "personal " + head];
    if (!done) expected.push(merged + " " + head);
    assert.deepEqual(refs(), expected.sort());
    assert.equal(run("status", "--porcelain"), "");
    assert.equal(read(join(project, "source.txt")), "Tracked\n");
    for (const name of names) {
      if (done && name === "clean") assert.equal(existsSync(join(profile, "night", name)), false);
      else assert.equal(read(join(copy(name), "target", "output.txt")), "Build\n");
    }
    assert.equal(read(secret), "Synthetic\n");
    assert.equal(read(unsaved), "Uncommitted\n");
  }
  const fixture = { root, profile, id, env };
  const choose = "Select clean, late, " + merged + " and " + moved + ". Leave spare unchecked.";
  await drive("select", fixture, choose + " Pause BEFORE requesting deletion. Press Enter here. ");
  verify(base);
  run("update-ref", "refs/heads/" + moved, head, base);
  await drive("reject", fixture, "Click Delete the chosen. After the selection-changed error, press Enter here. ");
  assert.deepEqual(requests(), []);
  assert.deepEqual(cards(), []);
  verify(head);
  await drive("request", fixture, "Click Look again. " + choose + " Request deletion. BEFORE approving, press Enter here. ");
  const files = cards();
  assert.equal(files.length, 1);
  const card = JSON.parse(read(join(asks, files[0])));
  const request = checkPendingCleanup(events(), card, { id, project, head });
  verify(head);
  write(late, "After review\n");
  run("update-ref", "refs/heads/" + moved, base, head);
  verify(base);
  await drive("approve", { ...fixture, request }, "Approve that card in Cleanup trial. Once the deletion report arrives, press Enter here. ");
  verify(base, true);
  assert.equal(read(late), "After review\n");
  checkCleanupReceipt(events(), id, request);
  console.log("Verified one approval, two deletions and both late changes. The unselected and protected files remain.");
}

async function trial() {
  if (process.argv.length !== 2 || !process.stdin.isTTY) throw new Error("Run interactively without arguments in a disposable account.");
  const ui = createInterface({ input: process.stdin, output: process.stdout });
  try {
    await runCleanupTrial(async (stage, { profile }, prompt) => {
      if (stage === "select") {
        console.log("Launch the installed desktop with CONSILIUM_DATA set to", profile);
        console.log("In Cleanup trial, open Clear up after finished work. Confirm dirty and private stay.");
      }
      await ui.question(prompt);
    });
  } finally {
    ui.close();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await trial();
