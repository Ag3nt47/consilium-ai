#!/usr/bin/env node
// Cross-platform Ed25519 signing and verification CLI for Consilium module packages.
//
// Usage:
//   node scripts/module-package.mjs keygen --publisher <id> --key <key-id> --out-dir <dir>
//   node scripts/module-package.mjs sign --manifest <module.json> --private-key <key.pem> --publisher <id> --key <key-id> --out <out.consilium-module.json>
//   node scripts/module-package.mjs verify --package <pkg.consilium-module.json> --public-key <base64-or-hex>

import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign as edSign, verify as edVerify } from "node:crypto";
import { closeSync, constants, fstatSync, lstatSync, mkdirSync, openSync, readFileSync, readSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { pathToFileURL } from "node:url";

export const PACKAGE_VERSION = 1;
export const ALGORITHM = "ed25519-sha256";
export const MAX_PACKAGE_BYTES = 128 * 1024;
export const MAX_MANIFEST_BYTES = 64 * 1024;
export const MAX_ACTIONS = 16;
export const MAX_RENDERERS = 8;
export const MAX_PROMPT_BYTES = 16 * 1024;
export const MAX_RENDERER_DOCUMENT_BYTES = 48 * 1024;
const KNOWN_CONNECTOR_ADAPTERS = new Set(["angerona", "angerona-mini-scanner", "jarvis", "optimus"]);
const SPKI_ED25519_PREFIX = Buffer.from("302a300506032b6570032100", "hex");
const MAX_SEMVER_U64 = 18446744073709551615n;

export function isValidId(value) {
  return typeof value === "string" && /^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/.test(value);
}

export function isValidSemver(value) {
  if (
    typeof value !== "string" ||
    !/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*)?(?:\+[0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*)?$/.test(
      value,
    )
  ) {
    return false;
  }
  const [withoutBuild] = value.split("+", 1);
  const dashIndex = withoutBuild.indexOf("-");
  const core = dashIndex === -1 ? withoutBuild : withoutBuild.slice(0, dashIndex);
  for (const part of core.split(".")) {
    if (BigInt(part) > MAX_SEMVER_U64) return false;
  }
  if (dashIndex !== -1) {
    const pre = withoutBuild.slice(dashIndex + 1);
    for (const part of pre.split(".")) {
      if (/^\d+$/.test(part) && BigInt(part) > MAX_SEMVER_U64) return false;
    }
  }
  return true;
}

export function sha256Hex(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

export function canonicalSigningMessage(publisherId, keyId, manifestSha256) {
  return `consilium-module-package-v1\n${publisherId}\n${keyId}\n${manifestSha256}`;
}

export function decodePublicKey32(input) {
  const trimmed = String(input ?? "").trim();
  let bytes;
  if (/^[0-9a-fA-F]{64}$/.test(trimmed)) {
    bytes = Buffer.from(trimmed, "hex");
  } else {
    bytes = Buffer.from(trimmed, "base64");
  }
  if (bytes.length !== 32) {
    throw new Error("Ed25519 public key must be 32 bytes (base64 or 64-char hex).");
  }
  return bytes;
}

export function publicKeyFingerprint(rawPublicKey32) {
  return `sha256:${sha256Hex(rawPublicKey32)}`;
}

export function generateKeyPair() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519", {
    publicKeyEncoding: { type: "spki", format: "der" },
    privateKeyEncoding: { type: "pkcs8", format: "pem" },
  });
  if (!publicKey.subarray(0, SPKI_ED25519_PREFIX.length).equals(SPKI_ED25519_PREFIX) || publicKey.length !== 44) {
    throw new Error("Unexpected Ed25519 SPKI encoding.");
  }
  const rawPublic = publicKey.subarray(SPKI_ED25519_PREFIX.length);
  return {
    publicKeyBase64: rawPublic.toString("base64"),
    fingerprint: publicKeyFingerprint(rawPublic),
    privateKeyPem: privateKey,
  };
}

