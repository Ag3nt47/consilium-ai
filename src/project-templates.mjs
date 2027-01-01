// Project templates: a few questions whose answers become a mission's goal and its "done when"
// list (MissionPanel.tsx). A template is only words. The person can change them before starting,
// and it switches nothing on: commands and file writes still wait for approval as always.

const LANGUAGES = "Japanese with English subtitles";
const OWN = "Everything is original: its own characters, names, look, story and music, and nothing taken from an existing show, game or brand.";
const SHARED = "Put each step on the task board first and give it to one AI; another AI checks it before the next step builds on it. If something fails, fix it and say what was wrong.";

const steps = (list) => `Steps, in order:\n${list.map((step, index) => `${index + 1}. ${step}`).join("\n")}`;
const ask = (id, label, placeholder, more = {}) => ({ id, label, placeholder, ...more });

export const PROJECT_TEMPLATES = [
  {
    id: "film", name: "Short film", hint: "From a story to a film card you can export with its sound",
    asks: [
      ask("subject", "What is it about?", "A night clerk who sells an umbrella to the rain", { needed: true }),
      ask("look", "Look", "", { choices: ["Hand-drawn 2D", "3D"] }),
      ask("length", "Length", "", { choices: ["30 seconds", "1 minute", "2 minutes"] }),
      ask("language", "Spoken language", LANGUAGES),
    ],
    write: ({ subject, look, length, language }, folder) => {
      const drawn = look !== "3D";
      return {
        goal: [
          `Make a ${drawn ? "hand-drawn 2D" : "3D"} film, ${length} long: ${subject}`,
          OWN,
          steps([
            `Story: who wants what, what goes wrong, how it ends, and a shot list whose lengths add up to ${length}.${folder ? " Save it as film/story.md." : ""}`,
            drawn ? "Characters and places, one `drawings` card each, with mouths, blinks and every arm joined to its shoulder." : "Characters and places, one 3D model card each, with faces and the movements the shots need.",
            `The whole film as one ${drawn ? "`anime` card in pencil" : "`film` card in its sketch look"}, to judge the timing before the finish.`,
            "Colour, light, movement and effects. Never more than three flashes in a second.",
            `Sound effects and music chosen for each shot, and the spoken lines in ${language || "the language of this request"}, with subtitles if that is not the viewer's.`,
            "Watch it through shot by shot, list what is wrong and send card edits until nothing is.",
          ]),
          SHARED,
          drawn ? "The human records or picks the voices and presses Export video: tell them which file each line needs." : "The human presses Export video on the last card: tell them when it is ready.",
        ].join("\n\n"),
        doneWhen: [
          ...(folder ? ["film/story.md holds the story and the shot list"] : []),
          `The finished film card is in this conversation and lasts about ${length}`,
          "Every shot has its picture, movement and sound, and every spoken line its subtitle",
          "Another AI went through every shot and its findings are fixed",
        ],
      };
    },
  },
  {
    id: "game", name: "Game with a trailer", hint: "A small game that runs in a browser, tested, with a film card as its trailer", folder: true,
    asks: [
      ask("subject", "What is the game?", "Glide between floating islands and bring scattered light home", { needed: true }),
      ask("look", "Look", "", { choices: ["3D", "2D"] }),
      ask("length", "How long is one play?", "", { choices: ["3 minutes", "10 minutes", "Endless"] }),
      ask("language", "Language", "English"),
    ],
    write: ({ subject, look, length, language }) => ({
      goal: [
        `Make a small ${look} game that runs in a browser: ${subject}`,
        `One play: ${length.toLowerCase()}. Language: ${language || "English"}. ${OWN}`,
        steps([
          "Design on one page, game/design.md: the goal, the controls, the rules, how you lose and win, and what makes the second play better.",
          "The rules as plain code without a picture, with tests for each one, before anything is drawn.",
          "The characters and the place, as cards first, then in the game.",
          "The playable game at game/index.html. It opens from disk without a server or the internet.",
          "Sounds and music, each with a way to turn it off; keyboard and touch controls; a pause.",
          "Play it from start to finish by script as well as by reading: that every goal can be reached is a test.",
          "A trailer as a film card from the game's own characters: what you do, what goes wrong, the name.",
        ]),
        SHARED,
      ].join("\n\n"),
      doneWhen: [
        "The design is in game/design.md",
        "The game is at game/index.html and opens without the internet",
        "The game's tests pass, and one of them plays it to the end",
        "The trailer is a film card in this conversation",
        "game/README.md says how to play and lists what was borrowed, with its licence",
      ],
    }),
  },
  {
    id: "model", name: "3D model for a game engine", hint: "A jointed, animated model to export for Blender, Unity or Unreal",
    asks: [
      ask("subject", "What is it?", "A tortoise that carries a small tea house", { needed: true }),
      ask("look", "Look", "", { choices: ["Realistic", "Cartoon", "Low poly"] }),
      ask("moves", "Movements", "Rest, walk, turn, sit down"),
    ],
    write: ({ subject, look, moves }) => ({
      goal: [
        `Make a ${look.toLowerCase()} 3D model for a game engine: ${subject}`,
        `Movements: ${moves || "rest, walk and one that fits it"}. ${OWN}`,
        steps([
          "Its proportions and how it moves, in a few lines, before any shape.",
          "Blockout: one 3D model card with every part joined to the part that carries it.",
          "Shape: smooth forms, nothing floating, nothing sunk into something else.",
          "Surface and colour, then one animation for each movement, with feet that stay on the ground.",
          "Sounds for the movements that need them.",
          "Look at every movement from the side and the front, and send card edits until each one reads.",
        ]),
        SHARED,
        "The human presses Export glTF on the last card: say which version that is, and how to bring it into Blender, Unity or Unreal.",
      ].join("\n\n"),
      doneWhen: [
        "The last 3D model card has every movement asked for",
        "Every part is joined, and nothing floats or cuts through another part",
        "Another AI checked each movement and its findings are fixed",
      ],
    }),
  },
  {
    id: "app", name: "App, from idea to release", hint: "Plan, build, test and package a small program in this project folder", folder: true,
    asks: [
      ask("subject", "What should it do?", "Track which plants need water today", { needed: true }),
      ask("who", "Who is it for?", "Me, on my laptop and phone"),
      ask("kind", "Kind", "", { choices: ["Web page", "Command-line tool", "Desktop app"] }),
    ],
    write: ({ subject, who, kind }) => ({
      goal: [
        `Build a ${kind.toLowerCase()}: ${subject}`,
        who && `It is for: ${who}.`,
        steps([
          "docs/plan.md: what the first version does, what it leaves out, and the riskiest part.",
          "The riskiest part first, small and working.",
          "The rest in small pieces, each with a test that fails without it.",
          "Use it as that person would, also with wrong input, an empty start and no connection.",
          "README.md: how to install, start and use it, and what it does with the person's data.",
          "A release build from a clean copy, and notes that say what was not tried.",
        ]),
        SHARED,
        "Publishing it anywhere is the human's decision: prepare it and stop there.",
      ].filter(Boolean).join("\n\n"),
      doneWhen: [
        "The plan is in docs/plan.md",
        "All tests pass",
        "A release build from a clean copy works",
        "README.md says how to install, start and use it",
      ],
    }),
  },
];

