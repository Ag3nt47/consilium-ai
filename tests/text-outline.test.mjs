// The outline and the bracket check for languages without a parser here, and the edit of one
// declaration. The hard cases are the ones that look like code and are not.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { bracketFaults, outlineText, textLanguage } from "../scripts/text-outline.mjs";
import { programFault } from "../scripts/syntax-programs.mjs";

let parser = true;
try { await import("typescript-ast"); } catch (cause) { if (cause?.code !== "ERR_MODULE_NOT_FOUND") throw cause; parser = false; }

const at = (name) => fileURLToPath(new URL(`../scripts/${name}`, import.meta.url));
const lines = (...text) => text.join("\n") + "\n";
const rows = (file, text, ...more) => outlineText(file, text, ...more).rows;

const SAMPLES = {
  "a.rs": [lines("use x;", "#[derive(Debug)]", "pub struct One<'a> { text: &'a str }", "impl<'a> One<'a> {", "    /// { not a brace", "    pub fn go(&self) -> char { '{' }", "    fn end(&self) { let s = r#\"}\"}\"#; fn inner() {} }", "}", "const N: [u8; 2] = [1, 2];", "/* fn no() { /* nested */ */", "#[cfg(test)]", "mod tests {", "    #[test]", "    fn works() {}", "}"),
    ["2-3 struct One", "4-8 impl One<'a>", "6 function One.go", "7 function One.end", "9 const N", "11-15 mod tests", "13-14 function tests.works"]],
  "a.py": [lines("import os", "TEXT = '''", "def no(): pass", "'''", "@wraps(", "    'x')", "class A(B):", "    '''Said.'''", "    @property", "    def one(self):", "        def inside(): pass", "        return {", "  'k': 1}", "", "    async def two(self): ...", "", "def main(a,", "  b): return a"),
    ["7-15 class A", "9-13 method A.one", "15 method A.two", "17-18 function main"]],
  "a.go": [lines("package a", "type T[K any] struct {", "\tx int", "}", "func (t *T[K]) Get(i int) string {", "\treturn `func no() {`", "}", "func Free() {}", "const One = 1"),
    ["2-4 type T", "5-7 method T.Get", "8 function Free", "9 const One"]],
  "A.java": [lines("package a;", "public final class A<T> extends B {", "  private int n = f(\"}\");", "  public A() { if (n > 0) { return; } }", "  @Override", "  public <X> Map<String, X> get(int a) throws E { for (;;) {} }", "  interface In { void call(); }", "}"),
    ["2-8 class A", "4 method A.A", "5-6 method A.get", "7 interface A.In"]],
  "a.cpp": [lines("#define OPEN {", "namespace a {", "class B : public C {", " public:", "  int get() const { return 1'000; }", "};", "}", "template <typename T> T a::B::put(T x) {", "  auto s = R\"x(})x\";", "  return x;", "}", "int main(int c, char** v) { if (c) { return 0; } }"),
    ["2-7 namespace a", "3-6 class a.B", "5 function a.B.get", "8-11 function a::B::put", "12 function main"]],
  "a.cs": [lines("namespace A.B;", "public record R(int X);", "class C {", "  string s = @\"C:\\\";", "  [Test]", "  public async Task<int> Go() { return 1; }", "}"),
    ["1 namespace A.B", "2 record R", "3-7 class C", "5-6 method C.Go"]],
  "a.kt": [lines("data class P(val x: Int)", "object O {", "  fun say() = \"${list.map { \"}\" }}\"", "}", "suspend fun <T> List<T>.first(): T {", "  return this[0]", "}"),
    ["1 class P", "2-4 object O", "3 function O.say", "5-7 function first"]],
  "a.css": [lines("/* .no { } */", ".a, .b { color: red; }", "@media (min-width: 1px) {", "  .c::after { content: \"}\"; }", "}"),
    ["2 rule .a, .b", "3-5 at-rule @media (min-width: 1px)", "4 rule @media (min-width: 1px) .c::after"]],
  "a.sh": [lines("say() {", "  echo ${#x} # }", "  cat <<'END'", "no() {", "END", "}", "function other { :; }"), ["1-6 function say", "7 function other"]],
  "a.md": [lines("# One", "text", "## Two", "```", "# not one", "```", "# Three"), ["1-6 h1 One", "3-6 h2 Two", "7 h1 Three"]],
  "a.toml": [lines("x = 1", "[a.b]", "y = \"[no]\"", "[[c]]", "z = [", "  1 ]"), ["2-3 table a.b", "4-6 table c"]],
};

