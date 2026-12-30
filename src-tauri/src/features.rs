//! The switches of Consilium's optional features, in one table.
//!
//! A feature that is not part of the ordinary app gets one line in `FLAGS`, and with it a switch
//! in Settings. EVERY switch is off until the person turns it on. The table has no column for
//! anything else, so a feature cannot ship switched on by mistake.
//!
//! What the person chose is kept in `features.json` in Consilium's data folder, as
//! `{ "<id>": true }`. An id this build does not know, a missing file and a file that cannot be
//! read all mean off. The file belongs to this computer: it is not sent to linked computers.
//!
//! To add one: a line in `FLAGS` under your lane's anchor, then `features::is_on(data, "<id>")`
//! wherever the feature starts to do something. Ask on every pass and not once at the start, so
//! that the switch works without a restart. Hooks, prompt sections, guides, watchers and approval
//! askers name the id in their own tables and are asked for by those.

use crate::file_cache::FileCache;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use tokio::sync::watch;

const FILE: &str = "features.json";
/// The topic of the signal the window gets when a switch changes, with `{ id, on }`.
pub const CHANGED: &str = "features";

/// One optional feature.
pub struct Flag {
    /// Lowercase words joined with `_`. It is saved, so it never changes.
    pub id: &'static str,
    /// What the switch is called.
    pub title: &'static str,
    /// What turning it on does, in plain words.
    pub note: &'static str,
    /// The pane of Settings that shows it: appearance, access, council, tools, voice-packs,
    /// model-packs, connections or application.
    pub pane: &'static str,
    /// What has to be there before it can work, in plain words. Empty when nothing is.
    pub needs: &'static str,
    /// Whether it lets the AIs see or do more than before. The window says so beside the switch.
    pub widens_ai: bool,
}