function isPlainObject(value) {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

function denyUnknownFields(object, allowedKeys, label) {
  const allowed = new Set(allowedKeys);
  for (const key of Object.keys(object)) {
    if (!allowed.has(key)) {
      throw new Error(`Unknown field \`${key}\` in ${label}.`);
    }
  }
}

function hasDisallowedControl(value, multiline) {
  for (const ch of value) {
    const code = ch.codePointAt(0);
    const isControl = (code >= 0 && code <= 0x1f) || (code >= 0x7f && code <= 0x9f);
    if (isControl && !(multiline && (ch === "\r" || ch === "\n" || ch === "\t"))) {
      return true;
    }
  }
  return false;
}

// JavaScript trim also strips a BOM, while Rust's str::trim uses Unicode White_Space.
function rustTrim(value) {
  return value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
}

function readBoundedUtf8(path, limit, label) {
  const metadata = lstatSync(path);
  if (!metadata.isFile()) throw new Error(`${label} must be an ordinary regular file.`);
  if (metadata.size > limit) throw new Error(`${label} exceeds ${limit} bytes.`);
  const flags = constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0) | (constants.O_NONBLOCK ?? 0);
  const file = openSync(path, flags);
  try {
    const opened = fstatSync(file);
    if (!opened.isFile() || opened.dev !== metadata.dev || opened.ino !== metadata.ino) {
      throw new Error(`${label} changed while opening it.`);
    }
    const bytes = Buffer.alloc(limit + 1);
    let length = 0;
    while (length < bytes.length) {
      const count = readSync(file, bytes, length, bytes.length - length, null);
      if (count === 0) break;
      length += count;
    }
    if (length > limit) throw new Error(`${label} exceeds ${limit} bytes.`);
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes.subarray(0, length));
  } finally {
    closeSync(file);
  }
}

function validateText(value, label, maxChars, multiline) {
  if (typeof value !== "string") {
    throw new Error(`${label} must be a string.`);
  }
  if (/[\uD800-\uDFFF]/u.test(value)) {
    throw new Error(label + " contains an unpaired Unicode surrogate.");
  }
  const trimmed = rustTrim(value);
  if (!trimmed) {
    throw new Error(`${label} is empty.`);
  }
  if ([...trimmed].length > maxChars) {
    throw new Error(`${label} is longer than ${maxChars} characters.`);
  }
  if (hasDisallowedControl(trimmed, multiline)) {
    throw new Error(`${label} contains an unsupported control character.`);
  }
  return trimmed;
}

function validateExtension(value) {
  if (typeof value !== "string") {
    throw new Error("file extension must be a string.");
  }
  const cleaned = rustTrim(value).replace(/^\.+/, "");
  if (!/^[A-Za-z0-9]{1,16}$/.test(cleaned)) {
    throw new Error(`invalid file extension \`${cleaned}\`.`);
  }
}

// JSON.parse accepts duplicate names and normalizes 1.0 and 1e0 to the number 1.
// The Rust installer rejects both spellings for typed version fields. Scan property
// tokens after JSON.parse validates the syntax so the signed input stays byte-for-byte.
function parseModuleJson(source, versionField) {
  const parsed = JSON.parse(source);
  const scopes = [];
  let previous;
  for (const match of source.matchAll(/"(?:[^"\\]|\\[\s\S])*"|[{}\[\]:]/gu)) {
    const token = match[0];
    if (token === "{") {
      scopes.push(new Set());
    } else if (token === "[") {
      scopes.push(null);
    } else if (token === "}" || token === "]") {
      scopes.pop();
    } else if (token === ":") {
      const name = JSON.parse(previous);
      const fields = scopes.at(-1);
      if (fields.has(name)) throw new Error("Duplicate field " + JSON.stringify(name) + ".");
      fields.add(name);
      if (scopes.length === 1 && name === versionField && parsed[name] === 1
        && !/^[ \t\r\n]*1(?=[ \t\r\n]*[,}])/.test(source.slice(match.index + 1))) {
        throw new Error(name + " must be written as the integer 1.");
      }
    }
    previous = token;
  }
  return parsed;
}

