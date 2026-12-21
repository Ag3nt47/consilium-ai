# Finding the right file and line

Find where something is with one search, then read only those lines. Bash and PowerShell.
Keywords: find, search, where is, locate, grep, which file, look for, read, open, show, definition, usage

## Search for text (bash)

```bash
grep -rn "page_count" src | head -20
```

- `-r` searches folders, `-n` prints line numbers, `head -20` keeps the answer short.
- Only some files: `grep -rn --include="*.rs" "page_count" .`
- Skip big folders: add `--exclude-dir=node_modules --exclude-dir=target --exclude-dir=.git`
- In a Git project this is faster and skips ignored files: `git grep -n "page_count"`
- If `rg` is installed: `rg -n "page_count" src | head -20`

## Search for text (PowerShell)

```powershell
Get-ChildItem src -Recurse -File -Include *.ts,*.tsx | Select-String -Pattern "pageCount" -SimpleMatch | Select-Object -First 20 Path,LineNumber,Line
```

## Find a file by name

```bash
find . -name "pager*" -not -path "./node_modules/*" -not -path "./target/*" -not -path "./.git/*"
```

```powershell
Get-ChildItem -Recurse -File -Filter "pager*" | Where-Object FullName -notmatch 'node_modules|\\target\\|\\.git\\' | Select-Object -First 20 FullName
```

## Read only the lines you need

Lines 40 to 80 of a file:

```bash
sed -n '40,80p' src/pager.rs
```

```powershell
Get-Content src\pager.rs | Select-Object -Skip 39 -First 41
```

With line numbers (bash): `cat -n src/pager.rs | sed -n '40,80p'`

## Find where something is defined

| Language | Search for |
|---|---|
| Rust | `fn name`, `struct Name`, `enum Name`, `impl Name` |
| TypeScript / JavaScript | `function name`, `const name =`, `class Name`, `export .* name` |
| Python | `def name`, `class Name` |
| Go | `func name`, `type Name` |

Example: `grep -rn "fn page_count" src`

## Find what changed

- What is changed and not committed: `git status --short` then `git diff -- path/to/file`
- When a line was added: `git log --oneline -S "page_count" -- src | head`

## Don't

- Don't run `ls -R`, `find .` with no filter, `tree` or `cat` on many files. They flood the
  conversation and push the request out of your memory.
- Don't read a whole file over about 200 lines. Search in it, then read the range.