pub const FLAGS: &[Flag] = &[
    Flag {
        id: "turn_facts",
        title: "Keep facts about each turn",
        note: "Writes one short line for each answer and each stand-in to a log on this computer: which AI, how long the answer was, the tokens it used. Never what was asked or answered.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    // lane: safety-exec
    Flag {
        id: "command_guard",
        title: "Judge every command before it runs",
        note: "Reads each command an AI wants to run the way the shell would, and refuses one that would destroy your files, the project, its history or the system before it starts. The AI is told why and goes on. A command box that would do such damage waits for you, and asks once more.",
        pane: "access",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "isolation_ladder",
        title: "Run command boxes behind a wall",
        note: "Each command box runs in the strongest isolation that works on this computer: a small virtual machine, a container, the system's sandbox, or a throwaway copy of the project. The result says which one it was. A box that installs software or needs administrator rights runs outside, after you approve it.",
        pane: "access",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "isolate_ai_turns",
        title: "Keep the AIs' own programs in the project folder",
        note: "An AI that may change files works behind the system's sandbox. Its program, and every command it runs, can then write only in its project folder, its own settings, the tools' caches and the temporary folder. It can still read your files and use the network.",
        pane: "access",
        needs: "bubblewrap on Linux; macOS has its own; Windows has none",
        widens_ai: false,
    },
    Flag {
        id: "chat_breaker",
        title: "Stop AIs that go round in circles",
        note: "Stops the AIs in a chat when the project's files are the same for the third time, when one command keeps failing the same way, or when an AI repeats itself. It says what keeps changing, and you can go back to an earlier state of the files. After each answer it saves the state of the project as a restore point in its Git folder.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "terminal_watch",
        title: "Watch the terminal",
        note: "Shows the commands the AIs run and what they print, as it happens, in a drawer beside the chat. Kept in memory only, with secrets masked, and forgotten when you turn it off or close Consilium.",
        pane: "tools",
        needs: "",
        widens_ai: false,
    },
    // lane: deconstruct-agents
    Flag {
        id: "deconstruct",
        title: "Deconstruct and reassemble",
        note: "Adds /deconstruct and /reassemble: a map of a project's parts, links and packages, and a copy of chosen parts once you approve it. The AIs of that chat are told the map, also those that cannot open the files themselves.",
        pane: "tools",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "skill_vault",
        title: "Skill vault",
        note: "Keeps instructions you approved, with versions and checksums. The AIs are given the one that fits a request, and can propose new ones for you to approve.",
        pane: "tools",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "tool_wrappers",
        title: "Tool wrappers",
        note: "Makes a small script around a command line tool that passes on only the options you choose. Reading a program's help runs it once with --help and once with --version, and asks you first.",
        pane: "tools",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "agent_shed",
        title: "Agent Shed",
        note: "Keeps specialised agents the council can give work to. The AIs can propose agents, and every change to the shed waits for your approval.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "ai_onboarding",
        title: "Get to know a new AI",
        note: "Notices an AI that joins the council. When you start it, asks that AI a few short questions that can be checked, and then gives it a briefing that fits what it can hold.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    // lane: routing-eval
    Flag {
        id: "efficiency_benchmark",
        title: "Efficiency benchmark",
        note: "Measures once a day how much Consilium would send for the same made-up conversations and whether its guards still hold. It asks no AI and costs nothing.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "cloud_preflight",
        title: "Check a cloud AI's work",
        note: "After a cloud AI has worked in a project folder, runs the project's own checks and sends a failure back as often as you allow. It runs by itself only in chats with Auto-run on.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "mentor_reports",
        title: "Help from a mentor",
        note: "When a model on this computer keeps failing the same check, puts together a short report without secrets and asks you whether the AI you chose may see it.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "self_profile",
        title: "Measured record of each AI",
        note: "Counts what each AI did here in the last 30 days, such as failed and repeated commands, and tells each AI its own figures so that it can do better.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "evaluation_suite",
        title: "Evaluation suite",
        note: "Gives the AIs you pick the same made-up tasks and shows which of them were right, how long they took and how many tokens they used. You start every run and see the number of requests first.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "private_ratings",
        title: "Private ratings",
        note: "Lets you say which answers were good. Keeps a yes or no, the AI and the kind of request on this computer, never the words.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "electoral_routing",
        title: "Route each message by results",
        note: "Sends a message that would go to several AIs to the one or two that did best at that kind of work, by your evaluation runs and ratings. Naming an AI with @ always wins.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "spend_limits",
        title: "Spending limits",
        note: "Lets a cloud AI sit out once it has used what you allow in 24 hours, and shows what the next message is likely to use.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "ideation_rounds",
        title: "Rounds of ideas",
        note: "Lets you ask the council for ideas about one topic: everyone writes ideas alone, everyone votes, and Consilium counts the votes.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "swarm_presets",
        title: "Ways to share the work",
        note: "Lets you set a chat to offline only, to a local draft that one cloud AI checks, or to a vote on which answer is right.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    // lane: retrieval-proofs
    Flag {
        id: "ui_from_picture",
        title: "Build a screen from a picture",
        note: "Sends a picture of a screen to the AI you choose, with a request to rebuild it as a web page, and lays the page over the picture so you can mark what differs. The picture goes to that AI when you press Send.",
        pane: "tools",
        needs: "An AI that can look at pictures",
        widens_ai: false,
    },
    Flag {
        id: "speculation",
        title: "Faster local answers by guessing ahead",
        note: "Sets speculative decoding for local models that Consilium starts with llama.cpp: the server guesses the next words and the model checks them together. The answer stays the model's own. Measure whether it is faster here.",
        pane: "application",
        needs: "A local model started by llama.cpp's llama-server",
        widens_ai: false,
    },
    Flag {
        id: "rehearsal",
        title: "Rehearse a change on a copy",
        note: "Tries a command or a patch on a copy of the project, with a check before and after, and shows every file that came out different. You allow each command once. A copy is not a sandbox: the command still runs as you.",
        pane: "tools",
        needs: "Git, and a project in the conversation",
        widens_ai: false,
    },
    Flag {
        id: "proof_check",
        title: "Check proofs with Lean or Coq",
        note: "Lets you have a proof from the chat checked by the Lean or Coq that is installed on this computer. You see each proof and allow it once. The AIs are told how to write one that can be checked.",
        pane: "tools",
        needs: "Lean 4 or Coq on this computer",
        widens_ai: false,
    },
    Flag {
        id: "library",
        title: "Search project files and notes",
        note: "Finds the passages of the project's files, or of an Obsidian vault you add, that a question is about, and names the file and lines of each. Nothing is given to an AI by this switch.",
        pane: "tools",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "library_passages",
        title: "Give the AIs passages that fit",
        note: "Looks up each new message in the project's files and in the vaults you ticked, and adds the passages that fit to what the AIs are told, with their file and lines. Cloud AIs then receive them too.",
        pane: "tools",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "library_linked",
        title: "Search linked computers too",
        note: "Your search also asks your linked computers, and they may search the folders you tick here. The same passage on two computers is shown once. No AI is given anything by this switch.",
        pane: "connections",
        needs: "Linked computers with this switch on",
        widens_ai: false,
    },
    // lane: mesh-storage
    Flag {
        id: "paged_chats",
        title: "Open long conversations in parts",
        note: "The newest messages of a conversation appear first, and the older ones follow a moment later. Without it a conversation appears once all of it is read. Nothing is saved differently.",
        pane: "application",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "device_power",
        title: "Tell linked computers how this one is doing",
        note: "Sends battery level, power source, heat and graphics memory to the computers you linked, a few words every second or two while they are connected. They show it, and use it to decide where a local AI should answer.",
        pane: "connections",
        needs: "A linked computer",
        widens_ai: false,
    },
    Flag {
        id: "mesh_lend",
        title: "Take local AI work from linked computers",
        note: "A linked computer that is hot, low on battery or busy may have a local AI on this computer write an answer. One at a time, and never while this computer is hot or low on battery itself.",
        pane: "connections",
        needs: "A linked computer with the same local AI and model",
        widens_ai: false,
    },
    Flag {
        id: "mesh_route",
        title: "Move local AI work away when this computer is strained",
        note: "While this computer is hot, low on battery or already answering, a local AI's next answer is written on a linked computer that agreed to take work. The conversation text it needs goes there over the encrypted link. A computer you chose yourself for a model is always used.",
        pane: "connections",
        needs: "A linked computer that has the same local AI and takes work",
        widens_ai: false,
    },
    Flag {
        id: "workers",
        title: "Workers for longer jobs",
        note: "An AI works through steps you wrote, beside your conversations, without asking in between. It reads the project folder, or edits files in it where you allow that. Codex can also run programs, held inside its own sandbox. A step that hangs is tried again up to three times. Claude Code and Codex keep the session of a job in their own folders on this computer.",
        pane: "council",
        needs: "A cloud AI that may read or edit your project folder",
        widens_ai: true,
    },
    Flag {
        id: "fleet_votes",
        title: "Votes among linked computers",
        note: "You ask one question with a few answers, and one AI on each computer that takes part gives a ballot with a reason. It also lets linked computers ask an AI on this one. Each ballot counts against that AI's plan. An answer needs more than half of all computers asked.",
        pane: "council",
        needs: "A linked computer with this turned on too",
        widens_ai: false,
    },
    // lane: bridges-vault
    Flag {
        id: "api_clients",
        title: "Clients for other APIs",
        note: "Give an OpenAPI file and get typed TypeScript or Python code for it, and a place to try its calls. Nothing is sent until you press Send.",
        pane: "tools",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "api_calls",
        title: "Let an AI ask to call those APIs",
        note: "An AI may ask for one call at a time. You see the exact address and body, approve each one, and no AI sees the key.",
        pane: "tools",
        needs: "an API client of yours",
        widens_ai: true,
    },
    Flag {
        id: "local_gateway",
        title: "Let other apps reach Consilium",
        note: "A custom GPT, a connector on claude.ai or a script can use a few fixed actions with a key you make. It listens on this computer only, and runs no commands.",
        pane: "connections",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "phone_bridges",
        title: "Telegram, Discord and Matrix",
        note: "Write to your AIs from your phone through a bot of your own. Only the one chat you pair is heard, and the service can read what passes through it.",
        pane: "connections",
        needs: "the secrets vault, for the bot's token",
        widens_ai: false,
    },
    Flag {
        id: "secrets_vault",
        title: "Keep secrets in an encrypted vault",
        note: "Keys and passwords are sealed in one encrypted file. Your system's own credential store holds the key to it, or a passphrase only you know.",
        pane: "access",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "vault_release",
        title: "Let an AI ask to use a secret",
        note: "An AI may ask by name to run one exact command with one of your secrets. You approve each use, and no AI sees the value.",
        pane: "access",
        needs: "a secret of yours in the vault",
        widens_ai: true,
    },
    // lane: ui-browser-spatial
    Flag {
        id: "more_cards",
        title: "Decision, heat map and network cards",
        note: "Tells the AIs about three more kinds of card: options you weigh yourself, numbers in a coloured grid, and things joined by arrows. A card like this is drawn with or without the switch.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "live_cards",
        title: "Draw a card while it is being written",
        note: "Shows a card growing in the draft of an answer instead of the words “Drawing a card”. Nothing in it can be pressed until the message is finished. Models, films, maps and diagrams still wait for the end.",
        pane: "appearance",
        needs: "Live replies, and an AI that sends its answer in pieces",
        widens_ai: false,
    },
    Flag {
        id: "web_agent",
        title: "A browser for the AIs, one approved plan at a time",
        note: "An AI can write a plan for a web page: open, click, type, check, take a picture. You see every step and every place it may reach, and nothing happens until you approve it. It runs in a separate, empty browser without your sign-ins. What the page shows goes to the AIs of the conversation. Your own web tests use the same browser.",
        pane: "tools",
        needs: "Chrome, Edge, Brave or Chromium on this computer",
        widens_ai: true,
    },
    Flag {
        id: "command_changes",
        title: "Keep what each command changed",
        note: "Looks at the project before and after each command box and keeps the difference with the conversation, so you can read it side by side later. In a large project each command starts a little later.",
        pane: "council",
        needs: "A project folder that is a Git project",
        widens_ai: false,
    },
    // lane: security-compliance
    Flag {
        id: "defence_drills",
        title: "Defence drills",
        note: "Practises attacks on Consilium's own guards once a week and after an update, with made-up data on this computer. It says so in the chat only when one gets through.",
        pane: "application",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "evidence_pack",
        title: "Evidence packs",
        note: "Lets you make a signed folder that shows what was checked in a project and what was found. It can be read and checked on a computer without a network. Nothing is sent.",
        pane: "tools",
        needs: "a project folder that is a Git project",
        widens_ai: false,
    },
    Flag {
        id: "link_post_quantum",
        title: "Post-quantum link",
        note: "Protects each session between linked computers with a second key from ML-KEM-768 and X25519, so that what is recorded today cannot be read by a quantum computer later. Turn it on on both computers; an older version still connects without it.",
        pane: "connections",
        needs: "a linked computer with this switch on too",
        widens_ai: false,
    },
    Flag {
        id: "repair_loop",
        title: "Test-first repair",
        note: "AIs repair a fault in a copy of your project: first a test that fails because of it, then the change that makes it pass. You approve the fault and the test command, and the result is a branch. A failed check in a chat offers one.",
        pane: "tools",
        needs: "a Git project, a command that tests it, and an AI that may edit files",
        widens_ai: true,
    },
    Flag {
        id: "change_review",
        title: "Review every new change",
        note: "Reads each new commit and the open work in your recent Git projects on this computer against rules, and says once in the chat what it finds. No model is asked and nothing is changed.",
        pane: "council",
        needs: "a project folder that is a Git project",
        widens_ai: false,
    },
    Flag {
        id: "review_readers",
        title: "Red and blue readers",
        note: "After each new commit two AIs read it: one looks for what could go wrong, the other checks every point. The text of the change goes to their providers. At most 12 changes a day.",
        pane: "council",
        needs: "Review every new change, and two AIs that can answer",
        widens_ai: true,
    },
    // lane: self-improvement
    Flag {
        id: "evolve_code",
        title: "Improve code by trial and measurement",
        note: "The AIs write many small variations of files you choose. Each is checked and measured in a copy of the project, and only what measures better is offered to you, on a branch. Every run and every merge asks you first.",
        pane: "tools",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "update_proposals",
        title: "Propose one update from the evidence",
        note: "One AI writes a single small change for a failing check or an open entry of your project's list. It is tried in a copy, reviewed by another AI, and comes back as a branch. Every run and every merge asks you first.",
        pane: "tools",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "idle_maintenance",
        title: "Start the night shift when the council is idle",
        note: "When nobody has written for twenty minutes and nothing runs, the night shift takes its next job at any hour, with the project, limits and yes to commands you set there. When you write or an update is ready, it finishes that job and begins no other.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "file_claims",
        title: "Keep work in copies out of each other's files",
        note: "When several conversations or night-shift jobs change one project in copies of their own, each file belongs to the first that changed it. The AIs in the others are told its name and whose it is, and a job that holds a file of another is not accepted.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "repair_feedback",
        title: "Hand faults straight back to the AI that made them",
        note: "After an answer, the files it changed are read for broken syntax, marks of a merge and imports that lead nowhere. What is found goes back to the AI that answered last, twice at most, which uses your allowance.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "step_times",
        title: "Measure how long the app's own steps take",
        note: "Counts and milliseconds for each kind of request the window makes, kept on this computer. Never what was asked or answered. The night shift can use the slowest ones as evidence.",
        pane: "application",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "release_times",
        title: "Measure how long updates take",
        note: "Notes on this computer when each update was found, loaded, installed and first ran. Release times at GitHub are read with your own login when you press the button. Nothing is sent anywhere.",
        pane: "application",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "handoff_check",
        title: "Measure how AIs hand work over",
        note: "Asks one AI four fixed, made-up questions and counts what can be counted: whether the next AI could read the answer, whether it went to the right one, and how long it is. You approve every round. Nothing of your project is sent.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "stale_files",
        title: "Clear up after finished work",
        note: "Finds copies and merged branches that Consilium's own jobs left behind, and proves that nothing in them is missing from your project. You approve each piece before it is deleted.",
        pane: "application",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "fixes_found",
        title: "Keep a Bugs/Fixes found list",
        note: "When an AI finds or fixes a fault on the way to something else, it goes on one list with its commit, and a note in the chat says so. Consilium keeps the commit safe and follows it until it is on main.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "fixes_push",
        title: "Push checked fixes to main",
        note: "Takes each fix on the Bugs/Fixes found list to your project's main branch at its origin, without asking each time. Only that one commit goes, after the project's checks passed with it on the newest main. The checks run what the AI wrote, with your rights. Never by force.",
        pane: "council",
        needs: "Keep a Bugs/Fixes found list, and a project with an origin you may push to",
        widens_ai: true,
    },
    #[cfg(test)]
    crate::test_support::FLAG,
];

/// One switch as Settings shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Row {
    pub id: &'static str,
    pub on: bool,
    pub title: &'static str,
    pub note: &'static str,
    pub pane: &'static str,
    pub needs: &'static str,
    pub widens_ai: bool,
}

type Chosen = BTreeMap<String, bool>;
static CACHE: FileCache<Chosen> = FileCache::new();
static WRITE: Mutex<()> = Mutex::new(());
/// Counts the changes, so that work that is waiting can look again at once (see `background`).
static CHANGES: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::Sender::new(0));

fn chosen(data: &Path) -> Chosen {
    CACHE.get(&data.join(FILE), crate::saved::read_to_show)
}

fn known(id: &str) -> bool {
    FLAGS.iter().any(|flag| flag.id == id)
}

/// Whether the person turned `id` on. Cheap enough to ask on every answer.
pub fn is_on(data: &Path, id: &str) -> bool {
    known(id) && chosen(data).get(id).copied().unwrap_or(false)
}

/// `is_on` for a table whose entries may have no switch of their own.
pub fn allows(data: &Path, switch: Option<&str>) -> bool {
    switch.is_none_or(|id| is_on(data, id))
}

pub fn list(data: &Path) -> Vec<Row> {
    let chosen = chosen(data);
    FLAGS.iter().map(|flag| Row {
        id: flag.id,
        on: chosen.get(flag.id).copied().unwrap_or(false),
        title: flag.title,
        note: flag.note,
        pane: flag.pane,
        needs: flag.needs,
        widens_ai: flag.widens_ai,
    }).collect()
}

/// Saves the person's choice. What an earlier or later build saved about other features stays.
pub fn set(data: &Path, id: &str, on: bool) -> Result<Vec<Row>, String> {
    if !known(id) {
        return Err("This version of Consilium has no such feature.".into());
    }
    {
        let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
        let path = data.join(FILE);
        let mut all: Chosen = crate::saved::read_to_change(&path)?;
        all.insert(id.to_string(), on);
        let bytes = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&path, &bytes).map_err(|e| format!("The switch could not be saved: {e}"))?;
        CACHE.forget(&path);
    }
    CHANGES.send_modify(|count| *count += 1);
    Ok(list(data))
}

