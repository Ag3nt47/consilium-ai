use super::*;
use crate::test_support::{temp, temp_engine};
use describe::Opt;

const CARGO_LIKE: &str = "Packs things

Usage: packer [OPTIONS] <COMMAND>

Commands:
  build    Compile the pack
  check, c  Look without writing
             and say what is wrong
  help     Print this message

Options:
  -v, --verbose...       Say more
  -o, --output <FILE>    Where to write
                         the result
      --color <WHEN>     Colours: auto, always, never
      --force            Overwrite
  -h, --help             Print help
";

fn names(list: &[Opt]) -> Vec<String> {
    list.iter().map(|known| known.names.join("|")).collect()
}

#[test]
fn a_help_text_is_read_into_commands_options_and_values() {
    let read = describe::help(CARGO_LIKE);
    assert_eq!(read.usage, "packer [OPTIONS] <COMMAND>");
    assert_eq!(names(&read.commands), ["build", "check", "help"]);
    assert_eq!(read.commands[1].does, "Look without writing and say what is wrong");
    assert_eq!(names(&read.options), ["-v|--verbose", "-o|--output", "--color", "--force", "-h|--help"]);
    assert_eq!((read.options[1].value.as_str(), read.options[1].does.as_str()), ("FILE", "Where to write the result"));
    assert_eq!((read.options[0].value.as_str(), read.options[0].does.as_str(), read.options[3].does.as_str()), ("", "Say more", "Overwrite"));
}

#[test]
fn help_in_other_styles_is_read_too() {
    let argparse = "usage: tool.py [-h] [--level LEVEL] name\n\npositional arguments:\n  name           who\n\noptions:\n  -h, --help     show this\n  --level LEVEL  how much\n  -n N, --count N\n                 how many\n";
    let read = describe::help(argparse);
    assert!(names(&read.options).contains(&"--level".into()) && read.commands.is_empty(), "{read:?}");
    assert_eq!(read.options.iter().find(|known| known.names[0] == "--level").map(|known| (known.value.as_str(), known.does.as_str())), Some(("LEVEL", "how much")));
    assert!(names(&read.options).iter().any(|name| name.starts_with("-n")), "{read:?}");
    let git = "usage: git [-v | --version] [-C <path>]\n           [--exec-path[=<path>]] [-p | --paginate] <command>\n\nThese are common Git commands used in various situations:\n\nstart a working area\n   clone     Clone a repository\n   init      Create an empty one\n";
    assert_eq!(names(&describe::help(git).commands), ["clone", "init"]);
    let options: Vec<_> = describe::help(git).options.into_iter().map(|known| (known.names.join("|"), known.value)).collect();
    assert_eq!(options, [("-v|--version", ""), ("-C", "path"), ("--exec-path", "path"), ("-p|--paginate", "")].map(|(names, value)| (names.to_string(), value.to_string())));
    let gnu = "Usage: ls [OPTION]... [FILE]...\n  -a, --all                  do not ignore entries starting with .\n      --block-size=SIZE      scale sizes\n  -C                         by columns\n";
    let read = describe::help(gnu);
    assert_eq!(names(&read.options), ["-a|--all", "--block-size", "-C"]);
    assert_eq!((read.options[1].value.as_str(), read.options[1].does.as_str()), ("SIZE", "scale sizes"));
    assert_eq!(describe::help("Nothing to see here.\nJust - words."), Described::default());
}

