import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import {
  DOORS, SHOWS, doorAbout, doorLabel, filterAdapters, guidanceWords, lookedWords, sortAdapters, sourceLabel, stateLabel, summaryWords,
  triedMark, triedWords, versionWords,
} from "../src/app-harness.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const adapter = (over = {}) => ({
  id: "blender", name: "Blender", door: "scripting", source: "built-in", found: null, version: null, version_from: null,
  can: ["import and export models", "render stills and animation"], command: "blender --background --python {script}",
  script: "{script} is a Python file that uses bpy", result: "The files the script writes.", cautions: ["A render can take minutes."],
  unverified: null, tried: "script-only", ...over,
});

const list = [
  adapter(),
  adapter({ id: "ffmpeg", name: "ffmpeg", door: "command-line", found: "/usr/bin/ffmpeg", version: "6.1.1", version_from: "asked", tried: "ran", can: ["convert and compress media"] }),
  adapter({ id: "unity", name: "Unity", found: "/opt/Unity/2022.3.45f1/Editor/Unity", version: "2022.3.45f1", version_from: "folder", tried: "not-run", can: ["build the project"] }),
  adapter({ id: "obs", name: "OBS Studio", door: "remote-control", command: null, tried: "not-run", can: ["switch scenes"] }),
  adapter({ id: "inkscape", name: "Inkscape", door: "command-line", source: "own", found: "/usr/bin/inkscape", tried: "not-run", can: ["turn an SVG drawing into a PNG"] }),
  adapter({ id: "davinci-resolve", name: "DaVinci Resolve", tried: "not-run", unverified: "The -l py3 argument was not checked.", can: ["queue renders"] }),
  adapter({ id: "aseprite", name: "aseprite", door: "command-line", source: "own", tried: "not-run", can: ["export sprite sheets"] }),
];

test("found apps come first, built-in before the person's own, then by name", () => {
  assert.deepEqual(sortAdapters(list).map((item) => item.id), ["ffmpeg", "unity", "inkscape", "blender", "davinci-resolve", "obs", "aseprite"]);
  // The list it was given is left as it was.
  assert.equal(list[0].id, "blender");
  assert.deepEqual(sortAdapters(undefined), []);
});

test("the list narrows to found or missing apps, and to words in a name, a door or what an app can do", () => {
  assert.deepEqual(filterAdapters(list, { show: "found" }).map((item) => item.id), ["ffmpeg", "unity", "inkscape"]);
  assert.deepEqual(filterAdapters(list, { show: "missing" }).map((item) => item.id), ["blender", "obs", "davinci-resolve", "aseprite"]);
  assert.equal(filterAdapters(list).length, list.length);
  assert.deepEqual(filterAdapters(list, { text: "RENDER" }).map((item) => item.id), ["blender", "davinci-resolve"]);
  assert.deepEqual(filterAdapters(list, { text: "remote control" }).map((item) => item.id), ["obs"]);
  assert.deepEqual(filterAdapters(list, { show: "found", text: "command line" }).map((item) => item.id), ["ffmpeg", "inkscape"]);
  assert.deepEqual(filterAdapters(list, { text: "nothing like this" }), []);
  assert.deepEqual(SHOWS.map((item) => item.id), ["all", "found", "missing"]);
});

test("each adapter says whether it was found, its version and where that came from", () => {
  const [blender, ffmpeg, unity, , inkscape] = list;
  assert.equal(stateLabel(blender), "Not found");
  assert.equal(stateLabel(ffmpeg), "Found");
  assert.equal(versionWords(blender), "");
  assert.equal(versionWords(ffmpeg), "version 6.1.1");
  assert.equal(versionWords(unity), "version 2022.3.45f1, read from its folder's name");
  // A program the person's own file names is never started, and the list says so.
  assert.equal(versionWords(inkscape), "version not known: Consilium does not start a program that an adapter file names");
  assert.equal(versionWords(adapter({ found: "/usr/bin/blender" })), "version not known");
  assert.equal(sourceLabel("built-in"), "Built in");
  assert.equal(sourceLabel("own"), "Your own adapter");
});

