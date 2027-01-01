import { createHarnessReader, type AdapterForm } from "./harness-result.mjs";

// Use the shipped forms even for older chats. Reading a receipt never scans the
// computer for apps or asks the local adapter service to start version probes.
const forms = import.meta.glob<AdapterForm>("../src-tauri/builtin-adapters/*.json", { eager: true, import: "default" });
export const appHarnessResult = createHarnessReader(Object.values(forms));
