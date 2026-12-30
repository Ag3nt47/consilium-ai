//! Takes a command line apart without running it: its steps, what each program does with what, and
//! the most far-reaching thing the whole of it would do.
//!
//! It knows the programs in `TABLE`. For any other it says that it does not know it, because a
//! guess here would be read as a promise. It is a help for reading, not a gate: what may run is
//! decided where commands are run.

use serde::Serialize;

/// What a step does to the world, the mildest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    /// Prints something or passes it on.
    Looks,
    /// Runs the project's own code: a build, a test, a script.
    RunsCode,
    Writes,
    /// Reaches another computer.
    Network,
    /// Adds software to this computer or to the project.
    Installs,
    /// Sends work or a release somewhere others see it.
    Publishes,
    /// Stops programs, or changes who may do what or how the system is set.
    System,
    Deletes,
    /// Not in the table.
    Unknown,
}

impl Effect {
    pub fn words(self) -> &'static str {
        match self {
            Effect::Looks => "only reads and prints",
            Effect::RunsCode => "runs code of the project",
            Effect::Writes => "writes files",
            Effect::Network => "reaches another computer",
            Effect::Installs => "installs software",
            Effect::Publishes => "publishes something",
            Effect::System => "changes the system or stops programs",
            Effect::Deletes => "deletes or overwrites for good",
            Effect::Unknown => "does something this table does not know",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Step {
    /// As written.
    pub text: String,
    pub program: String,
    pub does: String,
    pub effect: Effect,
    /// How it follows from the step before: "", "then", "only if that worked", "only if that failed", "with its output", "beside it".
    pub after: &'static str,
    pub options: Vec<String>,
    /// Files, folders and addresses it names.
    pub on: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CommandMap {
    /// The command with secrets masked.
    pub text: String,
    /// One sentence for the whole of it.
    pub intent: String,
    pub effect: Effect,
    pub steps: Vec<Step>,
    pub cautions: Vec<String>,
}

use Effect::*;

/// `(program and the start of its arguments, what it does, effect)`. The longest match counts.
const TABLE: &[(&str, &str, Effect)] = &[
    ("cat", "prints files", Looks), ("head", "prints the start of files", Looks), ("tail", "prints the end of files", Looks), ("less", "shows a file page by page", Looks),
    ("ls", "lists a folder", Looks), ("dir", "lists a folder", Looks), ("pwd", "prints the current folder", Looks), ("cd", "goes to a folder", Looks),
    ("echo", "prints text", Looks), ("printf", "prints text", Looks), ("grep", "looks for text", Looks), ("rg", "looks for text", Looks), ("find", "looks for files", Looks),
    ("wc", "counts lines and words", Looks), ("sort", "sorts lines", Looks), ("uniq", "leaves out repeated lines", Looks), ("cut", "takes columns out of lines", Looks),
    ("tr", "replaces characters", Looks), ("awk", "works on columns of text", Looks), ("sed", "edits text as it passes", Looks), ("jq", "picks values out of JSON", Looks),
    ("diff", "compares files", Looks), ("which", "says where a program is", Looks), ("type", "says what a command is", Looks), ("test", "checks a condition", Looks), ("true", "does nothing", Looks),
    ("ps", "lists running programs", Looks), ("df", "shows free disk space", Looks), ("du", "shows how large folders are", Looks), ("date", "prints the time", Looks), ("sleep", "waits", Looks), ("env", "prints the environment", Looks),
    ("sha256sum", "makes checksums", Looks), ("file", "says what kind a file is", Looks), ("tree", "draws a folder", Looks), ("uname", "names the system", Looks), ("whoami", "names the user", Looks),
    ("get-content", "prints files", Looks), ("get-childitem", "lists a folder", Looks), ("select-string", "looks for text", Looks), ("write-output", "prints text", Looks), ("get-process", "lists running programs", Looks), ("set-location", "goes to a folder", Looks), ("test-path", "checks whether something is there", Looks),
    ("mkdir", "makes a folder", Writes), ("touch", "makes an empty file", Writes), ("cp", "copies files", Writes), ("ln", "makes a link", Writes), ("tee", "writes what passes through to a file", Writes),
    ("mv", "moves or renames files", Writes), ("tar", "packs or unpacks an archive", Writes), ("unzip", "unpacks an archive", Writes), ("zip", "packs an archive", Writes), ("gzip", "packs a file", Writes), ("ffmpeg", "converts sound or video", Writes), ("patch", "applies a patch to files", Writes),
    ("copy-item", "copies files", Writes), ("move-item", "moves files", Writes), ("new-item", "makes a file or folder", Writes), ("set-content", "writes a file", Writes), ("out-file", "writes a file", Writes),
    ("rm", "deletes files", Deletes), ("rmdir", "deletes a folder", Deletes), ("unlink", "deletes a file", Deletes), ("shred", "destroys files", Deletes), ("remove-item", "deletes files", Deletes), ("del", "deletes files", Deletes),
    ("dd", "copies raw blocks, onto a disk if told to", Deletes), ("mkfs", "formats a disk", Deletes), ("truncate", "cuts files", Deletes), ("format", "formats a disk", Deletes),
    ("curl", "asks a web address", Network), ("wget", "downloads from a web address", Network), ("ssh", "opens a shell on another computer", Network), ("scp", "copies files to or from another computer", Network), ("rsync", "keeps two folders the same, also over a network", Network), ("ping", "asks whether a computer answers", Network), ("nc", "opens a network connection", Network), ("invoke-webrequest", "asks a web address", Network), ("iwr", "asks a web address", Network), ("invoke-restmethod", "asks a web address", Network), ("irm", "asks a web address", Network),
    ("kill", "stops a program", System), ("pkill", "stops programs by name", System), ("killall", "stops programs by name", System), ("chmod", "changes who may use files", System), ("chown", "changes who owns files", System), ("systemctl", "controls system services", System), ("launchctl", "controls system services", System), ("reg", "reads or changes the Windows registry", System), ("stop-process", "stops a program", System), ("set-executionpolicy", "changes which scripts may run", System), ("shutdown", "turns the computer off", System), ("reboot", "restarts the computer", System), ("crontab", "sets what runs by itself", System), ("iptables", "changes the firewall", System),
    ("git remote", "lists or changes where the repository is sent", Writes), ("git config", "reads or changes the settings of Git", Writes), ("git blame", "shows who wrote each line", Looks), ("git rev-parse", "names a commit", Looks), ("git ls-files", "lists the files Git knows", Looks), ("git init", "makes a repository", Writes), ("git rm", "deletes files and marks that for the next commit", Deletes), ("git cherry-pick", "copies commits over", Writes), ("git revert", "takes a commit back with a new one", Writes), ("git gc", "clears away what Git no longer needs", Deletes), ("git filter-branch", "rewrites the whole history", Deletes), ("git status", "shows what changed", Looks), ("git log", "shows the history", Looks), ("git diff", "shows changes", Looks), ("git show", "shows a commit", Looks), ("git add", "marks changes for the next commit", Writes), ("git commit", "records a commit", Writes), ("git checkout", "changes the working files to another version", Writes), ("git switch", "changes to another branch", Writes), ("git merge", "joins another branch in", Writes), ("git rebase", "rewrites commits onto another base", Writes), ("git stash", "puts changes aside", Writes), ("git branch", "lists or makes branches", Writes), ("git tag", "lists or makes tags", Writes), ("git worktree", "manages working copies", Writes), ("git apply", "applies a patch", Writes),
    ("git restore", "throws away changes in files", Deletes), ("git reset", "moves the branch, and with --hard throws changes away", Writes), ("git clean", "deletes files Git does not know", Deletes), ("git clone", "copies a repository from a server", Network), ("git fetch", "gets new commits from a server", Network), ("git pull", "gets and joins commits from a server", Network), ("git push", "sends commits to a server", Publishes),
    ("gh", "asks GitHub", Network), ("gh pr create", "opens a pull request", Publishes), ("gh pr merge", "merges a pull request", Publishes), ("gh release create", "publishes a release", Publishes), ("gh repo delete", "deletes a repository", Deletes),
    ("node", "runs a JavaScript program", RunsCode), ("deno", "runs a JavaScript program", RunsCode), ("bun", "runs a JavaScript program", RunsCode), ("python", "runs a Python program", RunsCode), ("python3", "runs a Python program", RunsCode), ("ruby", "runs a Ruby program", RunsCode), ("perl", "runs a Perl program", RunsCode), ("java", "runs a Java program", RunsCode), ("bash", "runs a shell script", RunsCode), ("sh", "runs a shell script", RunsCode), ("zsh", "runs a shell script", RunsCode), ("powershell", "runs a PowerShell script", RunsCode), ("pwsh", "runs a PowerShell script", RunsCode), ("eval", "runs text as a command", RunsCode), ("source", "runs a script in this shell", RunsCode), (".", "runs a script in this shell", RunsCode), ("iex", "runs text as a command", RunsCode), ("invoke-expression", "runs text as a command", RunsCode),
    ("make", "builds a target of the Makefile", RunsCode), ("cmake", "prepares or runs a build", RunsCode), ("go build", "builds Go code", RunsCode), ("go test", "tests Go code", RunsCode), ("go run", "runs Go code", RunsCode), ("go get", "adds a Go module", Installs), ("go install", "installs a Go program", Installs), ("go", "works with Go code", RunsCode),
    ("cargo", "works with Rust code", RunsCode), ("cargo build", "builds Rust code", RunsCode), ("cargo test", "tests Rust code", RunsCode), ("cargo run", "runs Rust code", RunsCode), ("cargo check", "checks Rust code", RunsCode), ("cargo clippy", "looks for mistakes in Rust code", RunsCode), ("cargo add", "adds a crate to the project", Installs), ("cargo install", "installs a Rust program", Installs), ("cargo publish", "publishes a crate", Publishes), ("cargo clean", "deletes what was built", Deletes),
    ("npm", "works with a Node project", RunsCode), ("npm run", "runs a script of package.json", RunsCode), ("npm test", "runs the project's tests", RunsCode), ("npm install", "installs packages, whose own install scripts run too", Installs), ("npm i", "installs packages, whose own install scripts run too", Installs), ("npm ci", "installs the locked packages, whose own install scripts run too", Installs), ("npm publish", "publishes a package", Publishes), ("npx", "runs a package's program, downloading it if it is not here", Installs),
    ("yarn", "installs packages or runs a script", Installs), ("pnpm", "installs packages or runs a script", Installs), ("pnpm run", "runs a script of package.json", RunsCode), ("pip", "works with Python packages", Installs), ("pip3", "works with Python packages", Installs), ("pip install", "installs Python packages", Installs), ("pip list", "lists Python packages", Looks), ("uv", "manages Python packages", Installs), ("brew", "manages programs on this computer", Installs), ("brew list", "lists installed programs", Looks), ("apt", "manages programs on this computer", Installs), ("apt-get", "manages programs on this computer", Installs), ("dnf", "manages programs on this computer", Installs), ("winget", "manages programs on this computer", Installs), ("choco", "manages programs on this computer", Installs), ("scoop", "manages programs on this computer", Installs), ("gem install", "installs a Ruby program", Installs),
    ("docker", "works with containers", RunsCode), ("docker run", "starts a container", RunsCode), ("docker build", "builds an image", RunsCode), ("docker ps", "lists containers", Looks), ("docker images", "lists images", Looks), ("docker pull", "downloads an image", Network), ("docker push", "publishes an image", Publishes), ("docker rm", "deletes containers", Deletes), ("docker rmi", "deletes images", Deletes), ("docker system prune", "deletes what no container uses", Deletes), ("docker compose", "starts or stops a set of containers", RunsCode),
    ("kubectl get", "lists what runs in a cluster", Network), ("kubectl", "works on a cluster", System), ("kubectl delete", "deletes from a cluster", Deletes), ("kubectl apply", "changes a cluster", System), ("terraform plan", "shows what would change", Network), ("terraform apply", "changes real infrastructure", System), ("terraform destroy", "deletes real infrastructure", Deletes),
    ("psql", "works on a database", Network), ("mysql", "works on a database", Network), ("sqlite3", "works on a database file", Writes),
];

/// Programs that only start another one, with the words of their own that may follow.
const IN_FRONT: &[&str] = &["sudo", "doas", "env", "time", "nohup", "nice", "exec", "command", "xargs", "timeout"];

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    /// `>` or `>>` with its file.
    Into(String, bool),
    From(String),
    Sign(&'static str),
}

/// The words and signs of a line, with quotes taken into account.
fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = text.replace("\\\n", " ").chars().collect();
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut redirect: Option<(char, bool)> = None;
    let mut at = 0;
    let end = |word: &mut Option<String>, redirect: &mut Option<(char, bool)>, out: &mut Vec<Token>| {
        if let Some(text) = word.take() {
            out.push(match redirect.take() {
                Some(('>', more)) => Token::Into(text, more),
                Some(_) => Token::From(text),
                None => Token::Word(text),
            });
        }
    };
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        match c {
            '\'' | '"' => {
                let close = (at + 1..chars.len()).find(|i| chars[*i] == c && !(c == '"' && chars[*i - 1] == '\\')).ok_or("A quotation mark is not closed.")?;
                word.get_or_insert_default().extend(&chars[at + 1..close]);
                at = close;
            }
            '\\' if next.is_some_and(|next| " '\"\\|&;<>()$#*".contains(next)) => {
                word.get_or_insert_default().push(chars[at + 1]);
                at += 1;
            }
            // `$(…)` is one word: the command in it is named in a note.
            '$' if next == Some('(') => {
                let mut open = 0;
                let close = (at + 1..chars.len()).find(|i| { match chars[*i] { '(' => open += 1, ')' => open -= 1, _ => {} } open == 0 }).ok_or("A bracket is not closed.")?;
                word.get_or_insert_default().extend(&chars[at..=close]);
                at = close;
            }
            '#' if word.is_none() => while at + 1 < chars.len() && chars[at + 1] != '\n' { at += 1 },
            '\n' | ';' => {
                end(&mut word, &mut redirect, &mut out);
                out.push(Token::Sign("then"));
            }
            '&' if next == Some('&') => { end(&mut word, &mut redirect, &mut out); out.push(Token::Sign("only if that worked")); at += 1; }
            '&' if next == Some('>') => {}
            '|' if next == Some('|') => { end(&mut word, &mut redirect, &mut out); out.push(Token::Sign("only if that failed")); at += 1; }
            '|' => { end(&mut word, &mut redirect, &mut out); out.push(Token::Sign("with its output")); if next == Some('&') { at += 1; } }
            // `2>&1` sends one output to the other and names no file.
            '&' if redirect.is_some() => { redirect = None; word = None; while chars.get(at + 1).is_some_and(|c| c.is_ascii_digit() || *c == '-') { at += 1; } }
            '&' => { end(&mut word, &mut redirect, &mut out); out.push(Token::Sign("beside it")); }
            '>' | '<' => {
                // The digit before it is the number of the output.
                if word.as_deref().is_some_and(|word| word.len() == 1 && word.as_bytes()[0].is_ascii_digit()) { word = None; }
                end(&mut word, &mut redirect, &mut out);
                let twice = next == Some(c);
                redirect = Some((c, twice));
                at += twice as usize;
            }
            '(' | ')' if word.is_none() => {}
            c if c.is_whitespace() => end(&mut word, &mut redirect, &mut out),
            c => word.get_or_insert_default().push(c),
        }
        at += 1;
    }
    end(&mut word, &mut redirect, &mut out);
    Ok(out)
}

fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !name.as_bytes()[0].is_ascii_digit())
}