export function validateManifest(manifestJson) {
  if (Buffer.byteLength(manifestJson, "utf8") > MAX_MANIFEST_BYTES) {
    throw new Error("module.json exceeds 64 KiB.");
  }
  const parsed = parseModuleJson(manifestJson, "schema_version");
  if (!isPlainObject(parsed)) {
    throw new Error("module.json must be a JSON object.");
  }
  denyUnknownFields(
    parsed,
    ["schema_version", "id", "name", "version", "description", "connector", "renderers", "actions"],
    "module.json",
  );
  if (parsed.schema_version !== 1) throw new Error("manifest schema_version must be 1.");
  if (!isValidId(parsed.id)) throw new Error(`invalid manifest id: ${parsed.id}`);
  validateText(parsed.name, "name", 80, false);
  if (typeof parsed.version !== "string") {
    throw new Error("version must be a string.");
  }
  const cleanVersion = rustTrim(parsed.version);
  if (!cleanVersion || [...cleanVersion].length > 32 || hasDisallowedControl(cleanVersion, false) || !isValidSemver(cleanVersion)) {
    throw new Error(`manifest version must be valid SemVer (e.g. 1.0.0) up to 32 chars: ${parsed.version}`);
  }
  validateText(parsed.description, "description", 500, true);
  if (parsed.connector !== undefined && parsed.connector !== null) {
    if (!isPlainObject(parsed.connector)) {
      throw new Error("manifest connector must be a JSON object.");
    }
    denyUnknownFields(parsed.connector, ["adapter"], "connector");
    const adapter = validateText(parsed.connector.adapter, "connector adapter", 64, false);
    if (!isValidId(adapter) || !KNOWN_CONNECTOR_ADAPTERS.has(adapter)) {
      throw new Error(`unsupported connector adapter \`${adapter}\`.`);
    }
  }
  if (parsed.actions === undefined) parsed.actions = [];
  if (parsed.renderers === undefined) parsed.renderers = [];
  if (!Array.isArray(parsed.actions) || parsed.actions.length > MAX_ACTIONS) {
    throw new Error(`manifest actions may have at most ${MAX_ACTIONS} entries.`);
  }
  if (!Array.isArray(parsed.renderers) || parsed.renderers.length > MAX_RENDERERS) {
    throw new Error(`manifest renderers may have at most ${MAX_RENDERERS} entries.`);
  }
  if (parsed.actions.length === 0 && parsed.renderers.length === 0) {
    throw new Error("manifest needs at least one action or sandboxed renderer.");
  }
  const actionIds = new Set();
  for (const action of parsed.actions) {
    if (!isPlainObject(action)) {
      throw new Error("manifest action must be a JSON object.");
    }
    denyUnknownFields(action, ["id", "name", "description", "prompt", "files"], "action");
    if (!isValidId(action.id) || actionIds.has(action.id)) {
      throw new Error(`action id \`${action.id}\` is invalid or duplicated.`);
    }
    actionIds.add(action.id);
    validateText(action.name, "action name", 80, false);
    if (action.description !== undefined) {
      if (typeof action.description !== "string") {
        throw new Error("action description must be a string.");
      }
      if (rustTrim(action.description)) {
        validateText(action.description, "action description", 300, true);
      }
    }
    if (typeof action.prompt !== "string") {
      throw new Error(`action \`${action.id}\` prompt must be a string.`);
    }
    const prompt = rustTrim(action.prompt);
    if (!prompt || /[\uD800-\uDFFF]/u.test(prompt) || Buffer.byteLength(prompt, "utf8") > MAX_PROMPT_BYTES || hasDisallowedControl(prompt, true)) {
      throw new Error(`action \`${action.id}\` needs a prompt up to ${MAX_PROMPT_BYTES} bytes.`);
    }
    if (action.files !== undefined && action.files !== null) {
      if (!isPlainObject(action.files)) {
        throw new Error(`action \`${action.id}\` files must be a JSON object.`);
      }
      denyUnknownFields(action.files, ["required", "multiple", "extensions"], "action files");
      if (action.files.required !== undefined && typeof action.files.required !== "boolean") {
        throw new Error(`action \`${action.id}\` files.required must be a boolean.`);
      }
      if (action.files.multiple !== undefined && typeof action.files.multiple !== "boolean") {
        throw new Error(`action \`${action.id}\` files.multiple must be a boolean.`);
      }
      if (action.files.extensions !== undefined) {
        if (!Array.isArray(action.files.extensions)) {
          throw new Error(`action \`${action.id}\` files.extensions must be an array.`);
        }
        if (action.files.extensions.length > 16) {
          throw new Error(`action \`${action.id}\` lists more than 16 file extensions.`);
        }
        for (const ext of action.files.extensions) {
          validateExtension(ext);
        }
      }
    }
  }
  const rendererIds = new Set();
  const rendererExtensions = new Set();
  for (const renderer of parsed.renderers) {
    if (!isPlainObject(renderer)) throw new Error("manifest renderer must be a JSON object.");
    denyUnknownFields(renderer, ["id", "name", "description", "format", "extensions", "document"], "renderer");
    if (!isValidId(renderer.id) || rendererIds.has(renderer.id)) {
      throw new Error(`renderer id \`${renderer.id}\` is invalid or duplicated.`);
    }
    rendererIds.add(renderer.id);
    validateText(renderer.name, "renderer name", 80, false);
    if (renderer.description !== undefined && rustTrim(renderer.description)) {
      validateText(renderer.description, "renderer description", 300, true);
    }
    if (renderer.format !== "sandboxed-html") {
      throw new Error(`renderer \`${renderer.id}\` uses unsupported format \`${renderer.format}\`; expected sandboxed-html.`);
    }
    if (!Array.isArray(renderer.extensions) || renderer.extensions.length === 0 || renderer.extensions.length > 16) {
      throw new Error(`renderer \`${renderer.id}\` must list 1 to 16 file extensions.`);
    }
    const localExtensions = new Set();
    for (const value of renderer.extensions) {
      validateExtension(value);
      const normalized = rustTrim(value).replace(/^\.+/, "").toLowerCase();
      if (localExtensions.has(normalized)) continue;
      localExtensions.add(normalized);
      if (rendererExtensions.has(normalized)) {
        throw new Error(`file extension \`${normalized}\` is claimed by more than one renderer in this module.`);
      }
      rendererExtensions.add(normalized);
    }
    if (typeof renderer.document !== "string" || !rustTrim(renderer.document)
      || Buffer.byteLength(renderer.document, "utf8") > MAX_RENDERER_DOCUMENT_BYTES) {
      throw new Error(`renderer \`${renderer.id}\` needs an inline document up to ${MAX_RENDERER_DOCUMENT_BYTES} bytes.`);
    }
  }
  return parsed;
}

