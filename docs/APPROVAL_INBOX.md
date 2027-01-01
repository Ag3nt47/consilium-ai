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