/** The answers a template starts with: the first of each choice, and nothing for what is typed. */
export const firstAnswers = (template) => Object.fromEntries(template.asks.map((each) => [each.id, each.choices?.[0] ?? ""]));

/** A mission's goal and conditions from the answers, or null while a needed one is missing. `folder` says whether the chat has a project folder. */
export function missionFrom(template, answers, folder) {
  const clean = Object.fromEntries(template.asks.map(({ id, choices }) => {
    const given = String(answers[id] ?? "").replace(/\s+/g, " ").trim().slice(0, 400);
    return [id, choices ? (choices.includes(given) ? given : choices[0]) : given.replace(/[.\s]+$/, "")];
  }));
  if (template.asks.some(({ id, needed }) => needed && !clean[id])) return null;
  const { goal, doneWhen } = template.write(clean, folder);
  return { goal, conditions: doneWhen.join("\n") };
}

// Read only the numbered block produced by steps(). Never interpret a number in an answer as a step.
export function templateSteps(goal) {
  const sections = goal.split("\n\n");
  const index = sections.findIndex((section) => section.startsWith("Steps, in order:\n"));
  if (index < 1 || sections[index + 1] !== SHARED) return [];
  const items = sections[index].split("\n").slice(1);
  if (!items.length || items.length > 12 || items.some((item, i) => !item.startsWith(`${i + 1}. `) || !item.split(". ").slice(1).join(". ").trim())) return [];
  return items.map((item, i) => {
    const task = item.slice(String(i + 1).length + 2);
    // Keep the brief, authorship constraints and release boundary, but never assign the
    // rest of the template to the worker or require the whole project as evidence.
    const instruction = `Work only on step ${i + 1} of ${items.length}. Check prerequisites first. If one is missing, report it and stop.\n${task}`;
    const brief = sections.slice(0, index);
    const limits = sections.slice(index + 2);
    const goal = [instruction, ...brief, "Have a second AI check this step when available. Show evidence and stop before the next step.", ...limits].join("\n\n");
    const condition = `Step ${i + 1} is complete with a checked file or successful command as evidence.`;
    return { task, goal, conditions: [...task].length <= 300 ? task + "\n" + condition : condition };
  });
}
