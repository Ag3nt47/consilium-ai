"""Merge a finished PEFT adapter into a new local Ollama-compatible checkpoint."""
import argparse
import os
from pathlib import Path


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", required=True, type=Path)
    parser.add_argument("--adapter", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    for name in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE", "HF_HUB_DISABLE_TELEMETRY"):
        os.environ[name] = "1"
    from peft import PeftModel
    from transformers import AutoModelForCausalLM, AutoTokenizer

    base = str(args.base.resolve(strict=True))
    adapter = str(args.adapter.resolve(strict=True))
    model = AutoModelForCausalLM.from_pretrained(base, local_files_only=True, trust_remote_code=False,
                                                use_safetensors=True, torch_dtype="auto", low_cpu_mem_usage=True)
    model = PeftModel.from_pretrained(model, adapter, local_files_only=True, is_trainable=False)
    merged = model.merge_and_unload(safe_merge=True)
    tokenizer = AutoTokenizer.from_pretrained(base, local_files_only=True, trust_remote_code=False)
    args.output.mkdir(parents=True, exist_ok=False)
    merged.save_pretrained(args.output, safe_serialization=True, max_shard_size="4GB")
    tokenizer.save_pretrained(args.output)


if __name__ == "__main__":
    main()