/// How long a feature may keep an answer waiting before it is named on the error output.
const SLOW: std::time::Duration = std::time::Duration::from_millis(250);

/// Runs a feature's own code in the middle of ordinary work. An error in it that would end the
/// thread ends only this step: the answer an AI just gave, or the instructions of the next one,
/// goes on without it. None then. A step that takes long is named, so that it is found.
pub fn guarded<T>(what: &str, work: impl FnOnce() -> T) -> Option<T> {
    let started = std::time::Instant::now();
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    if done.is_err() {
        eprintln!("consilium: {what} failed and was left out");
    } else if started.elapsed() > SLOW {
        eprintln!("consilium: {what} held up a turn for {} ms", started.elapsed().as_millis());
    }
    done.ok()
}

/// Tells when any switch was changed, for work that waits a long time between two looks.
pub fn changes() -> watch::Receiver<u64> {
    CHANGES.subscribe()
}

/// Settings: every optional feature, and whether it is on.
#[tauri::command]
pub async fn features_list(state: tauri::State<'_, crate::AppState>) -> Result<Vec<Row>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(list(&engine.data))).await
}

/// Settings: turns one optional feature on or off, and gives the whole list back.
#[tauri::command]
pub async fn features_set(state: tauri::State<'_, crate::AppState>, id: String, on: bool) -> Result<Vec<Row>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || choose(&engine, &id, on)).await
}

