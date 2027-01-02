# Aurelia HUD disconnect trial

This is a deterministic browser acceptance check for the Document 7 **Consilium integration** gap. It uses the existing scene-chip fixture and a synthetic WebSocket implementation; it does not claim an installed Windows or macOS HUD trial.

With the project dependencies, Playwright and Chromium available (set `CHROMIUM_PATH` for a separately installed browser), run:

```sh
node scripts/check-scene-reply-ui.mjs
```

The check proves that after a scene is shown and an action is routed, a live socket loss:

- clears the scene's HUD ownership before retrying;
- prevents a stale `USER_ACTION` from reaching an AI while the link is offline;
- reconnects on the existing three-second retry; and
- allows the person to choose **Show in Aurelia** to present the scene again.

Evidence is limited to the synthetic browser harness. The installed HUD, a real AI-authored scene, and matched Windows/macOS platform acceptance still require separate native trials.
