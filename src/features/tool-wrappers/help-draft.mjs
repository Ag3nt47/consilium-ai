// A draft is only a short list of possible checkboxes. Never carry a pasted
// description, executable path, argument or script into the wrapper generator.
export const MAX_HELP = 65536;
const commands = new Set(["help", "version", "status", "list", "info"]);
const flags = new Set(["--help", "-h, --help", "--version", "-V, --version", "--short", "-s, --short", "--no-color"]);

/** Recognize a narrow subset of conventional --help tables. Ignore prose and examples. */
export function draftFromHelp(text) {
  if (typeof text !== "string" || text.length > MAX_HELP) throw new Error("Use up to 65,536 characters of help text.");
  const lines = text.split(/\r?\n/);
  if (lines.length > 1500 || lines.some((line) => line.length > 1024 || /[\p{Cc}\p{Cf}]/u.test(line.replaceAll("\t", "")))) {
    throw new Error("Use plain help text without terminal formatting, up to 1,500 lines of 1,024 characters each.");
  }
  const found = new Set();
  let name = "";
  let section = "";
  for (const line of lines) {
    const title = line.trim();
    if (/^usage:/i.test(title)) {
      const usage = /^usage:\s+([a-z0-9][a-z0-9_.+-]{0,59})(?:\s|$)/i.exec(title);
      if (!usage || (name && name !== usage[1])) throw new Error("Give the help for one program, with its name after Usage:.");
      name = usage[1];
      section = "";
    } else if (/^(available |sub)?commands:$/i.test(title)) {
      section = "commands";
    } else if (/^(global )?(flags|options):$/i.test(title)) {
      section = "options";
    } else if (title && (!/^\s/.test(line) || title.endsWith(":"))) {
      section = "";
    } else if (section && title) {
      const entry = title.split(/\t| {2,}/, 1)[0].replace(/,\s*/g, ", ");
      if ((section === "commands" ? commands : flags).has(entry)) found.add(entry);
    }
  }
  if (!name) throw new Error("Include the Usage: line with the program name.");
  if (!found.size) throw new Error("No supported commands or flags found. Choose them manually after inspection.");
  return { name, entries: [...found] };
}

/** Match every alias as a group. Only the first name from the inspected record
 * can go back to the existing preview. Pasted names never become grants. */
export function draftChoices(tool, draft) {
  if (!draft || draft.name !== tool.name || tool.read_from !== "its --help" || tool.before.length || tool.allowed.length) return [];
  const match = (items, known) => items.filter((item) => {
    const entry = item.names.join(", ");
    return !item.value && known.has(entry) && draft.entries.includes(entry);
  }).map((item) => item.names[0]);
  return [...match(tool.described.commands, commands), ...match(tool.described.options, flags)];
}