for (const [file, [text, wanted]] of Object.entries(SAMPLES)) {
  test(`${textLanguage(file).name}: declarations with their lines, and nothing from strings or comments`, () => {
    assert.deepEqual(rows(file, text), wanted);
    assert.deepEqual(bracketFaults(file, text), []);
    assert.deepEqual(rows(file, text.replaceAll("\n", "\r\n")), wanted, "with Windows line ends");
  });
}

test("Markdown examples stay inside a fence until a matching closing line", () => {
  for (const mark of ["`", "~"]) {
    const fence = mark.repeat(4);
    const text = lines("# Guide", "   " + fence + "md", fence + "js", "# Example",
      mark.repeat(3), "## Short", mark === "~" ? "````" : "~~~~", "## Other",
      "\t" + fence, "## Indented", "  " + fence + mark + "\t", "# Keep");
    for (const source of [text, text.replaceAll("\n", "\r\n")]) {
      assert.deepEqual(rows("guide.md", source), ["1-11 h1 Guide", "12 h1 Keep"]);
      assert.deepEqual(rows("guide.md", source, "Guide"), []);
    }
  }
  assert.deepEqual(rows("guide.mdx", lines("```inline```", "# Visible", "~~~`info`", "# Hidden")), ["2-4 h1 Visible"]);
});

test("a scope, a filter and the cap work as in the JavaScript outline", () => {
  const [text] = SAMPLES["a.rs"];
  assert.deepEqual(rows("a.rs", text, "tests"), ["13-14 function tests.works"]);
  assert.deepEqual(rows("a.rs", text, undefined, "GO"), ["6 function One.go"]);
  assert.throws(() => outlineText("a.rs", text, "missing"), /“missing” is not declared/);
  const many = outlineText("a.go", Array.from({ length: 105 }, (_, n) => `func F${n}() {}`).join("\n"));
  assert.deepEqual([many.rows.length, many.omitted], [100, 5]);
  assert.equal(textLanguage("notes.txt"), null);
});

test("what does not close is named with its line, and what is in doubt is not", () => {
  assert.deepEqual(bracketFaults("a.rs", "fn a() {\n  if x {\n}\n"), ["1: This “{” never closes."]);
  assert.deepEqual(bracketFaults("a.go", "func a() {\n  b(1]\n}\n"), ["2: This “]” meets a “(” of line 2."]);
  assert.deepEqual(bracketFaults("A.java", "class A {\n  String s = \"open;\n}\n"), ["2: This string does not close on its line."]);
  assert.deepEqual(bracketFaults("a.css", ".a { }\n}\n"), ["2: This “}” closes nothing."]);
  assert.deepEqual(bracketFaults("a.c", "#if A\nint f() {\n#else\nint g() {\n#endif\n}\n"), [], "two beginnings, one end");
  assert.deepEqual(bracketFaults("a.sh", "case x in a) ;; esac\n"), []);
});

const have = (program, ...args) => spawnSync(program, args, { encoding: "utf8" }).status === 0;
function folder(run) {
  const place = mkdtempSync(join(tmpdir(), "consilium-symbols-"));
  try { return run(place, (file, text) => { writeFileSync(join(place, file), text); return join(place, file); }); } finally { rmSync(place, { recursive: true, force: true }); }
}

test("a language's own program is asked, runs nothing, and is not missed when absent", () => {
  folder((place, write) => {
    const cases = [
      ["bash", ["-c", ":"], "a.sh", "touch ran\nshopt -s extglob\ncase x in !(a|b)) ;; esac\n", "if true; then\n  echo 1\n"],
      ["gofmt", ["-h"], "a.go", "package a\n\nfunc a() {}\n", "package a\nfunc a() {\n  b(\n}\n"],
      ["php", ["-v"], "a.php", "<?php touch('ran');\n", "<?php function a( {\n"],
      ["ruby", ["-v"], "a.rb", "BEGIN { File.write('ran', '') }\nputs 1\n", "def a\n  if\nend\n"],
      [process.platform === "win32" ? "python" : "python3", ["-c", "1"], "a.py", "open('ran', 'w')\n", "def a(:\n  pass\n"],
    ];
    for (const [program, probe, file, right, wrong] of cases) {
      // gofmt answers its own help with an error.
      if (spawnSync(program, probe).error || (program !== "gofmt" && !have(program, ...probe)) || (program === "bash" && process.platform === "win32")) continue;
      assert.equal(programFault(write(file, right), right), "", program);
      assert.match(programFault(write(file, wrong), wrong) ?? "null", /^\d+: \S/, program);
    }
    assert.equal(existsSync(join(place, "ran")), false, "reading a file must not run it");
    const zsh = "#!/bin/zsh\nif true; then\n";
    assert.equal(programFault(write("z.sh", zsh), zsh), null, "another shell's script");
  });
});

const edit = (...args) => spawnSync(process.execPath, [at("symbol-edit.mjs"), ...args], { encoding: "utf8" });
const markOf = (result) => /mark (\w+)/.exec(result.stdout)?.[1];