fn looks_like_place(word: &str) -> bool {
    word.contains(['/', '\\']) || word.contains("://") || word.starts_with('~') || word == "." || word == ".." || word.contains('*')
        || word.rsplit_once('.').is_some_and(|(before, ext)| !before.is_empty() && (1..=5).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) && !ext.bytes().all(|b| b.is_ascii_digit()))
}

fn step(words: &[Token], after: &'static str) -> Option<Step> {
    let mut plain: Vec<String> = Vec::new();
    let (mut notes, mut on, mut written) = (Vec::new(), Vec::new(), false);
    for token in words {
        match token {
            Token::Word(word) => plain.push(word.clone()),
            Token::Into(file, more) => {
                if !file.starts_with("/dev/null") && !file.eq_ignore_ascii_case("nul") && file != "$null" {
                    notes.push(if *more { format!("adds what it prints to {file}") } else { format!("replaces {file} with what it prints") });
                    on.push(file.clone());
                    written = true;
                }
            }
            Token::From(file) => on.push(file.clone()),
            Token::Sign(_) => {}
        }
    }
    let text = plain.join(" ");
    let mut start = 0;
    let mut raised = false;
    while start < plain.len() {
        if assignment(&plain[start]) {
            notes.push(format!("sets {}", plain[start].split('=').next().unwrap_or("")));
        } else if IN_FRONT.contains(&plain[start].as_str()) && start + 1 < plain.len() {
            raised |= matches!(plain[start].as_str(), "sudo" | "doas");
            if plain[start] == "xargs" { notes.push("runs once for what the step before found".into()); }
            // Options of the program in front, and the time of `timeout 10`.
            while plain.get(start + 1).is_some_and(|word| word.starts_with('-') || (plain[start] == "timeout" && word.starts_with(|c: char| c.is_ascii_digit()))) && start + 2 < plain.len() { start += 1; }
        } else {
            break;
        }
        start += 1;
    }
    let args = &plain[start..];
    if args.is_empty() {
        return (written || !notes.is_empty()).then(|| Step { text, program: String::new(), does: "sets up the line".into(), effect: if written { Writes } else { Looks }, after, options: vec![], on, notes });
    }
    let program = args[0].rsplit(['/', '\\']).next().unwrap_or(&args[0]).trim_end_matches(".exe").to_string();
    let own_script = args[0].starts_with("./") || args[0].starts_with(".\\") || args[0].ends_with(".sh") || args[0].ends_with(".ps1");
    // `git -C folder push` is a push: the folder is the value of -C.
    let valued: &[&str] = match program.as_str() { "git" => &["-C", "-c", "--git-dir", "--work-tree"], "npm" => &["--prefix"], "docker" => &["-H", "--context"], "kubectl" => &["-n", "--namespace", "--context"], "cargo" => &["--manifest-path"], _ => &[] };
    let said = std::iter::once(program.to_ascii_lowercase()).chain(args.windows(2).filter(|pair| !pair[1].starts_with('-') && !valued.contains(&pair[0].as_str())).map(|pair| pair[1].clone()).take(2)).collect::<Vec<_>>().join(" ");
    let known = TABLE.iter().filter(|(name, ..)| said == *name || said.strip_prefix(name).is_some_and(|rest| rest.starts_with(' '))).max_by_key(|(name, ..)| name.len());
    let (mut does, mut effect) = match known {
        Some((_, does, effect)) if !own_script => (does.to_string(), *effect),
        _ if own_script => ("runs a script of its own folder".into(), RunsCode),
        _ => ("is not in the table, so read its own help first".into(), Unknown),
    };
    let options: Vec<String> = args[1..].iter().filter(|word| word.starts_with('-') && word.len() > 1).cloned().collect();
    let has = |long: &str, short: char| options.iter().any(|option| option.split('=').next() == Some(long) || (!option.starts_with("--") && option.contains(short)));
    match program.as_str() {
        "sed" | "perl" if options.iter().any(|option| option.starts_with("-i") || option.starts_with("--in-place") || (option.starts_with("-p") && option.contains('i'))) => { does = "changes files in place".into(); effect = effect.max(Writes); }
        "find" if args.iter().any(|word| word == "-delete") => { does = "looks for files and deletes them".into(); effect = Deletes; }
        "find" if args.iter().any(|word| word == "-exec" || word == "-execdir" || word == "-ok") => {
            does = "looks for files and runs a program on each".into();
            effect = RunsCode;
            let from = args.iter().position(|word| ["-exec", "-execdir", "-ok"].contains(&word.as_str())).unwrap_or(0) + 1;
            let inner: Vec<Token> = args[from..].iter().take_while(|word| *word != ";" && *word != "+").cloned().map(Token::Word).collect();
            if let Some(inner) = step(&inner, "") {
                notes.push(format!("each time {} {}", inner.program, inner.does));
                effect = effect.max(inner.effect);
            }
        }
        "git" if said_starts(&said, &["git branch", "git tag", "git worktree", "git stash", "git remote"]) && (args.iter().any(|word| ["-d", "-D", "--delete", "drop", "clear", "remove", "rm", "prune"].contains(&word.as_str()))) => { does = "deletes a branch, tag, working copy or something put aside".into(); effect = Deletes; }
        "curl" if options.iter().any(|option| option == "-O" || option.starts_with("-o") || option == "--output" || option == "--remote-name") => notes.push("saves what it gets to a file".into()),
        "curl" if options.iter().any(|option| ["-d", "-F", "-T", "--data", "--form", "--upload-file"].contains(&option.as_str()) || option.starts_with("--data-")) => notes.push("sends data to that address".into()),
        "git" if args.iter().any(|word| word == "push") && options.iter().any(|option| option.starts_with("--force") || option == "-f") => notes.push("overwrites the history on the server".into()),
        "git" if args.iter().any(|word| word == "reset") && options.iter().any(|option| option == "--hard") => { effect = Deletes; notes.push("changes that are not committed are gone".into()); }
        "rm" if has("--recursive", 'r') || has("--recursive", 'R') => notes.push("with everything inside the folders".into()),
        "tar" if options.iter().any(|option| option.contains('x')) || args.get(1).is_some_and(|word| !word.starts_with('-') && word.contains('x')) => does = "unpacks an archive".into(),
        "bash" | "sh" | "zsh" | "dash" if options.iter().any(|option| option.starts_with('-') && !option.starts_with("--") && option.ends_with('c')) => {
            does = "runs a line of shell".into();
            let line = args.iter().position(|word| word.starts_with('-') && !word.starts_with("--") && word.ends_with('c')).and_then(|at| args.get(at + 1));
            match line.map(|line| command(line)) {
                Some(Ok(inner)) => { notes.push(format!("the line: {}", inner.intent)); effect = effect.max(inner.effect); }
                _ => notes.push("the line could not be read".into()),
            }
        }
        _ => {}
    }
    if ["rm", "remove-item"].contains(&program.to_ascii_lowercase().as_str()) && options.iter().any(|option| option.eq_ignore_ascii_case("-force") || (!option.starts_with("--") && option.contains('f')) || option == "--force") {
        notes.push("without asking".into());
    }
    if written { effect = effect.max(Writes); }
    if raised { notes.push("as administrator".into()); effect = effect.max(System); }
    for word in &args[1..] {
        if let Some(inner) = word.split_once("$(").map(|(_, rest)| rest.trim_end_matches(')')) {
            notes.push(format!("first runs {inner}"));
        } else if !word.starts_with('-') && looks_like_place(word) && !on.contains(word) {
            on.push(word.clone());
        }
    }
    // Words of a command that somebody pasted must not start a line of their own in the chat.
    let line = |text: String| super::scan::plain(&text, 600);
    Some(Step {
        text: line(text), program: line(program), does, effect, after, options: options.into_iter().map(line).collect(),
        on: on.into_iter().take(12).map(line).collect(), notes: notes.into_iter().map(line).collect(),
    })
}

