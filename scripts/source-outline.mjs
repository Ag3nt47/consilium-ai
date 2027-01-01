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

// One selected file per worker. Filter-only requests reuse its parsed source.
export function createOutlineSession(ts) {
  let source, text;
  return async ({ file, functionName, filter }) => {
    if (file) {
      const previous = source;
      source = text = undefined;
      const extension = /\.[^.]+$/.exec(file.name)?.[0]?.toLowerCase() ?? "";
      const other = textLanguage(file.name);
      if (!supportedSourceExtensions.has(extension) && !other) throw new Error("Choose a JavaScript or TypeScript file, or one in another language that is listed here.");
      if (file.size > SOURCE_LIMIT) throw new Error("Choose a source file up to 1 MiB.");
      if (other) text = { name: file.name, content: await file.text() };
      else source = refreshSource(ts, previous, file.name, await file.text());
    }
    if (text) return outlineText(text.name, text.content, functionName || undefined, filter || undefined);
    if (!source) throw new Error("Choose a source file before building an outline.");
    return outlineSource(ts, source, functionName || undefined, filter || undefined);
  };
}
