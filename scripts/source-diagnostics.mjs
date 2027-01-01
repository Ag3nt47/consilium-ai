import { SOURCE_LIMIT, supportedSourceExtensions } from "./source-outline.mjs";

export const MAX_SOURCE_FILES = 16;
const MAX_DIAGNOSTICS = 40;

export function validateSelection(files) {
  if (!files.length || files.length > MAX_SOURCE_FILES) throw new Error("Choose 1 to 16 JavaScript or TypeScript files.");
  const names = new Set();
  let total = 0;
  for (const { name, size } of files) {
    const key = name.toLowerCase();
    if (name.length > 255 || /[/:\\\u0000-\u001f\u007f]/.test(name) || !supportedSourceExtensions.has(key.slice(key.lastIndexOf(".")))) {
      throw new Error("Select JavaScript or TypeScript files from a single folder.");
    }
    if (names.has(key)) throw new Error("Each selected file must have a different name.");
    names.add(key);
    total += size;
    if (!Number.isSafeInteger(total) || total > SOURCE_LIMIT) throw new Error("The selected files and drafts can total at most 1 MiB.");
  }
}

// TypeScript indexes UTF-16 code units. Comparing the common ends gives one conservative
// change range even for a paste with multiple edits. No snapshot retains its predecessor.
function draftSnapshot(ts, text) {
  const snapshot = ts.ScriptSnapshot.fromString(text);
  snapshot.getChangeRange = previous => {
    if (!previous) return undefined;
    const old = previous.getText(0, previous.getLength());
    const limit = Math.min(old.length, text.length);
    let start = 0, suffix = 0;
    while (start < limit && old[start] === text[start]) start++;
    while (suffix < limit - start && old[old.length - 1 - suffix] === text[text.length - 1 - suffix]) suffix++;
    return ts.createTextChangeRange(ts.createTextSpan(start, old.length - start - suffix), text.length - start - suffix);
  };
  return snapshot;
}

/** A virtual TypeScript project. Never fall back to ts.sys, Node, project plugins or tsconfig.
 * Only sibling files explicitly selected by the user and bundled declarations are readable. */
function openProject(ts, names, libraries) {
  const contents = new Map();
  let revision = 0;
  for (const [path, text] of Object.entries(libraries)) {
    const name = path.split("/").pop();
    if (/^lib\.[a-z0-9.]+\.d\.ts$/.test(name)) contents.set("/lib/" + name, {
      text, version: "0", snapshot: ts.ScriptSnapshot.fromString(text),
    });
  }
  if (!contents.has("/lib/lib.es5.d.ts") || !contents.has("/lib/lib.es2021.full.d.ts")) {
    throw new Error("The bundled TypeScript library could not be loaded.");
  }
  const options = {
    noEmit: true, allowJs: true, checkJs: true, strict: true, skipLibCheck: true, types: [],
    module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler,
    target: ts.ScriptTarget.ES2021, jsx: ts.JsxEmit.Preserve, allowImportingTsExtensions: true,
  };
  const service = ts.createLanguageService({
    getCompilationSettings: () => options,
    getCurrentDirectory: () => "/workspace",
    getDefaultLibFileName: () => "/lib/lib.es2021.full.d.ts",
    getScriptFileNames: () => names,
    getProjectVersion: () => String(revision),
    getScriptVersion: path => contents.get(path)?.version ?? "",
    getScriptSnapshot: path => contents.get(path)?.snapshot,
    fileExists: path => contents.has(path),
    readFile: path => contents.get(path)?.text,
    directoryExists: path => ["/", "/workspace", "/lib"].includes(path),
    useCaseSensitiveFileNames: () => true,
  });
  function check(files) {
    for (const [index, path] of names.entries()) {
      const { text } = files[index];
      if (contents.get(path)?.text !== text) {
        contents.set(path, { text, version: String(++revision), snapshot: draftSnapshot(ts, text) });
      }
    }
    // A changed export can invalidate a previously clean importer. Query every file and let
    // TypeScript reuse the unchanged syntax trees and recompute affected types.
    const issues = [];
    let total = 0;
    for (const [index, path] of names.entries()) {
      const syntax = service.getSyntacticDiagnostics(path);
      // Syntax errors often cause a cascade of misleading type errors in the same file.
      for (const item of syntax.length ? syntax : service.getSemanticDiagnostics(path)) {
        total++;
        if (issues.length >= MAX_DIAGNOSTICS) continue;
        const start = item.start ?? 0;
        const { line, character } = item.file.getLineAndCharacterOfPosition(start);
        const message = ts.flattenDiagnosticMessageText(item.messageText, " ").replace(/\s+/g, " ");
        issues.push({
          index, name: files[index].name, line: line + 1, column: character + 1, start, length: item.length ?? 0,
          kind: syntax.length ? "syntax" : "type", code: item.code,
          message: message.length > 300 ? message.slice(0, 299) + "…" : message,
        });
      }
    }
    return { issues, omitted: total - issues.length };
  }
  return { names, check, dispose: () => service.dispose() };
}

// Cache one validated selection in memory. A new file list needs fresh import resolution,
// including when a formerly missing module is added or removed.
export function createDiagnosticSession(ts, libraries) {
  const encoder = new TextEncoder();
  let project;
  function dispose() {
    project?.dispose();
    project = undefined;
  }
  function check(files) {
    try {
      validateSelection(files.map(({ name, text }) => ({ name, size: encoder.encode(text).length })));
      const names = files.map(({ name }) => "/workspace/" + name);
      if (!project || project.names.length !== names.length || names.some((name, i) => name !== project.names[i])) {
        dispose();
        project = openProject(ts, names, libraries);
      }
      return project.check(files);
    } catch (failure) {
      dispose();
      throw failure;
    }
  }
  return { check, dispose };
}

export function sourceDiagnostics(ts, files, libraries) {
  const session = createDiagnosticSession(ts, libraries);
  try {
    return session.check(files);
  } finally {
    session.dispose();
  }
}

export function formatDiagnostic(issue) {
  return issue.name + ":" + issue.line + ":" + issue.column + " · TS" + issue.code + " · " + issue.message;
}
