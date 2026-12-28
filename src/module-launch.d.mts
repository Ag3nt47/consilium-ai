import type { InstalledModule, ModuleAction, ModuleCatalog, ModuleFiles } from "./api";

export function moduleFileName(path: string): string;
export function validateModuleFiles(paths: string[], rule: ModuleFiles | null): string | null;
export function builtinModuleReleaseUrl(id: string, ownedRepositories: readonly string[]): string | null;
export function moduleActionAllowed(module: InstalledModule, action: ModuleAction): boolean;
export function refreshedAngeronaAction(catalog: ModuleCatalog, module: InstalledModule, action: ModuleAction): { module: InstalledModule; action: ModuleAction };
export function moduleLaunchPrompt(module: InstalledModule, action: ModuleAction): string;