test("a command form that was not run says so, and an unverified one says that first", () => {
  const [blender, ffmpeg, unity, , inkscape, resolve] = list;
  assert.equal(triedMark(ffmpeg), "");
  assert.match(triedWords(ffmpeg), /was run on a real job/);
  assert.equal(triedMark(blender), "Command line not run");
  assert.match(triedWords(blender), /The command line itself was not run\./);
  assert.equal(triedMark(unity), "Not run");
  assert.match(triedWords(unity), /Not run when the adapter was written\./);
  assert.equal(triedMark(resolve), "Unverified");
  assert.equal(triedMark(inkscape), "");
  assert.match(triedWords(inkscape), /Your own adapter: Consilium has not tried this command form\./);
  assert.equal(triedMark(adapter({ source: "own", unverified: "not sure" })), "Unverified");
});

test("the doors are in order of how dependable they are, with screen control left out", () => {
  assert.deepEqual(DOORS.map((door) => door.id), ["scripting", "command-line", "remote-control"]);
  assert.equal(doorLabel("command-line"), "Command line");
  assert.equal(doorLabel("some-new-door"), "some new door");
  assert.match(doorAbout("remote-control"), /Described only/);
  assert.equal(doorAbout("unknown"), "");
});

test("the summary counts the apps found and the files refused", () => {
  const view = { folder: "/data/app-harness", scanned_at: 1_700_000_000_000, adapters: list, refused: [], guidance: "" };
  assert.equal(summaryWords(view), "3 of 7 apps found on this computer.");
  assert.equal(
    summaryWords({ ...view, refused: [{ file: "old.json", reason: "not a valid adapter" }] }),
    "3 of 7 apps found on this computer. 1 adapter file was refused and is not shown to any AI.",
  );
  assert.match(summaryWords({ ...view, refused: [{}, {}] }), /2 adapter files were refused and are not shown to any AI\./);
  assert.equal(summaryWords({ ...view, adapters: [list[0]] }), "0 of 1 app found on this computer.");
  assert.equal(summaryWords(null), "0 of 0 apps found on this computer.");
  const at = 1_700_000_000_000;
  assert.equal(lookedWords(at, at + 20_000), "Looked a moment ago.");
  assert.equal(lookedWords(at, at + 60_000), "Looked 1 minute ago.");
  assert.equal(lookedWords(at, at + 59 * 60_000), "Looked 59 minutes ago.");
  assert.equal(lookedWords(at, at + 3 * 3_600_000), "Looked 3 hours ago.");
  assert.equal(lookedWords(at, at + 49 * 3_600_000), "Looked 2 days ago.");
  // A clock put back never gives a time in the future, and no look gives no words.
  assert.equal(lookedWords(at, at - 5_000), "Looked a moment ago.");
  assert.equal(lookedWords(0), "");
  assert.equal(guidanceWords(view), "No app was found, so the AIs are told nothing about apps.");
  assert.equal(guidanceWords({ ...view, guidance: "\n\nApps on this computer you can drive:\n- ffmpeg" }), "Apps on this computer you can drive:\n- ffmpeg");
});

