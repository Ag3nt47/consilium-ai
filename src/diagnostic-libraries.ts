// Vite includes only these declarations in the local worker. No workspace discovery,
// network resolution or project configuration is needed.
export const libraries = import.meta.glob<string>([
  "../node_modules/typescript-ast/lib/lib.es20{15,16,17,18,19,20,21}*.d.ts",
  "../node_modules/typescript-ast/lib/lib.{es5,dom*,decorators*,scripthost,webworker.importscripts}.d.ts",
], { query: "?raw", eager: true, import: "default" });