export function signModulePackage({ manifestJson, privateKeyPem, publisherId, keyId }) {
  if (!isValidId(publisherId)) throw new Error(`Invalid publisher_id: ${publisherId}`);
  if (!isValidId(keyId)) throw new Error(`Invalid key_id: ${keyId}`);
  validateManifest(manifestJson);
  const manifestSha256 = sha256Hex(Buffer.from(manifestJson, "utf8"));
  const message = Buffer.from(canonicalSigningMessage(publisherId, keyId, manifestSha256), "utf8");
  const key = createPrivateKey(privateKeyPem);
  const signature = edSign(null, message, key);
  if (signature.length !== 64) {
    throw new Error("Expected a 64-byte Ed25519 signature.");
  }
  const pkg = {
    package_version: PACKAGE_VERSION,
    publisher_id: publisherId,
    key_id: keyId,
    algorithm: ALGORITHM,
    manifest_json: manifestJson,
    manifest_sha256: manifestSha256,
    signature: signature.toString("base64"),
  };
  if (Buffer.byteLength(`${JSON.stringify(pkg, null, 2)}\n`, "utf8") > MAX_PACKAGE_BYTES) {
    throw new Error(`Signed module package exceeds ${MAX_PACKAGE_BYTES} bytes.`);
  }
  return pkg;
}

export function verifyModulePackage(pkg, publicKeyInput) {
  if (!isPlainObject(pkg)) {
    throw new Error("Package must be a JSON object.");
  }
  denyUnknownFields(
    pkg,
    ["package_version", "publisher_id", "key_id", "algorithm", "manifest_json", "manifest_sha256", "signature"],
    "module package",
  );
  if (Buffer.byteLength(JSON.stringify(pkg), "utf8") > MAX_PACKAGE_BYTES) {
    throw new Error(`Module package exceeds ${MAX_PACKAGE_BYTES} bytes.`);
  }
  if (pkg.package_version !== PACKAGE_VERSION) {
    throw new Error(`Unsupported package_version: ${pkg.package_version}`);
  }
  if (pkg.algorithm !== ALGORITHM) {
    throw new Error(`Unsupported algorithm: ${pkg.algorithm}`);
  }
  if (!isValidId(pkg.publisher_id)) throw new Error(`Invalid publisher_id: ${pkg.publisher_id}`);
  if (!isValidId(pkg.key_id)) throw new Error(`Invalid key_id: ${pkg.key_id}`);
  if (typeof pkg.manifest_json !== "string") throw new Error("manifest_json must be a string.");
  const manifest = validateManifest(pkg.manifest_json);
  const expectedHash = sha256Hex(Buffer.from(pkg.manifest_json, "utf8"));
  if (pkg.manifest_sha256 !== expectedHash) {
    throw new Error("manifest_sha256 does not match manifest_json.");
  }
  if (typeof pkg.signature !== "string") throw new Error("signature must be base64 string.");
  const sigBytes = Buffer.from(pkg.signature, "base64");
  if (sigBytes.length !== 64) throw new Error("Ed25519 signature must be 64 bytes.");
  const rawPublic = decodePublicKey32(publicKeyInput);
  const key = createPublicKey({
    key: Buffer.concat([SPKI_ED25519_PREFIX, rawPublic]),
    format: "der",
    type: "spki",
  });
  const message = Buffer.from(
    canonicalSigningMessage(pkg.publisher_id, pkg.key_id, pkg.manifest_sha256),
    "utf8",
  );
  if (!edVerify(null, message, key, sigBytes)) {
    throw new Error("Ed25519 package signature verification failed.");
  }
  return {
    publisherId: pkg.publisher_id,
    keyId: pkg.key_id,
    manifestSha256: pkg.manifest_sha256,
    fingerprint: publicKeyFingerprint(rawPublic),
    manifest,
  };
}

