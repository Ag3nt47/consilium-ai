import { outlineText, textLanguage } from "./text-outline.mjs";

export const SOURCE_LIMIT = 1024 * 1024;
export const supportedSourceExtensions = new Set([".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs", ".mts", ".cts"]);

export function parseSourceText(ts, file, text) {
  return checked(ts, ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true));
}

function checked(ts, source) {
  const diagnostic = source.parseDiagnostics[0];
  if (diagnostic) {
    const { line, character } = source.getLineAndCharacterOfPosition(diagnostic.start ?? 0);
    const message = ts.flattenDiagnosticMessageText(diagnostic.messageText, " ");
    throw new Error(`Parse error at ${line + 1}:${character + 1}: ${message}`);
  }
  return source;
}

const ROW_LIMIT = 100;
const clip = (text) => {
  const line = text.replace(/\s+/g, " ");
  return line.length > 140 ? line.slice(0, 139) + "…" : line;
};

function outline(ts, source, statements, filter, symbols) {
  let total = 0;
  const rows = [];
  const add = (node, kind, name) => {
    symbols?.push({ kind, name, from: node.getStart(source), to: node.getEnd() });
    if (filter && !name.toLowerCase().includes(filter)) return;
    total++;
    if (rows.length >= ROW_LIMIT) return;
    const first = source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1;
    const last = source.getLineAndCharacterOfPosition(node.getEnd()).line + 1;
    rows.push(`${first === last ? first : `${first}-${last}`} ${kind} ${clip(name)}`);
  };
  function visit(node, prefix = "") {
    const addSymbol = (kind, name, declaration = node) => add(declaration, kind, prefix + name);
    function addBindings(declaration) {
      if (ts.isIdentifier(declaration.name)) {
        addSymbol("binding", declaration.name.text, declaration);
      } else {
        for (const entry of declaration.name.elements) {
          if (ts.isBindingElement(entry)) addBindings(entry);
        }
      }
    }
    if (ts.isModuleDeclaration(node)) {
      const name = node.name.getText(source);
      addSymbol(ts.isStringLiteral(node.name) ? "module" : "namespace", name);
      if (node.body && ts.isModuleBlock(node.body)) {
        for (const statement of node.body.statements) visit(statement, prefix + name + ".");
      } else if (node.body && ts.isModuleDeclaration(node.body)) {
        visit(node.body, prefix + name + ".");
      }
    } else if ((ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) && node.moduleSpecifier && ts.isStringLiteral(node.moduleSpecifier)) {
      addSymbol(ts.isImportDeclaration(node) ? "import" : "re-export", node.moduleSpecifier.getText(source));
    } else if (ts.isFunctionDeclaration(node)) {
      addSymbol("function", node.name?.text ?? "(anonymous)");
    } else if (ts.isClassDeclaration(node) || ts.isInterfaceDeclaration(node)) {
      const name = node.name?.text ?? "(anonymous)";
      addSymbol(ts.isClassDeclaration(node) ? "class" : "interface", name);
      for (const member of node.members) {
        if (member.name) {
          const computed = ts.isComputedPropertyName(member.name);
          const literal = computed && (ts.isStringLiteral(member.name.expression) || ts.isNumericLiteral(member.name.expression));
          const memberName = computed && !literal ? "[computed]" : member.name.getText(source);
          addSymbol("member", `${name}.${memberName}`, member);
        }
        else if (ts.isConstructorDeclaration(member)) addSymbol("constructor", name, member);
      }
    } else if (ts.isTypeAliasDeclaration(node) || ts.isEnumDeclaration(node)) {
      addSymbol(ts.isTypeAliasDeclaration(node) ? "type" : "enum", node.name.text);
    } else if (ts.isVariableStatement(node)) {
      for (const declaration of node.declarationList.declarations) addBindings(declaration);
    }
  }
  for (const node of statements) visit(node);
  return { rows, omitted: total - rows.length };
}

export function outlineSource(ts, source, functionName, filter) {
  const scope = functionName
    ? source.statements.find((node) => ts.isFunctionDeclaration(node) && node.name?.text === functionName && node.body)
    : undefined;
  if (functionName && !scope) throw new Error("Top-level function with a body not found.");
  return outline(ts, source, scope?.body.statements ?? source.statements, filter?.toLowerCase());
}

/** Every declaration with its place in the text, for an edit of exactly one of them. */
export function sourceSymbols(ts, source) {
  const symbols = [];
  outline(ts, source, source.statements, undefined, symbols);
  return symbols;
}

