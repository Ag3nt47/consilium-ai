# Choose skills and tools for a council member

Open **Get to know a new AI**, turn it on and choose **Ask it…** for the member you want to check. The questions use that member’s allowance. Consilium waits for your confirmation before it asks them.

After the check finishes, expand **Preferred skills and tools** on that member’s card. Choose up to two. Each checkbox shows the exact suggestion added to the model’s chat instructions. For example, choose **Debugging** to remind a model to reproduce a fault before fixing it, and **Repository status** to have it check for pending changes before Git work.

- The four skills offer brief guidance from bundled runbooks. Personal runbooks and vault text stay out of these suggestions.
- The three read-only helpers appear in instructions only when the model already has project access and a workspace. Selecting a helper grants no access, runs no command and changes no approval rule.
- Suggestions continue after the three-answer briefing ends. Review turns and mirrored conversations omit them. A model may choose a different approach.
- Clear a checkbox to stop using its suggestion. Turning off onboarding pauses all its suggestions. **Forget the results** removes that member’s choices and check results on this computer.

Checking the same model again keeps your choices. A changed model receives none of the previous model’s preferences. Check the new model and choose its own preferences.

## Put a project goal first

With **Keep a project memory** on, open a chat with a project folder. Use **Preview project goal** on a checked member’s card. This appears when its three-answer briefing is on and its check found room for at least 3,000 characters.

Review the folder and the first nonblank line beneath the title in `memory/projectbrief.md`. Choose **Use goal in this chat** to put that line first in the project memory block for the member’s first three replies in this chat, including replies it has already given. **Cancel** leaves the previous choice alone. The line must fit within 149 characters and pass the sensitive-text check.

This changes the order of the existing memory extract. It never copies a second version into the prompt or gives the member file access. The onboarding profile saves a fingerprint of the approved line, folder, chat, member and model check. Approving a different goal replaces the previous choice. Changes to the goal, folder, chat or checked model prevent a match. Temporary work folders, mirrored chats, review turns and night jobs do not use the priority.

**Revoke project goal** clears this preference even while onboarding is off. Checking the model again or forgetting the results also clears the approval. Revoke does not delete project files or turn off ordinary project memory.
