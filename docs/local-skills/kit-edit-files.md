# Changing files from a command box

Replace text, insert lines, or write a new file safely, then prove the change with a diff.
Keywords: edit, change, replace, modify, fix, write file, create file, new file, insert, add line, delete line, rename, patch, implement, update

Always: read the exact lines first (see `kit-find-code`), change one file per command box, then
check with `git diff -- FILE`.

## Write an EDIT (first choice for a local AI in Consilium)

Your instructions show the format: the line `EDIT:` with the file's path, the old lines after
SEARCH, the new lines before REPLACE. Write only that, with no command. Consilium finds the old
lines in the file and posts the command that changes them.

Copy the old lines exactly. One EDIT per message. For a new file, use a command box (below).

## Replace exact text with the edit-file tool

It comes with Consilium, needs no other program, and changes the file only when the text is
found exactly once. The exact command for your computer, and what its answers mean, are in
`kit-toolbox`. On Linux and macOS:

```bash
bash "{tools}/edit-file.sh" src/pager.rs <<'EDIT'
    let last = pages - 1;
---- replace with ----
    let last = pages;
EDIT
```

On Windows:

```powershell
@'
    let last = pages - 1;
---- replace with ----
    let last = pages;
'@ | & "{tools}\edit-file.ps1" src\pager.rs
```

## Replace exact text (bash with python3)

Works on Linux and macOS when `python3` is there. It stops if the text is not found exactly once,
so it can never change the wrong place.

```bash
python3 - <<'PY'
import pathlib
p = pathlib.Path("src/pager.rs")
s = p.read_text()
old = """    let last = pages - 1;
"""
new = """    let last = pages;
"""
assert s.count(old) == 1, f"found {s.count(old)} times"
p.write_text(s.replace(old, new))
print("changed", p)
PY
```

Copy `old` exactly from the file, with its spaces. For a one-word change on one line:

```bash
sed -i.bak '44s/pages - 1/pages/' src/pager.rs && rm src/pager.rs.bak
```

(`-i.bak` works on both Linux and macOS; `44` is the line number.)

## Replace exact text (PowerShell)

```powershell
$p = (Resolve-Path src\pager.ts).Path
$s = [IO.File]::ReadAllText($p)
$old = @'
  const last = pages - 1;
'@
$new = @'
  const last = pages;
'@
if (([regex]::Matches($s, [regex]::Escape($old))).Count -ne 1) { throw "old text not found exactly once" }
[IO.File]::WriteAllText($p, $s.Replace($old, $new))
"changed $p"
```

The closing `'@` must start its line. `WriteAllText` keeps the file as UTF-8 with no extra marker.
If the file uses Windows line ends and a several-line `$old` is not found, replace one line at a
time.

## Write a new file

```bash
mkdir -p src/util && cat > src/util/clamp.ts <<'EOF_FILE'
export function clamp(n: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, n));
}
EOF_FILE
```

```powershell
New-Item -ItemType Directory -Force src\util | Out-Null
[IO.File]::WriteAllText((Join-Path (Get-Location) 'src\util\clamp.ts'), @'
export function clamp(n: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, n));
}
'@)
```

Use the quoted form (`<<'EOF_FILE'`, `@'`) so `$` and backticks in the code are kept as written.

## Add lines at the end

```bash
cat >> notes.md <<'EOF_FILE'
- new line
EOF_FILE
```

```powershell
Add-Content notes.md "- new line"
```

## Rename or delete

Use Git so the change is tracked: `git mv old.rs new.rs`, `git rm unused.rs`.

## Check, and undo if it went wrong

- See exactly what changed: `git diff -- src/pager.rs`
- Put one file back as it was at the last commit: `git checkout -- src/pager.rs`

## Don't

- Don't rewrite a whole long file to change a few lines: one slip loses the rest.
- Don't open an editor (`vim`, `nano`, `notepad`, `code`): a command box cannot type into it.
- Don't change files outside the project folder.
