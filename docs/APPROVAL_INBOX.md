# Waiting for you

When something waits for your answer in any conversation on this computer, a **Waiting for you**
button with a count appears in the sidebar. It opens one list of all of it: requests, commands,
MCP tool calls and window control, grouped by conversation, with the longest wait first. The
command palette opens it too. The list shows the 100 oldest items across all conversations.
The total and conversation count include later items. The list refreshes as you answer.

- **What you see is what you approve.** The whole request, command or arguments are shown. A
  command that could do lasting damage says why.
- **Review command** opens the full command in a separate window with the sender, conversation,
  shell, message, command number and any risk warning. **Run once** and **Deny** act on that
  specific command. If a refresh replaces the text or the warning, return to the inbox and review
  the new version. Consilium checks the waiting list again when you decide. Escape closes
  the window without answering. Running once leaves automatic approval settings unchanged.
- For a tool call in that list, the open conversation's request tray also offers **Review tool call**.
  **Show in chat** scrolls to the exact box, even if another box appears in the same message.
- **Review tool call** shows the MCP server, tool, full arguments and who receives the result.
  Choose **Show in chat** to read the original message without deciding. **Run once** or
  **Deny** checks the waiting list again. A changed, missing or unreadable call needs a
  fresh review. If the list could not be read, choose **Retry**. An enabled server coming
  online can make a call appear on the next refresh without a new message.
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
how many conversations. It separates the number of tool calls and warns about unreadable chats.
It sends counts only. Names, arguments and answers stay on the computer. What can be answered from the phone has not changed:
requests in the conversation your phone is connected to.

`src-tauri/src/approvals.rs` makes the list. It only reads.

## Installed inbox checks

The inbox lists four kinds of work. Each installed trial used disposable chats and exercised the action available for that kind.

| Item | Installed check | Result |
|---|---|---|
| Command | [Linux 0.6.22](INSTALLED_WORKFLOW_TRIAL.md#waiting-for-you-and-the-live-terminal) | The oldest of two chats came first. Denying one command reduced the count. The other ran once after approval and its receipt named the source message and box. |
| MCP tool | [Windows 0.6.25](https://github.com/Ag3nt47/consilium-ai/actions/runs/53250545716/job/164906574869) | The dialogs showed both sets of arguments. The count fell from two to one to zero. A local test server received only the approved echo. |
| Request | [Windows 0.6.26](https://github.com/Ag3nt47/consilium-ai/actions/runs/53263278016/job/164946934371) | The inbox showed the proposed chat-only role before it existed. Approving the matching request added the role and cleared the inbox. A scripted local member then delegated one task to it. |
| Window control | [Windows 0.6.27](https://github.com/Ag3nt47/consilium-ai/actions/runs/53294056107/job/165044775258) | From Willow, the inbox showed Amber's exact inspection request and offered only **Close** and **Show in chat**. The latter opened the source card. **Deny** cleared the count and wrote one denial for that message and box. Both original messages were unchanged, with no start records or automatic approvals. |

The [0.6.27 check](https://github.com/Ag3nt47/consilium-ai/pull/988) also retested the drawer overlap found in 0.6.22.
With **Live terminal** open, the centre of the inbox's **Close** button lay inside the drawer's screen area.
Windows UI Automation identified the inbox button at that point. Activating it closed only the inbox.
All 21 focused checks passed. On the [0.6.27 source](https://github.com/Ag3nt47/consilium-ai/actions/runs/53262610679),
six inbox tests passed on each of Windows, Linux and Intel macOS, including the oldest-first limit and counts across chats.

Window control stays in the source conversation. The test selected no window and granted no access.
It verifies navigation and refusal only. The native picker, consent and execution, a macOS desktop repeat,
live-provider MCP use and phone behavior remain outside these installed checks.

## Review a Night shift job

Open **Review changes** to compare a finished job side by side. **Show Git patch** switches
to the unified diff. **Merge reviewed changes** is available only for a ready job with a
complete text patch. Consilium checks the job details, patch and saved commit again. Inspect
binary or truncated changes directly in Git. A moved branch stops the merge.

## Review a proposal or trial

In **Control Room → Proposed updates** or **Trial and measurement**, select **Review diff** on
a finished branch. Compare the before and after columns, or select **Unified diff** to see the
Git patch. The window shows which commit you are reviewing.

On a branch ready to merge, **Ask to merge it** reads the patch again. A changed, unreadable,
incomplete or binary patch cannot be submitted from this window. Review the branch directly if
the preview cannot show it all. The request goes to chat for approval of the exact commits.
Consilium checks the approved branch tip again and merges that exact commit. Closing the review sends no decision.
