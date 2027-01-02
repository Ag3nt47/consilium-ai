# Linked computers at work

Linked computers can tell each other how they are doing, and a local AI's answer can be written on
the one that is doing best. Control Room, Local, "Linked computers at work" (`?mesh=1` in the
browser demo). Code: `src-tauri/src/device_power.rs`, `device_power_os.rs`, `mesh.rs`,
`src/features/mesh/`.

## Three switches, all off by default

| Switch | On this computer it means |
|---|---|
| Tell linked computers how this one is doing | Battery, power source, heat and graphics memory go out with the link's heartbeat |
| Take local AI work from linked computers | Another linked computer may have an answer written here |
| Move local AI work away when this computer is strained | Answers may leave this computer |

A move needs both of the last two, one on each side. The first is not needed for a move: without it
the other side only learns that this computer takes work. Any computer can end it by itself, at once.

## What is read

| System | Battery and power source | Heat | Graphics memory |
|---|---|---|---|
| Linux | `/sys/class/power_supply` | the sensors of `sysinfo` | `nvidia-smi`; AMD from `/sys/class/drm` |
| macOS | `pmset -g batt`, `pmset -g` | sensors, and `pmset -g therm` | not read: it is shared with the main memory |
| Windows | `GetSystemPowerStatus` | the sensors `sysinfo` finds, which are often none | `nvidia-smi` |

What cannot be read is shown as not known. It is never taken for good news and never a reason to
move work. Sensors are read every 30 seconds, and only while one of the switches is on or the panel
is open. A battery of a mouse or a headset is not the computer's.

## When an answer moves

A computer is strained when it is hot (within 5 degrees of the limit its sensor names, or 95 without
one), or when it runs on battery with power saving on, or at or below the chosen level (50 percent
unless changed). An answer also moves when a local AI is already writing here and the other computer
says it is idle: that way two linked computers work side by side.

The other computer must have the same local AI with the same model, take work at this moment, and
not be strained. Idle ones come first, then those on mains, then cooler ones, then the one with more
free memory. It is asked again when the work arrives, and takes one moved answer at a time.

- A computer chosen by hand for a model always wins. Then nothing is moved.
- If the other computer refuses or fails, the answer is written here after all.
- Instructions, conversation text and answer use the encrypted way that a hand-chosen computer uses
  already (`peer_model.rs`). No file and no key goes along.
- The words travel as one extra field of the heartbeat. Older versions ignore it. After ten seconds
  of silence a computer's words are forgotten.

- The other computer fits the text to its own model's window, as it does when it is chosen by hand.
  Where that window is smaller, more of the older conversation is left out.

The panel lists the moves since Consilium started. The work log of local AIs names the computer that
wrote the answer. With "Keep facts about each turn" on, each is also
one line of numbers there (`mesh_move`).

## Estimate memory for one model

In **Add your own AI → Plan local model memory and hosts → Whole-model placement**,
the weight field follows the latest Ollama scan for a matching Ollama model name.
A rescan clears the automatic value until it finds one matching size. If you type
a size or clear the field yourself, that choice takes precedence for the same AI,
runner and model while the form is open. Enter the size manually for other runners.
Check that the scanned server has the intended model before saving a host.
The estimate uses the reported file size and the selected runtime allowance.

## Graphics memory together

The panel adds up the free graphics memory that linked computers report and works out where a
model's weights would fit: one card, the cards of one computer, or cards of several, with 1 GB kept
free on each. It starts nothing. Consilium runs each model whole on one computer; running one model
across computers remains the trial described in `LLAMA_RPC_TUNNEL.md`, which was slower than one
computer alone.

## Not verified on hardware

The rules, the reading of each system's answers and one-at-a-time lending are tested, and what a
computer says crosses a real link between two ends on one machine. An answer that moves from start
to end between two computers has not been tried, nor have real batteries, heat and graphics cards.
