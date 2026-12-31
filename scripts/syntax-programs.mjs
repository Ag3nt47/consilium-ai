// Asks a language's own program whether a file parses. None of them runs the file, and one that is
// not installed is simply not asked. src-tauri/src/syntax_programs.rs does the same in the app.
import { spawnSync } from "node:child_process";
import { dirname, extname, resolve } from "node:path";

const PYTHON = "import ast,sys\ntry:\n ast.parse(open(sys.argv[1],'rb').read())\nexcept SyntaxError as e:\n print('%s:%s'%(e.lineno or 0,e.msg));sys.exit(9)";
const PROGRAMS = {
  // Extended patterns are allowed, because a script may switch them on itself further down. The
  // bash of macOS is 3.2 and calls newer syntax an error.
  ".sh": { program: "bash", args: ["-O", "extglob", "-n", "--"], says: /line (\d+): (syntax error.*|unexpected EOF.*)/, only: (text) => !/^#!.*\b(?:zsh|fish|ksh|csh|tcsh)\b/.test(text) && !(process.platform === "darwin" && /;;?&|\|&|&>>|\bcoproc /.test(text)) },
  ".go": { program: "gofmt", args: ["-e", "-l", "--"], says: /:(\d+):\d+: (.+)/ },
  ".php": { program: "php", args: ["-n", "-l"], says: /Parse error: +(.+) in .+ on line (\d+)/, turned: true },
  ".rb": { program: "ruby", args: ["--disable=gems", "-c"], says: /:(\d+): (.*(?:syntax error|unexpected|expected|unterminated).*)/ },
  ".py": { program: process.platform === "win32" ? "python" : "python3", args: ["-I", "-c", PYTHON], says: /^(\d+):(.+)/m },
};
PROGRAMS[".bash"] = PROGRAMS[".sh"];

/** "12: what is wrong", "" when it parses, or null when nothing here could tell. */
export function programFault(file, text) {
  const known = PROGRAMS[extname(file).toLowerCase()];
  if (!known || known.only?.(text) === false) return null;
  const env = { ...process.env, LC_ALL: "C" };
  for (const loads of ["RUBYOPT", "RUBYLIB", "BASH_ENV", "ENV", "PHPRC"]) delete env[loads];
  // Not started in the file's own folder: Windows would take a program of that name from there first.
  const result = spawnSync(known.program, [...known.args, resolve(file)], { cwd: dirname(process.execPath), encoding: "utf8", timeout: 10_000, maxBuffer: 256 * 1024, env });
  if (result.error || result.status === null) return null;
  if (result.status === 0) return "";
  const said = known.says.exec(`${result.stderr}\n${result.stdout}`);
  if (!said) return null;
  return known.turned ? `${said[2]}: ${said[1]}` : `${said[1]}: ${said[2]}`;
}