test("the window, the commands, the demo and the back end name the same things", () => {
  const rust = read("src-tauri/src/app_harness.rs");
  const lib = read("src-tauri/src/lib.rs");
  const api = read("src/api.ts");
  const demo = read("src/demo.ts");
  const app = read("src/App.tsx");
  const panel = read("src/AppHarness.tsx");
  for (const [call, command] of [
    ["appHarness", "app_harness_list"], ["refreshAppHarness", "app_harness_refresh"], ["openAppHarnessFolder", "app_harness_open_folder"],
  ]) {
    assert.match(api, new RegExp(`${call}: \\(\\) => invoke<[^>]+>\\("${command}"\\)`));
    assert.match(demo, new RegExp(`${call}: async`));
    assert.match(lib, new RegExp(`^\\s+app_harness::${command},$`, "m"));
    assert.match(rust, new RegExp(`#\\[tauri::command\\]\\npub (?:async )?fn ${command}\\(`));
    assert.ok(panel.includes(`api.${call}(`), call);
  }
  // The names the back end sends are the ones the window words.
  const variants = (name) => rust.match(new RegExp(`pub enum ${name} \\{([\\s\\S]*?)\\n\\}`))[1].match(/^\s+[A-Z]\w+,/gm)
    .map((line) => line.trim().replace(",", "").replace(/[A-Z]/g, (letter, at) => (at ? "-" : "") + letter.toLowerCase()));
  assert.deepEqual(variants("Door"), DOORS.map((door) => door.id));
  assert.deepEqual(variants("Tried"), ["ran", "script-only", "not-run"]);
  assert.deepEqual(variants("Source"), ["built-in", "own"]);
  assert.deepEqual(variants("VersionFrom"), ["asked", "folder"]);
  // Settings → Tools holds the list; App.tsx only loads and mounts it.
  assert.match(app, /const AppHarness = lazy\(\(\) => import\("\.\/AppHarness"\)\);/);
  assert.match(app, /<NetworkDisplays \/>\s+<AppHarness pilots=\{pilots\} \/>\s+<\/Suspense>/);
  assert.match(panel, /shown\.map\(\(adapter\)[\s\S]*<CatalogPilot menu=\{pilots\} harness=\{appHarness\(adapter\)\} \/>/);
  assert.equal(app.match(/AppHarness/g).length, 3);
  for (const words of [
    "An adapter runs nothing by itself.",
    "puts the command in a command box, which you approve like any other",
    "it never starts a program that one of your own adapter files names",
    "Open the adapters folder", "Refused adapter files", "They are not shown to any AI.", "What the AIs are told",
  ]) {
    assert.ok(panel.includes(words), words);
  }
  // The demo has an adapter of each kind the window words, and a refused file.
  for (const part of ['tried: "ran"', 'tried: "script-only"', 'tried: "not-run"', 'source: "own"', 'door: "remote-control"', "refused: [{ file:"]) {
    assert.ok(demo.includes(part), part);
  }
});

test("the AIs are told about apps only through the kept look, after the command box rules", () => {
  const rust = read("src-tauri/src/app_harness.rs");
  const prompt = read("src-tauri/src/prompt.rs");
  const engine = read("src-tauri/src/engine.rs");
  const focus = read("src-tauri/src/local_focus.rs");
  assert.match(prompt, /s\.push_str\(&crate::app_harness::guidance_for\(ctx\.workspace\.is_some\(\), ctx\.access\)\);\n\s+for guide in \[Guide::Files,/);
  assert.match(engine, /prompt::command_box_coding\([^\n]+\n\s+\/\/[^\n]+\n\s+system\.push_str\(&crate::app_harness::guidance\(\)\);/);
  assert.match(focus, /if ctx\.workspace\.is_some\(\) \{\n\s+\/\/[^\n]+\n\s+s\.push_str\(&crate::app_harness::guidance_about\(&topic\)\);/);
  // A prompt reads what the last look kept. Only the start of the app, the terminal's chat and
  // ask commands, and the window's two commands ever look.
  const sources = readdirSync(new URL("../src-tauri/src/", import.meta.url), { recursive: true }).map(String)
    .filter((name) => name.endsWith(".rs")).map((name) => name.replaceAll("\\", "/"));
  const callers = (call) => sources.filter((name) => name !== "app_harness.rs" && name !== "app_harness_tests.rs" && read(`src-tauri/src/${name}`).includes(call)).sort();
  assert.deepEqual(callers("app_harness::warm("), ["cli.rs", "lib.rs"]);
  assert.deepEqual(callers("app_harness::refresh("), []);
  assert.deepEqual(callers("app_harness::"), ["cli.rs", "engine.rs", "lib.rs", "local_focus.rs", "prompt.rs"]);
  // The module starts one kind of program only: a built-in adapter's version question, through
  // the same bounded runner the local scout uses. It has no other way to start anything.
  assert.equal(rust.match(/run_with_timeout\(/g).length, 1);
  assert.doesNotMatch(rust, /Command::new|std::process|tokio::process|runcmd::/);
  assert.match(rust, /known\.source == Source::BuiltIn && !known\.adapter\.version\.args\.is_empty\(\)/);
  // The rule names the command box time limit, so it has to stay the real one.
  assert.match(rust, /A box stops after 10 minutes\./);
  assert.match(read("src-tauri/src/runcmd.rs"), /^const TIMEOUT: Duration = Duration::from_secs\(600\);$/m);
});

test("the built-in adapter files and the documentation say the same", () => {
  const rust = read("src-tauri/src/app_harness.rs");
  const doc = read("docs/APP_HARNESS.md");
  const files = readdirSync(new URL("../src-tauri/builtin-adapters/", import.meta.url)).filter((name) => name.endsWith(".json")).sort();
  assert.deepEqual(files, [
    "after-effects.json", "artex.json", "autocad.json", "blender.json", "davinci-resolve.json", "decepticon.json", "ffmpeg.json", "freecad.json", "gimp.json", "godot.json",
    "imagemagick.json", "inkscape.json", "krita.json", "libreoffice.json", "mlt.json", "obs.json", "openscad.json", "pent-agi.json", "strix.json", "unity.json", "unreal.json",
  ]);
  const programs = {
    blender: "blender", ffmpeg: "ffmpeg", godot: "godot", unreal: "UnrealEditor-Cmd", unity: "Unity", "davinci-resolve": "fuscript",
    freecad: "freecadcmd", openscad: "openscad", imagemagick: "magick", inkscape: "inkscape", gimp: "gimp-console", mlt: "melt", krita: "krita",
    libreoffice: "soffice", "after-effects": "aerender", autocad: "accoreconsole",
    artex: "artex", strix: "strix", decepticon: "decepticon", "pent-agi": "pentagi",
  };
  // The systems an app does not exist for.
  const absent = { "after-effects": ["linux"], autocad: ["macos", "linux"] };
  // Each app's row of the table, by its name.
  const rows = new Map(doc.split("\n").filter((line) => /^\| .+ \| (?:scripting|command line|remote control) \| /.test(line)).map((line) => [line.split(" | ")[0].slice(2), line]));
  assert.equal(rows.size, files.length);
  for (const file of files) {
    const built = JSON.parse(read(`src-tauri/builtin-adapters/${file}`));
    assert.equal(`${built.id}.json`, file);
    assert.ok(rust.includes(`("${built.id}", include_str!("../builtin-adapters/${file}"), Tried::`), `${file} is embedded`);
    for (const system of ["windows", "macos", "linux"]) {
      const looked = built.find[system].names.length + built.find[system].locations.length > 0;
      assert.equal(looked, !(absent[built.id] ?? []).includes(system), `${file} on ${system}`);
    }
    // Windows' own convert is a disk tool, never ImageMagick.
    assert.ok(!JSON.stringify(built.find.windows).includes("convert"), file);
    // The documentation's table says whether the form was run, and gives each command form exactly.
    const row = rows.get(built.name);
    assert.ok(row, `${built.name} has a row`);
    const tried = rust.match(new RegExp(`\\("${built.id}", [^\\n]+, Tried::(\\w+)\\)`))[1];
    if (tried === "Ran") assert.match(row, /\| Run(?::| on a real job)[^|]+ on Linux\)\.(?: GIMP 3 was not run\.)? \|$/);
    if (tried === "NotRun") assert.match(row, /\| Not run[.,]/);
    if (built.door === "remote-control") {
      assert.deepEqual(built.hand_over.args, []);
    } else {
      assert.ok(doc.includes(`\`${programs[built.id]} ${built.hand_over.args.join(" ")}\``), `${file}: ${built.hand_over.args.join(" ")}`);
    }
    // Only the adapters with an argument written from memory are marked, and the page says so.
    assert.equal(Boolean(built.unverified), ["davinci-resolve", "autocad", "artex", "strix", "decepticon", "pent-agi"].includes(built.id), file);
    assert.equal(row.includes("**unverified**"), Boolean(built.unverified), file);
  }
  assert.match(doc, /marked `unverified` and says so wherever it is\s+shown/);
  // Blender was tried on its script side only; eleven apps are marked as not run.
  assert.match(rust, /\("blender", [^\n]+, Tried::ScriptOnly\),\n\s+\("ffmpeg", [^\n]+, Tried::Ran\),/);
  assert.equal(rust.match(/Tried::NotRun\),$/gm).length, 11);
  assert.equal(rust.match(/Tried::Ran\),$/gm).length, 9);
  assert.match(doc, /The `blender` command line itself was not run\./);
  // The example on the page is the copy-ready file, and both are what the Rust tests accept.
  const example = read("examples/app-harness/graphviz.json").trim();
  assert.ok(doc.includes(`\`\`\`json\n${example}\n\`\`\``), "the documented example is examples/app-harness/graphviz.json");
  assert.ok(read("src-tauri/src/app_harness_tests.rs").includes('include_str!("../../examples/app-harness/graphviz.json")'));
  // The page quotes the caps the code enforces.
  assert.match(rust, /pub\(crate\) const MAX_GUIDANCE_CHARS: usize = 2_000;/);
  assert.match(rust, /const GUIDANCE_DETAIL_CHARS: usize = 1_600;/);
  assert.match(doc, /until the text is\s+1,600 characters long/);
  assert.match(doc, /never longer than 2,000 characters; with three apps it stays under 1,200/);
  assert.match(rust, /const MAX_FILE_BYTES: u64 = 16 \* 1024;/);
  assert.match(rust, /pub\(crate\) const MAX_OWN: usize = 32;/);
  assert.match(doc, /larger than 16 KiB/);
  assert.match(doc, /32 of your own are read/);
  const said = rust.match(/const GUIDANCE_RULE: &str = "\\n([\s\S]*?)";/)[1].replace(/\\\n/g, "");
  assert.ok(doc.includes(said), "the page quotes the rule the AIs are given");
});

test("each example script is named on the page and can be run the way its adapter says", () => {
  const doc = read("docs/APP_HARNESS.md");
  const scripts = readdirSync(new URL("../examples/app-harness/", import.meta.url)).filter((name) => !name.endsWith(".json")).sort();
  assert.deepEqual(scripts, ["blender-scene.py", "freecad-bracket.py", "gimp-poster.scm", "melt-title.mlt", "openscad-bracket.scad"]);
  for (const name of scripts) assert.ok(doc.includes(`(../examples/app-harness/${name})`), name);
  const example = (name) => read(`examples/app-harness/${name}`);
  // FreeCAD imports a script and hides a failure; GIMP waits for ever without the last line.
  assert.doesNotMatch(example("freecad-bracket.py"), /^if __name__/m);
  assert.match(example("freecad-bracket.py"), /sys\.exit\(1\)/);
  assert.match(example("gimp-poster.scm").trimEnd(), /\n\(gimp-quit 0\)$/);
  for (const [name, command] of [
    ["freecad-bracket.py", "freecadcmd freecad-bracket.py"], ["gimp-poster.scm", "gimp-console -i -b - < gimp-poster.scm"],
    ["openscad-bracket.scad", "openscad -o harness_bracket.stl openscad-bracket.scad"], ["melt-title.mlt", "melt melt-title.mlt -consumer avformat:harness_title.mp4"],
  ]) assert.ok(example(name).includes(command), command);
  // The apps with no adapter say why, and what does the job instead.
  for (const app of ["Photoshop", "Illustrator", "Premiere Pro"]) assert.match(doc, new RegExp(`^\\| ${app} \\| [^|]+ \\| [^|]+ \\|$`, "m"));
});