function parseArgs(argv) {
  const flags = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (!token.startsWith("--")) {
      throw new Error(`Unexpected argument: ${token}`);
    }
    const name = token.slice(2);
    const value = argv[i + 1];
    if (!value || value.startsWith("--")) {
      throw new Error(`Missing value for --${name}`);
    }
    flags[name] = value;
    i += 1;
  }
  return flags;
}

function main() {
  const [command, ...rest] = process.argv.slice(2);
  const flags = parseArgs(rest);
  if (command === "keygen") {
    const publisherId = flags.publisher;
    const keyId = flags.key;
    const outDir = resolve(flags["out-dir"] ?? ".");
    if (!isValidId(publisherId)) throw new Error("Provide valid --publisher <id>.");
    if (!isValidId(keyId)) throw new Error("Provide valid --key <key-id>.");
    const { publicKeyBase64, fingerprint, privateKeyPem } = generateKeyPair();
    mkdirSync(outDir, { recursive: true });
    const privatePath = resolve(outDir, `${publisherId}-${keyId}.ed25519.pem`);
    const publicPath = resolve(outDir, `${publisherId}-${keyId}.publisher.json`);
    writeFileSync(privatePath, privateKeyPem, { encoding: "utf8", mode: 0o600 });
    writeFileSync(
      publicPath,
      JSON.stringify(
        {
          publisher_id: publisherId,
          key_id: keyId,
          public_key: publicKeyBase64,
          fingerprint,
        },
        null,
        2,
      ) + "\n",
      "utf8",
    );
    console.log(JSON.stringify({ privatePath, publicPath, publisherId, keyId, publicKeyBase64, fingerprint }, null, 2));
    return;
  }
  if (command === "sign") {
    const manifestPath = resolve(flags.manifest);
    const privatePath = resolve(flags["private-key"]);
    const publisherId = flags.publisher;
    const keyId = flags.key;
    const manifestJson = readBoundedUtf8(manifestPath, MAX_MANIFEST_BYTES, "module.json");
    const privateKeyPem = readFileSync(privatePath, "utf8");
    const pkg = signModulePackage({ manifestJson, privateKeyPem, publisherId, keyId });
    const outPath = resolve(flags.out ?? `${JSON.parse(manifestJson).id}.consilium-module.json`);
    mkdirSync(dirname(outPath), { recursive: true });
    writeFileSync(outPath, JSON.stringify(pkg, null, 2) + "\n", "utf8");
    console.log(JSON.stringify({ outPath, publisher_id: pkg.publisher_id, key_id: pkg.key_id, manifest_sha256: pkg.manifest_sha256 }));
    return;
  }
  if (command === "verify") {
    const pkgPath = resolve(flags.package);
    const pubKey = flags["public-key"];
    const pkg = parseModuleJson(readBoundedUtf8(pkgPath, MAX_PACKAGE_BYTES, "Module package"), "package_version");
    const verified = verifyModulePackage(pkg, pubKey);
    console.log(JSON.stringify(verified, null, 2));
    return;
  }
  throw new Error("Unknown command. Use keygen, sign, or verify.");
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    main();
  } catch (error) {
    console.error(`module-package: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  }
}
