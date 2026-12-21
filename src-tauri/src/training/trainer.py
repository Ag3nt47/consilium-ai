"""Optional PEFT runner. Heavy imports belong exclusively to the downloaded trainer venv."""
import argparse
import json
import os
from pathlib import Path

MAX_SEQUENCE_LENGTH = 2048


def approved_rows(path):
    with Path(path).open(encoding="utf-8") as source:
        for line in source:
            if not line.strip():
                continue
            row = json.loads(line)
            if row.get("approved_by") != "human" or not row.get("prompt") or not row.get("response"):
                raise ValueError("Training requires explicitly approved prompt/answer rows")
            yield row


def training_example(tokenizer, row):
    prompt = [{"role": "user", "content": row["prompt"]}]
    answer = prompt + [{"role": "assistant", "content": row["response"]}]
    if tokenizer.chat_template:
        prefix = tokenizer.apply_chat_template(prompt, tokenize=True, add_generation_prompt=True)
        full = tokenizer.apply_chat_template(answer, tokenize=True)
    else:
        prefix = tokenizer.encode("User:\n" + row["prompt"] + "\nAssistant:\n", add_special_tokens=True)
        full = prefix + tokenizer.encode(row["response"], add_special_tokens=False)
        if tokenizer.eos_token_id is not None:
            full.append(tokenizer.eos_token_id)

    # Some tokenizers merge the last prompt token into the first answer token. Mask only the
    # matching prefix so the adapter learns from the response, not from the prompt itself.
    prefix_length = 0
    for first, second in zip(prefix, full):
        if first != second:
            break
        prefix_length += 1
    if len(full) > MAX_SEQUENCE_LENGTH or prefix_length >= len(full):
        return None
    return {"input_ids": full, "labels": [-100] * prefix_length + full[prefix_length:]}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", required=True, type=Path)
    parser.add_argument("--dataset", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--qlora", action="store_true")
    args = parser.parse_args()

    # A run uses local snapshots only and never loads Python supplied by a model repository.
    for key in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE", "HF_DATASETS_OFFLINE", "HF_HUB_DISABLE_TELEMETRY", "WANDB_DISABLED"):
        os.environ[key] = "1" if key != "WANDB_DISABLED" else "true"
    import torch
    from peft import LoraConfig, get_peft_model, prepare_model_for_kbit_training
    from transformers import AutoModelForCausalLM, AutoTokenizer, BitsAndBytesConfig, Trainer, TrainingArguments

    if args.qlora and not torch.cuda.is_available():
        raise RuntimeError("QLoRA requires a CUDA-enabled PyTorch installation")
    base = str(args.base.resolve(strict=True))
    tokenizer = AutoTokenizer.from_pretrained(base, local_files_only=True, trust_remote_code=False)
    if tokenizer.pad_token_id is None:
        tokenizer.pad_token = tokenizer.eos_token
    if tokenizer.pad_token_id is None:
        raise ValueError("The local tokenizer has no usable padding token")

    examples = [training_example(tokenizer, row) for row in approved_rows(args.dataset)]
    examples = [row for row in examples if row is not None]
    if len(examples) < 5:
        raise ValueError("At least five approved examples must fit the 2048-token training context")
    # Keep input length and padding under explicit control for both CUDA and CPU/MPS.
    def collate(rows):
        length = max(len(row["input_ids"]) for row in rows)
        ids, labels, attention = [], [], []
        for row in rows:
            n = len(row["input_ids"])
            ids.append(row["input_ids"] + [tokenizer.pad_token_id] * (length - n))
            labels.append(row["labels"] + [-100] * (length - n))
            attention.append([1] * n + [0] * (length - n))
        return {"input_ids": torch.tensor(ids), "labels": torch.tensor(labels), "attention_mask": torch.tensor(attention)}

    use_bf16 = torch.cuda.is_available() and torch.cuda.is_bf16_supported()
    dtype = torch.bfloat16 if use_bf16 else torch.float16 if torch.cuda.is_available() else torch.float32
    options = {"local_files_only": True, "trust_remote_code": False, "use_safetensors": True, "torch_dtype": dtype}
    if args.qlora:
        options["quantization_config"] = BitsAndBytesConfig(load_in_4bit=True, bnb_4bit_quant_type="nf4", bnb_4bit_compute_dtype=dtype, bnb_4bit_use_double_quant=True)
        options["device_map"] = {"": torch.cuda.current_device()}
    model = AutoModelForCausalLM.from_pretrained(base, **options)
    if args.qlora:
        model = prepare_model_for_kbit_training(model)
    model.config.use_cache = False
    model = get_peft_model(model, LoraConfig(r=16, lora_alpha=32, lora_dropout=0.05, task_type="CAUSAL_LM", target_modules="all-linear"))

    trainer = Trainer(model=model, train_dataset=examples, data_collator=collate, args=TrainingArguments(
        output_dir=str(args.output.parent / "checkpoints"), num_train_epochs=2,
        per_device_train_batch_size=1, gradient_accumulation_steps=4,
        learning_rate=0.0002, save_strategy="no", logging_steps=1,
        report_to=[], seed=1, bf16=use_bf16, fp16=torch.cuda.is_available() and not use_bf16,
        remove_unused_columns=False,
    ))
    trainer.train()
    args.output.mkdir(parents=True, exist_ok=False)
    model.save_pretrained(args.output, safe_serialization=True)
    (args.output / "consilium-training.json").write_text(json.dumps({"used_rows": len(examples)}) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
