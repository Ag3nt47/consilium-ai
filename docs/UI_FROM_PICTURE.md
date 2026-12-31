# Build a screen from a picture

Sends a screenshot or mock-up to the AI you choose with a request to rebuild it as one web page, then lays the page over the picture. Off until you turn it on.

1. Choose or drop a picture and say at what size it was taken. Nothing is sent before you press Send. The picture then goes to that AI as an ordinary attachment.
2. The AI answers in the chat. The panel shows its page over the picture, beside it, or only what differs.
3. Click a place that is wrong, or go there with the arrow keys and press Enter, and say what is wrong there. The marks go to the AI with their position in the page's own pixels.

The page is shown without scripts and without any connection, whatever it contains. "Copy the page" gives you its text.

The AI has to be able to look at pictures. One that cannot is asked to say so and to write no page. There is no score: a number for "how alike" would need a picture of the page itself, and a window cannot take one on every system.

Code: `src/features/ui-from-picture/`. Browser demo: `?uipicture=1`.
