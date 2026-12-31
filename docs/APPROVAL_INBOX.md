# Waiting for you

When something waits for your answer in any conversation on this computer, a **Waiting for you**
button with a count appears in the sidebar. It opens one list of all of it: requests, commands,
MCP tool calls and window control, grouped by conversation, with the longest wait first. The
command palette opens it too.

- **What you see is what you approve.** The whole request, command or arguments are shown. A
  command that could do lasting damage says why.
- **Approve, Run and Deny do what the item's own card does.** The rules for what needs approval
  are unchanged. Consilium reads the stored message again and refuses anything that was already
  answered or started.
- **Show in chat** opens the conversation at the message. Window control is always reviewed there,
  because you choose the window. So are changes to a command before you run it, and written answers.
- Items older than a day leave the list, as they leave the tray. They stay in their conversation.
- Commands and tool calls of a conversation that a linked computer owns are approved on that
  computer.
- A command box written by a linked computer's AI never runs here on its own. When this system can
  run it, its box in the chat offers **Run here…**: the system's own dialog shows who wrote it, the
  folder and the whole command every time, and nothing starts until you confirm. It refuses a
  command that installs software or needs administrator rights, and one the other computer's system
  can run itself, so the same box can't run on both.

If Signal is connected, the reply to a message from your phone also says how much is waiting and in
how many conversations. It sends numbers only. What can be answered from the phone has not changed:
requests in the conversation your phone is connected to.

`src-tauri/src/approvals.rs` makes the list. It only reads.