#[test]
fn options_are_read_from_source_without_running_it() {
    let read = describe::source(r#"
program.option('-p, --port <number>', 'where to listen').option("--quiet");
parser.add_argument("-l", "--level", type=int, help="how much")
parser.add_argument('--dry-run', action='store_true', help='only say it')
@click.option("--name", help="who")
flag.String("out", "x", "where to write")
flags.BoolVar(&all, "all", false, "everything")
    /// How long to wait.
    #[arg(short, long, default_value_t = 3)]
    wait_time: u32,
    #[arg(long = "loud")]
    pub noisy: bool,
yargs.option('color', { alias: 'c', type: 'boolean', describe: 'in colour' })
"#);
    let line = |name: &str| read.iter().find(|known| known.names.iter().any(|known| known == name)).map(|known| (known.names.join("|"), known.value.clone(), known.does.clone())).unwrap_or_else(|| panic!("{name} in {read:?}"));
    let is = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    assert_eq!(line("--port"), is("-p|--port", "number", "where to listen"));
    assert_eq!(line("--quiet"), is("--quiet", "", ""));
    assert_eq!(line("--level"), is("-l|--level", "value", "how much"));
    assert_eq!(line("--dry-run"), is("--dry-run", "", "only say it"));
    assert_eq!(line("--name"), is("--name", "value", "who"));
    assert_eq!(line("--out"), is("-out|--out", "value", "where to write"));
    assert_eq!(line("--all"), is("-all|--all", "", "everything"));
    assert_eq!(line("--wait-time"), is("-w|--wait-time", "value", "How long to wait."));
    assert_eq!(line("--loud"), is("--loud", "", ""));
    assert_eq!(line("--color"), is("--color|-c", "", "in colour"));
}

fn tool(program: &str, before: &[&str]) -> Tool {
    Tool { id: "tool-packer".into(), name: "packer".into(), program: program.into(), before: before.iter().map(|word| word.to_string()).collect(), read_from: "its --help".into(), described: describe::help(CARGO_LIKE), ..Tool::default() }
}

fn picked(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

#[test]
fn only_what_was_found_can_be_chosen_and_nothing_reaches_a_script_unquoted() {
    let mut odd = tool("/opt/it's $(here)/packer", &["a'b\u{2019}c"]);
    let (options, commands) = write::chosen(&odd, &picked(&["build", "--force"])).unwrap();
    let sh = write::posix(&odd, &options, &commands);
    assert!(sh.contains(r"exec '/opt/it'\''s $(here)/packer' 'a'\''b") && sh.contains("options=' --force '") && sh.contains("commands=' build '"));
    let ps1 = write::powershell(&odd, &options, &commands);
    assert!(ps1.contains("& '/opt/it''s $(here)/packer' @before @args") && ps1.contains("@('a''b\u{2019}\u{2019}c')"));
    assert!(write::chosen(&odd, &picked(&["--nothing"])).is_err() && write::chosen(&odd, &[]).is_err());
    odd.described.options.push(Opt { names: vec!["--x$(id)".into()], ..Opt::default() });
    assert!(write::chosen(&odd, &picked(&["--x$(id)"])).is_err());
    let data = temp("wrapper-control");
    assert!(files(&data.0, &tool("/opt/a\nb", &[]), &picked(&["build"])).is_err());
}

/// The script itself, run by a real shell round `echo`: what is chosen gets through word for word,
/// and nothing else starts the tool.
#[test]
fn the_script_passes_on_what_was_chosen_and_refuses_the_rest() {
    let Some(sh) = crate::searchpath::dirs().into_iter().map(|dir| dir.join("sh")).find(|path| path.is_file() && std::env::consts::OS != "windows") else { return };
    let data = temp("wrapper-script");
    let mut echo = tool("/bin/echo", &["GOT"]);
    echo.id = "tool-echo".into();
    keep(&data.0, echo.clone()).unwrap();
    let allowed = picked(&["build", "-o", "--color"]);
    let made = files(&data.0, &echo, &allowed).unwrap();
    assert!(save(&data.0, "tool-echo", &allowed, "another").is_err() && !Path::new(&made.sh_path).exists());
    let said = save(&data.0, "tool-echo", &allowed, &made.sha256).unwrap();
    assert!(said.contains("vault is off") && list(&data.0)[0].allowed == allowed);
    let run = |arguments: &[&str]| {
        let out = std::process::Command::new(&sh).arg(&made.sh_path).args(arguments).output().unwrap();
        (out.status.code().unwrap(), String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    assert_eq!(run(&["build", "-o", "a b; id", "--color=never", "$(id)"]), (0, "GOT build -o a b; id --color=never $(id)".into()));
    assert_eq!(run(&["build", "--", "--force"]), (0, "GOT build -- --force".into()));
    for refused in [&["build", "--force"][..], &["check"], &["build", "-of"], &[], &["build", "* --color"], &["-o"], &["build", "--col"], &["--", "check"]] {
        assert_eq!(run(refused), if refused == ["build", "* --color"] { (0, "GOT build * --color".into()) } else { (64, String::new()) }, "{refused:?}");
    }
    forget(&data.0, "tool-echo").unwrap();
    assert!(!Path::new(&made.sh_path).exists() && !Path::new(&made.ps1_path).exists() && list(&data.0).is_empty());
}

/// A word after an option can be its value or a command. No guess may let another command through.
#[test]
fn no_command_that_was_not_chosen_gets_through() {
    let Some(sh) = crate::searchpath::dirs().into_iter().map(|dir| dir.join("sh")).find(|path| path.is_file() && std::env::consts::OS != "windows") else { return };
    let data = temp("wrapper-commands");
    let run = |allowed: &[&str], arguments: &[&str]| {
        let tool = tool("/bin/echo", &["GOT"]);
        let allowed = picked(allowed);
        let (options, commands) = write::chosen(&tool, &allowed).unwrap();
        let path = data.0.join("w.sh");
        std::fs::write(&path, write::posix(&tool, &options, &commands)).unwrap();
        let out = std::process::Command::new(&sh).arg(&path).args(arguments).output().unwrap();
        (out.status.code().unwrap(), String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    // `packer -o build check` would run check, with build as the place to write to.
    for refused in [&["-o", "build", "check"][..], &["-o", "x", "build"], &["build check"], &[""], &["build", "-o --color"]] {
        assert_eq!(run(&["build", "check", "-o", "--color"], refused), (64, String::new()), "{refused:?}");
    }
    assert_eq!(run(&["build", "-o"], &["build", "-o", "check"]), (0, "GOT build -o check".into()));
    // Options only: nothing that could be a command.
    assert_eq!(run(&["--color"], &["--color=never"]), (0, "GOT --color=never".into()));
    for refused in [&["check"][..], &["--color", "check"], &["--", "check"]] {
        assert_eq!(run(&["--color"], refused), (64, String::new()), "{refused:?}");
    }
}

#[test]
fn the_powershell_script_holds_the_same_gates() {
    let packer = tool("/opt/packer", &[]);
    let made = |allowed: &[&str]| { let allowed = picked(allowed); let (options, commands) = write::chosen(&packer, &allowed).unwrap(); write::powershell(&packer, &options, &commands) };
    let both = made(&["build", "-o"]);
    assert!(both.contains("$commands -cnotcontains $first") && both.contains("-isnot [string]") && both.contains("$options -cnotcontains $name") && both.contains("'-o', '--output'"));
    assert!(!both.contains("none was chosen") && made(&["-o"]).matches("none was chosen").count() == 2 && !made(&["-o"]).contains("$first"));
    let data = temp("wrapper-ps1");
    let kept = keep(&data.0, packer.clone()).unwrap();
    let files = files(&data.0, &kept, &picked(&["-o"])).unwrap();
    save(&data.0, &kept.id, &picked(&["-o"]), &files.sha256).unwrap();
    assert!(std::fs::read(&files.ps1_path).unwrap().starts_with(&[0xEF, 0xBB, 0xBF]), "older PowerShells need the mark");
    // Reading the help again leaves a wrapper in use that still fits.
    assert_eq!(keep(&data.0, packer.clone()).unwrap().allowed, ["-o"]);
    let mut other = packer;
    other.described.options.clear();
    assert!(keep(&data.0, other).unwrap().allowed.is_empty());
}

#[test]
fn saving_puts_the_description_into_the_vault_when_that_is_on() {
    let data = temp("wrapper-vault");
    crate::features::set(&data.0, crate::skill_vault::SWITCH, true).unwrap();
    let packer = keep(&data.0, tool("/bin/echo", &[])).unwrap();
    let allowed = picked(&["build", "-o"]);
    let made = files(&data.0, &packer, &allowed).unwrap();
    assert!(made.skill.contains("`-o, --output <FILE>`: Where to write the result") && !made.skill.contains("--force") && made.skill.contains(&made.sh_path));
    assert!(save(&data.0, "tool-packer", &allowed, &made.sha256).unwrap().contains("tool-packer version 1"));
    let index = || std::fs::read_to_string(data.0.join("skill-vault/INDEX.md")).unwrap();
    assert!(index().contains("tool-packer"));
    forget(&data.0, "tool-packer").unwrap();
    assert!(!index().contains("tool-packer"), "nobody is told to use a script that is gone");
}

#[test]
fn only_a_plain_program_on_the_search_path_is_taken() {
    for bad in ["", "../x", "/bin/ls", "a b", "-x", "bash", "SUDO", "python3", "python3.12", "ksh", "busybox", "no-such-program-here", "a;b"] {
        assert!(locate(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn a_program_is_run_only_after_a_yes_and_only_the_one_that_was_named() {
    // `git` is there on every computer that builds this project.
    let bench = temp_engine("");
    let engine = &bench.engine;
    let conv = engine.store.create("Wrapper").unwrap().id;
    assert!(ask(engine, &conv, "git").is_err(), "not while it is off");
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    ask(engine, &conv, "git").unwrap();
    let card = engine.store.load(&conv).unwrap().pop().unwrap().requests[0].clone();
    assert!(card.contains("--help") && card.contains(&locate("git").unwrap().display().to_string()), "{card}");
    assert!(list(&engine.data).is_empty());
    engine.send(&conv, &format!("Approved: {card}"), vec![], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.text.starts_with("Read the help of git"))).await;
    let git = &list(&engine.data)[0];
    assert!(git.version.contains("git version") && git.described.commands.iter().any(|known| known.names[0] == "clone"), "{git:?}");
    assert!(bench.ui.signals().iter().any(|(topic, _)| topic == CHANGED));
}

#[test]
fn a_projects_own_tool_is_wrapped_from_its_source() {
    if locate_runner("node").is_none() { return }
    let bench = temp_engine("");
    let data = &bench.engine.data;
    let project = temp("wrapper-project");
    std::fs::create_dir_all(project.0.join("lib")).unwrap();
    std::fs::write(project.0.join("package.json"), r#"{"name":"greeter","bin":{"greet":"./cli.js"}}"#).unwrap();
    std::fs::write(project.0.join("cli.js"), "const { options } = require('./lib/options');\nconsole.log(process.argv.slice(2).join('+'));\n").unwrap();
    std::fs::write(project.0.join("lib/options.js"), "exports.options = (p) => p.option('-n, --name <who>', 'whom to greet').option('--all', 'everyone');\n").unwrap();
    let map = crate::deconstruct::map_for_test(&bench.engine, &project.0);
    let found = project_tools(data);
    assert_eq!(found.iter().map(|tool| (tool.name.as_str(), tool.file.as_str())).collect::<Vec<_>>(), [("greet", "cli.js")]);
    let tool = keep(data, read_project(data, &map, "greet").unwrap()).unwrap();
    assert_eq!((names(&tool.described.options), tool.before.len(), tool.read_from.starts_with("lib/options.js of")), (vec!["-n|--name".into(), "--all".into()], 1, true));
    let made = files(data, &tool, &picked(&["-n"])).unwrap();
    save(data, &tool.id, &picked(&["-n"]), &made.sha256).unwrap();
    if std::env::consts::OS != "windows" {
        let run = |arguments: &[&str]| std::process::Command::new("sh").arg(&made.sh_path).args(arguments).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&run(&["--name", "the world"]).stdout).trim(), "--name+the world");
        assert_eq!(run(&["--all"]).status.code(), Some(64));
    }
    assert!(read_project(data, &map, "nothing").is_err());
}

fn locate_runner(name: &str) -> Option<PathBuf> {
    crate::searchpath::dirs().into_iter().flat_map(|dir| [dir.join(name), dir.join(format!("{name}.exe"))]).find(|path| path.is_file())
}

#[test]
fn chosen_git_directory_is_one_pair_and_never_substitutes_for_the_command() {
    let data = temp("wrapper-git-directory");
    let repo = data.0.join("a project");
    std::fs::create_dir_all(&repo).unwrap();
    let git = locate_runner("git").expect("Git is required by the project tests");
    assert!(std::process::Command::new(&git).arg("init").arg("-q").arg(&repo).status().unwrap().success());
    std::fs::write(repo.join("visible.txt"), "one").unwrap();
    let mut target = tool(git.to_str().unwrap(), &[]);
    target.name = "git".into();
    target.described = describe::help("usage: git [-C <path>] <command>\n\nCommands:\n  status   Show changes\n  diff     Show differences\n");
    let (options, commands) = write::chosen(&target, &picked(&["-C", "status"])).unwrap();
    let dir = repo.to_str().unwrap();
    let mut checked = 0;
    for (shell, ps) in [("sh", false), ("pwsh", true)] {
        if !ps && cfg!(windows) { continue; }
        let Some(exe) = locate_runner(shell).or_else(|| if ps { locate_runner("powershell") } else { None }) else { continue };
        let script = data.0.join(if ps { "git.ps1" } else { "git.sh" });
        let run = |args: &[&str]| {
            let mut command = std::process::Command::new(&exe);
            if ps { command.args(["-NoProfile", "-NonInteractive", "-File"]); }
            command.arg(&script).args(args).current_dir(&data.0).output().unwrap()
        };
        let render = |allowed: &[&Opt]| {
            let text = if ps { write::powershell(&target, allowed, &commands) } else { write::posix(&target, allowed, &commands) };
            std::fs::write(&script, text).unwrap();
        };
        render(&options);
        let output = run(&["-C", dir, "status"]);
        assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("visible.txt"), "{shell}: {output:?}");
        for denied in [&["-C", dir, "diff"][..], &["-C", dir], &["-C", dir, "-C", dir, "status"], &["-c", dir, "status"], &["-C", dir, "status", "--short"]] {
            assert_eq!(run(denied).status.code(), Some(64), "{shell}: {denied:?}");
        }
        render(&[]);
        assert_eq!(run(&["-C", dir, "status"]).status.code(), Some(64));
        checked += 1;
    }
    assert!(checked > 0, "the wrapper must run in a real shell");
}
