import catalogue from "../src-tauri/src/blue_team.json" with { type: "json" };

export const blueModels = catalogue;

// Match a configured model tag, never a display name, a substring or a role prompt.
export function blueModel(tag) {
  if (!tag) return undefined;
  const [repo, variant, ...rest] = tag.trim().toLowerCase().split(":");
  if (rest.length || variant?.includes("cloud")
    || (variant !== undefined && !/^(latest|i?q[1-8](?:_[a-z0-9]+)*|bf16|f16|f32)$/.test(variant))) return undefined;
  return catalogue.find(({ id, source }) =>
    [id, "library/" + id, "registry.ollama.ai/library/" + id, source.toLowerCase(),
      "hf.co/" + source.toLowerCase(), "huggingface.co/" + source.toLowerCase()].includes(repo));
}