fn choose(engine: &crate::engine::Engine, id: &str, on: bool) -> Result<Vec<Row>, String> {
    let rows = set(&engine.data, id, on)?;
    engine.ui.signal(CHANGED, &serde_json::json!({ "id": id, "on": on }));
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{temp, temp_engine, SAMPLE};

    #[test]
    fn a_feature_that_fails_is_left_out_and_nothing_else_stops() {
        assert_eq!(guarded("a test", || 3), Some(3));
        assert_eq!(guarded("a test", || -> u8 { panic!("a feature's own mistake") }), None);
    }

    /// The rule for every feature, now and later: nothing is on until the person says so.
    #[test]
    fn every_switch_is_off_until_the_person_turns_it_on() {
        let data = temp("features-default");
        assert!(list(&data.0).iter().all(|row| !row.on));
        for flag in FLAGS {
            assert!(!is_on(&data.0, flag.id), "{} must start off", flag.id);
        }
    }

    #[test]
    fn every_line_of_the_table_can_be_shown_as_it_is() {
        for (at, flag) in FLAGS.iter().enumerate() {
            assert!(!flag.id.is_empty() && flag.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "{}", flag.id);
            assert!(FLAGS[..at].iter().all(|other| other.id != flag.id), "{} is there twice", flag.id);
            assert!(!flag.title.is_empty() && !flag.note.is_empty(), "{}", flag.id);
            // The panes Settings has (src/features/Slots.tsx). One it does not know would put the
            // switch in the last pane, where nobody looks for it.
            assert!(["appearance", "access", "council", "tools", "voice-packs", "model-packs", "connections", "application"].contains(&flag.pane), "{}: {}", flag.id, flag.pane);
        }
    }

    #[test]
    fn a_choice_is_kept_and_leaves_the_others_alone() {
        let data = temp("features-set");
        std::fs::write(data.0.join(FILE), r#"{"from_a_later_build":true}"#).unwrap();
        let rows = set(&data.0, SAMPLE, true).unwrap();
        assert_eq!(rows.iter().filter(|row| row.on).map(|row| row.id).collect::<Vec<_>>(), [SAMPLE]);
        assert!(is_on(&data.0, SAMPLE) && !is_on(&data.0, "turn_facts"));
        assert!(std::fs::read_to_string(data.0.join(FILE)).unwrap().contains("from_a_later_build"));
        assert!(!is_on(&data.0, "from_a_later_build"), "an id this build does not know is off");
        set(&data.0, SAMPLE, false).unwrap();
        assert!(!is_on(&data.0, SAMPLE));
    }

    #[test]
    fn an_unknown_id_is_refused_and_an_unreadable_file_means_off() {
        let data = temp("features-broken");
        assert!(set(&data.0, "nothing_like_this", true).is_err());
        assert!(!data.0.join(FILE).exists());
        for broken in ["{\"turn_facts\":tr", "[true]", "{\"turn_facts\":\"yes\"}"] {
            std::fs::write(data.0.join(FILE), broken).unwrap();
            assert!(!is_on(&data.0, "turn_facts"), "{broken}");
            assert!(list(&data.0).iter().all(|row| !row.on), "{broken}");
        }
        // Turning something on starts a new file and keeps the damaged one beside it.
        assert!(set(&data.0, "turn_facts", true).unwrap().iter().any(|row| row.id == "turn_facts" && row.on));
        assert!(data.0.join("features.json.unreadable").exists());
    }

    #[test]
    fn the_window_gets_the_agreed_fields_and_is_told_of_a_change() {
        let bench = temp_engine("");
        let mut changes = changes();
        changes.mark_unchanged();
        let rows = choose(&bench.engine, "turn_facts", true).unwrap();
        assert!(changes.has_changed().unwrap());
        assert_eq!(bench.ui.signals(), [(CHANGED.to_string(), serde_json::json!({ "id": "turn_facts", "on": true }))]);
        let row = serde_json::to_value(&rows[0]).unwrap();
        let mut fields: Vec<&str> = row.as_object().unwrap().keys().map(String::as_str).collect();
        fields.sort_unstable();
        assert_eq!(fields, ["id", "needs", "note", "on", "pane", "title", "widens_ai"]);
        assert!(choose(&bench.engine, "nothing_like_this", true).is_err());
        assert_eq!(bench.ui.signals().len(), 1, "a refused change is not announced");
    }
}
