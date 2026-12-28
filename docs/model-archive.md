# Move an Ollama model to another drive

To free disk space, open **Local AIs → Scan installed models**. The list includes
models too large for this computer, even if you never added them to the Council.
If a compatible split across linked computers looks possible, the scan flags it
as an estimate. Confirm support in the runner before relying on a split.

Turn off the model, choose **Move to drive…**, and select a folder on a
healthy secondary drive. Check the preview and confirm **Move**. On Windows,
Consilium checks the destination volume before copying and again before
asking Ollama to remove the local tag. Moving a model frees disk space only.

The Council keeps the model's card even when the drive is disconnected.
**Restore** copies the verified archive back. For ordinary models,
**Redownload** asks Ollama for the current version of the tag, which can differ
from the archived version. A private or custom tag may only be available from
the archive. Neither operation turns the model on.

**Red Team AI** keeps a dedicated catalogue section. Its four numbered harnesses
run through an assigned Council AI. All models in the catalogue can connect to
configured or Ollama local models, join the Council, use bulk power and automatic
backup, and restore or redownload from verified archives. **Model files** opens
the publisher's files for supported entries. A publisher's source weights may
require a compatible runner or conversion before Ollama can list the model. Use
**Check installed models** to find matching Ollama tags. The archive tools
handle standard local Ollama model manifests, not arbitrary download folders.

## Terminal commands

1. Use `ollama list` to find the exact model tag. Turn the model off in the
   Council and leave its card in place. If `ollama ps` still lists the tag,
   run `ollama stop MODEL` with that tag. Keep the local Ollama service running
   when you apply the move.
2. If you use `OLLAMA_MODELS`, make sure the terminal and the Ollama service
   point to the same model store. Choose an existing folder on the destination
   drive. Consilium uses a `Consilium-models` subfolder there.
3. Preview the move, check the tag and destination, then repeat with `--apply`.
   These PowerShell examples use the root of drive `F:\`. Substitute your tag
   and folder.

```powershell
consilium model-archive move example:7b F:\
consilium model-archive move example:7b F:\ --apply
```

Consilium verifies the archive before asking Ollama to remove the tag. Other
tags may share model files, so the space you recover can be smaller than the
model size. Never delete shared blobs manually.

## Restore

Use the same tag and parent folder. Restore keeps the verified archive on the
drive. Ollama can be offline for the restore. Check `OLLAMA_MODELS` again so
the files return to the intended store.

```powershell
consilium model-archive restore example:7b F:\
consilium model-archive restore example:7b F:\ --apply
```

Start Ollama if needed, confirm the tag appears in `ollama list`, then turn on
the model from its Council card. Both commands only preview changes unless you supply
`--apply`.

## Script shortcuts

With `consilium` on your PATH, run either wrapper from the repository root.
Both support `move` and `restore`. To apply the preview, append `-Apply` in
PowerShell or `--apply` in a Unix shell.

```powershell
.\scripts\move-local-ai.ps1 move example:7b F:\
```

```sh
sh scripts/move-local-ai.sh restore example:7b "/Volumes/External Drive"
```