test("a Markdown edit cannot select a fenced heading or overwrite the following section", () => {
  folder((place, write) => {
    const next = "# Keep\r\nImportant\r\n";
    const file = write("guide.md", "# Guide\r\n```md\r\n```js\r\n# Example\r\n```\r\n" + next);
    const example = edit(file, "Example");
    assert.equal(example.status, 1);
    assert.match(example.stderr, /does not declare "Example"/);
    const read = edit(file, "Guide");
    assert.match(read.stdout, /1-5 h1 Guide, mark/);
    const done = edit(file, "Guide", "--mark", markOf(read), "--with", write("new.txt", "# Guide\nUpdated\n"));
    assert.equal(done.status, 0, done.stderr);
    assert.equal(readFileSync(file, "utf8"), "# Guide\r\nUpdated\r\n" + next);
  });
});

test("one declaration is replaced and everything around it stays as it was", () => {
  folder((place, write) => {
    const file = write("a.rs", "fn a() {\r\n    1;\r\n}\r\n\r\nimpl B {\r\n    fn c() { 2; }\r\n}\r\n");
    const read = edit(file, "B.c");
    assert.match(read.stdout, /a\.rs" 6 function B\.c, mark [0-9a-f]{12}\n    fn c\(\) \{ 2; \}/);
    const done = edit(file, "B.c", "--mark", markOf(read), "--with", write("new.txt", "    fn c() {\n        3;\n    }\n"));
    assert.equal(done.status, 0, done.stderr);
    assert.equal(readFileSync(file, "utf8"), "fn a() {\r\n    1;\r\n}\r\n\r\nimpl B {\r\n    fn c() {\r\n        3;\r\n    }\r\n}\r\n");
    // Where the packages are not installed there is no parser for these files.
    if (!parser) return;
    const script = write("a.ts", "export const one = 1;\nclass K { go() { return 1; } }\n");
    assert.equal(edit(script, "K.go", "--mark", markOf(edit(script, "K.go")), "--with", write("new.txt", "go() { return 2; }")).status, 0);
    assert.equal(readFileSync(script, "utf8"), "export const one = 1;\nclass K { go() { return 2; } }\n");
  });
});

test("an edit that is stale, unclear or broken leaves the file alone", () => {
  folder((place, write) => {
    const text = "fn a() { 1; }\nmod x { fn a() {} }\n#[cfg(y)]\nfn twice() {}\n#[cfg(not(y))]\nfn twice() {}\n", file = write("a.rs", text);
    const mark = markOf(edit(file, "a")), fresh = (value) => write("new.txt", value);
    const refused = (name, given, value, why) => {
      const result = edit(file, name, "--mark", given, "--with", fresh(value));
      assert.equal(result.status, 1); assert.match(result.stderr, why); assert.equal(readFileSync(file, "utf8"), text);
    };
    refused("a", "000000000000", "fn a() {}", /not as it was when it was read/);
    refused("a", mark, "fn a() { if x { }", /no longer be whole/);
    refused("a", mark, "fn b() {}", /does not declare "a"/);
    refused("a", mark, "fn a() {}\nfn a() {}", /declares "a" 2 times/);
    refused("a", mark, " \n", /new text is empty/);
    assert.match(edit(file, "twice").stderr, /declares "twice" 2 times, on lines 3, 5/);
    assert.match(edit(file, "nothing").stderr, /does not declare "nothing"/);
    assert.deepEqual(readdirSync(place).sort(), ["a.rs", "new.txt"], "no draft is left behind");
    if (process.platform !== "win32") {
      symlinkSync(file, join(place, "link.rs"));
      assert.equal(edit(join(place, "link.rs"), "a", "--mark", mark, "--with", fresh("fn a() { 4; }")).status, 0);
      assert.ok(lstatSync(join(place, "link.rs")).isSymbolicLink());
      assert.match(readFileSync(file, "utf8"), /^fn a\(\) \{ 4; \}/);
    }
  });
});

test("the preflight checks the other languages too", () => {
  folder((place, write) => {
    const git = (...args) => assert.equal(spawnSync("git", args, { cwd: place }).status, 0);
    git("init", "-q");
    write("good.rs", "fn a() {}\n"); write("bad.css", ".a {\n"); write("notes.md", "# {\n");
    const result = spawnSync(process.execPath, [at("local-preflight.mjs"), "--json", "--changed"], { cwd: place, encoding: "utf8" });
    const report = JSON.parse(result.stdout);
    assert.deepEqual([result.status, report.syntaxChecked, report.syntaxErrors], [1, 2, [{ path: "bad.css", message: "Parse error at 1: This “{” never closes." }]]);
  });
});