export function outlineSourceText(ts, file, text, functionName, filter) {
  return outlineSource(ts, parseSourceText(ts, file, text), functionName, filter);
}

// TypeScript measures positions in UTF-16 code units. Keep a single changed range
// even for disjoint edits. Never infer equality from the filename, size or timestamp.
function refreshSource(ts, previous, name, content) {
  if (!previous || previous.fileName !== name) return parseSourceText(ts, name, content);
  const old = previous.text;
  if (old === content) return previous;
  const common = Math.min(old.length, content.length);
  let start = 0, tail = 0;
  while (start < common && old[start] === content[start]) start++;
  while (tail < common - start && old[old.length - tail - 1] === content[content.length - tail - 1]) tail++;
  // Whole replacements leave no nodes to salvage. Some versions of the
  // incremental parser also reject overlapping old node boundaries.
  if (!start && !tail) return parseSourceText(ts, name, content);
  // updateSourceFile consumes the old tree. Only retain the checked replacement.
  const change = { span: { start, length: old.length - start - tail }, newLength: content.length - start - tail };
  let updated;
  try {
    updated = ts.updateSourceFile(previous, content, change);
  } catch {
    return parseSourceText(ts, name, content);
  }
  return checked(ts, updated);
}

// Restrict previews to one AST declaration. A successful parse alone would also accept
// another statement after the replacement, or swallow the next statement into its body.
const DECLARATION_LIMIT = 64 * 1024;
const bytes = (value) => new TextEncoder().encode(value).length;
async function scriptText(file) {
  if (!file.arrayBuffer) return file.text();
  // Keep a UTF-8 BOM in the copy and reject decoding that would corrupt unrelated bytes.
  return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(await file.arrayBuffer());
}

function declaration(ts, source, name) {
  const matches = sourceSymbols(ts, source).filter((symbol) => symbol.name === name);
  if (!matches.length) throw new Error("Use an exact declaration name from the file outline, including its class or namespace.");
  if (matches.length !== 1) throw new Error("More than one declaration has this name. Choose an unambiguous declaration.");
  const { from, to, kind } = matches[0];
  if (to - from > DECLARATION_LIMIT || bytes(source.text.slice(from, to)) > DECLARATION_LIMIT) {
    throw new Error("Choose a declaration up to 64 KiB.");
  }
  const find = (node) => {
    if (node.pos > from || node.end < to) return;
    if (ts.isDeclaration(node) && node.getStart(source) === from && node.end === to) return node;
    return ts.forEachChild(node, find);
  };
  const node = find(source);
  if (!node?.name || ts.isComputedPropertyName(node.name) || ts.isBindingElement(node) ||
    kind === "import" || kind === "re-export") {
    throw new Error("Choose a named declaration, simple variable or non-computed member.");
  }
  return { name, kind, node, from, to };
}

// Limit nested names as well. A replacement may change an implementation but cannot
// introduce a second named function, binding or member inside the selected declaration.
function nestedNames(ts, source, root) {
  const names = [];
  const visit = (node) => {
    if (ts.isDeclaration(node) && node.name && !ts.isParameter(node) && !ts.isTypeParameterDeclaration(node)
        && !ts.isPropertyAssignment(node) && !ts.isShorthandPropertyAssignment(node)) {
      names.push(node.kind + ":" + node.name.getText(source));
    }
    ts.forEachChild(node, visit);
  };
  ts.forEachChild(root, visit);
  return names.sort();
}