fn said_starts(said: &str, starts: &[&str]) -> bool {
    starts.iter().any(|start| said == *start || said.strip_prefix(start).is_some_and(|rest| rest.starts_with(' ')))
}

/// `code` taken apart. Secrets are masked before anything of it is kept or shown.
pub fn command(code: &str) -> Result<CommandMap, String> {
    let code = crate::redact::scrub(code.trim());
    if code.is_empty() || code.chars().count() > 4_000 {
        return Err("Give one command of up to 4,000 characters.".into());
    }
    let all = tokens(&code)?;
    let mut steps = Vec::new();
    let (mut from, mut after) = (0, "");
    for at in 0..=all.len() {
        let sign = match all.get(at) { Some(Token::Sign(sign)) => Some(*sign), None => Some(""), _ => None };
        let Some(sign) = sign else { continue };
        if let Some(step) = step(&all[from..at], if steps.is_empty() { "" } else { after }) {
            steps.push(step);
        }
        after = sign;
        from = at + 1;
    }
    if steps.is_empty() {
        return Err("There is no command in that.".into());
    }
    let effect = steps.iter().map(|step| step.effect).filter(|effect| *effect != Unknown).max().unwrap_or(Unknown);
    let unknown: Vec<&str> = steps.iter().filter(|step| step.effect == Unknown).map(|step| step.program.as_str()).collect();
    let main: Vec<String> = {
        // The steps that matter: those with the farthest effect, in order.
        let mut seen = Vec::new();
        for step in steps.iter().filter(|step| step.effect == effect || steps.len() <= 3) {
            let on = step.on.first().map(|on| format!(" ({on})")).unwrap_or_default();
            let line = format!("{} {}{on}", if step.program.is_empty() { "The line" } else { &step.program }, step.does);
            if !seen.contains(&line) { seen.push(line); }
        }
        seen.truncate(4);
        seen
    };
    let mut cautions = Vec::new();
    if let Some(why) = crate::runcmd::risky(&code) {
        cautions.push(format!("Look closely: {why}."));
    }
    if steps.windows(2).any(|pair| pair[0].effect == Network && pair[1].after == "with its output" && pair[1].effect == RunsCode) {
        cautions.push("What comes from the network is run at once, before anyone can read it.".into());
    }
    if !unknown.is_empty() {
        cautions.push(format!("Not in the table: {}. What it does was not worked out.", unknown.join(", ")));
    }
    if code.contains("$(") || code.contains('`') {
        cautions.push("Part of the line is made by another command while it runs, so it cannot be read in full here.".into());
    }
    cautions.dedup();
    Ok(CommandMap { text: code, intent: format!("{}. {}, it {}.", main.join("; "), if effect != Unknown && !unknown.is_empty() { "At its farthest, not counting what is not known" } else { "At its farthest" }, effect.words()), effect, steps, cautions })
}