function preview(ts, source, selected, fresh) {
  if (!fresh.trim()) throw new Error("Enter a replacement for the declaration.");
  if (fresh.length > DECLARATION_LIMIT || bytes(fresh) > DECLARATION_LIMIT) throw new Error("Keep the replacement within 64 KiB.");
  const { text, fileName } = source;
  const { from, to, name } = selected;
  const ends = text.includes("\r\n") ? "\r\n" : "\n";
  const replacement = fresh.trim().replace(/\r\n?|\n/g, ends);
  const whole = text.slice(0, from) + replacement + text.slice(to);
  if (whole === text) throw new Error("This replacement makes no change.");
  if (bytes(whole) > SOURCE_LIMIT) throw new Error("The edited copy would exceed 1 MiB.");
  // The incremental path consumes its previous tree. A tentative edit must leave it alone.
  const candidate = parseSourceText(ts, fileName, whole);
  if (/\.[cm]?jsx?$/i.test(fileName)) {
    // TypeScript's parser also accepts type syntax in JS. Ask for JS grammar diagnostics
    // with a single in-memory input and no project, library, imports or disk access.
    const host = {
      getSourceFile: (file) => file === fileName ? candidate : undefined,
      getCurrentDirectory: () => "", getCanonicalFileName: (file) => file,
      getDefaultLibFileName: () => "", getNewLine: () => "\n", useCaseSensitiveFileNames: () => true,
      fileExists: () => false, readFile: () => undefined,
    };
    const program = ts.createProgram([fileName], { allowJs: true, noLib: true, noResolve: true, noEmit: true }, host);
    const diagnostic = program.getSyntacticDiagnostics()[0];
    if (diagnostic) throw new Error("Invalid JavaScript. " + ts.flattenDiagnosticMessageText(diagnostic.messageText, " "));
  }
  const next = declaration(ts, candidate, name);
  if (next.from !== from || next.to !== from + replacement.length || next.node.kind !== selected.node.kind ||
      JSON.stringify(nestedNames(ts, source, selected.node)) !== JSON.stringify(nestedNames(ts, candidate, next.node))) {
    throw new Error("Replace exactly the selected declaration. Keep its kind and nested declarations unchanged.");
  }
  return { whole, replacement };
}

// Always suggest a separate, inert text file, including for executable .js sources.
function editedName(name) {
  const leaf = name.split(/[\\/]/).pop();
  const dot = leaf.lastIndexOf(".");
  const stem = leaf.slice(0, dot).replace(/[^a-z0-9_-]+/gi, "-").replace(/^-+|-+$/g, "").slice(0, 80);
  return `edited-${stem || "source"}${leaf.slice(dot).toLowerCase()}.txt`;
}

// One selected file per worker. Filter-only requests reuse its parsed source.
export function createOutlineSession(parser) {
  let ts = typeof parser === "function" ? undefined : parser;
  let source, text, input, selected, draft;
  let revision = 0;
  return async ({ file, functionName, filter, edit }) => {
    if (edit) {
      if (!source || !input || file) throw new Error("Build the JavaScript or TypeScript outline first.");
      if (edit.action === "select") {
        selected = draft = undefined;
        selected = declaration(ts, source, edit.name);
        const { from, to, kind } = selected;
        return { original: source.text.slice(from, to), kind, revision: ++revision,
          start: source.getLineAndCharacterOfPosition(from).line + 1,
          end: source.getLineAndCharacterOfPosition(to).line + 1 };
      }
      if (!selected || edit.revision !== revision) throw new Error("Select the declaration again before editing.");
      let latest;
      try { latest = await scriptText(input); } catch { /* The browser can invalidate a changed file. */ }
      if (latest !== source.text) {
        selected = draft = undefined;
        throw new Error("The selected file changed or became unreadable. Select the file again and rebuild its outline.");
      }
      if (edit.action === "copy" || edit.action === "download") {
        if (!draft || draft.fresh !== edit.fresh) throw new Error("Preview this replacement before exporting.");
        if (edit.action === "copy") return { copy: draft.whole };
        // Blob would silently substitute a replacement character for an unmatched surrogate.
        if (/[\uD800-\uDFFF]/u.test(draft.whole)) throw new Error("The edited text cannot be saved as UTF-8.");
        return { download: draft.whole, filename: editedName(input.name) };
      }
      draft = undefined;
      const result = preview(ts, source, selected, edit.fresh);
      draft = { fresh: edit.fresh, whole: result.whole };
      return { replacement: result.replacement };
    }
    selected = draft = undefined;
    if (file) {
      const previous = source;
      source = text = input = undefined;
      const extension = /\.[^.]+$/.exec(file.name)?.[0]?.toLowerCase() ?? "";
      const other = textLanguage(file.name);
      if (!supportedSourceExtensions.has(extension) && !other) throw new Error("Choose a JavaScript or TypeScript file, or one in another language that is listed here.");
      if (file.size > SOURCE_LIMIT) throw new Error("Choose a source file up to 1 MiB.");
      if (other) text = { name: file.name, content: await file.text() };
      else {
        const content = await scriptText(file);
        ts ??= await parser();
        source = refreshSource(ts, previous, file.name, content);
        input = file;
      }
    }
    if (text) return outlineText(text.name, text.content, functionName || undefined, filter || undefined);
    if (!source) throw new Error("Choose a source file before building an outline.");
    return outlineSource(ts, source, functionName || undefined, filter || undefined);
  };
}
