#!/usr/bin/env node
// Cross-platform Ed25519 signing and verification CLI for Consilium module packages.
//
// Usage:
//   node scripts/module-package.mjs keygen --publisher <id> --key <key-id> --out-dir <dir>
//   node scripts/module-package.mjs sign --manifest <module.json> --private-key <key.pem> --publisher <id> --key <key-id> --out <out.consilium-module.json>
//   node scripts/module-package.mjs verify --package <pkg.consilium-module.json> --public-key <base64-or-hex>

import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign as edSign, verify as edVerify } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { pathToFileURL } from "node:url";

export const PACKAGE_VERSION = 1;
export const ALGORITHM = "ed25519-sha256";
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

function validateManifestBasic(manifestJson) {
  if (Buffer.byteLength(manifestJson, "utf8") > 64 * 1024) {
    throw new Error("module.json exceeds 64 KiB.");
  }
  const parsed = JSON.parse(manifestJson);
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error("module.json must be a JSON object.");
  }
  if (parsed.schema_version !== 1) throw new Error("manifest schema_version must be 1.");
  if (!isValidId(parsed.id)) throw new Error(`invalid manifest id: ${parsed.id}`);
  if (typeof parsed.name !== "string" || !parsed.name.trim()) throw new Error("manifest name is empty.");
  if (typeof parsed.version !== "string" || parsed.version.length > 32 || !isValidSemver(parsed.version)) {
    throw new Error(`manifest version must be valid SemVer (e.g. 1.0.0) up to 32 chars: ${parsed.version}`);
  }
  if (typeof parsed.description !== "string" || !parsed.description.trim()) throw new Error("manifest description is empty.");
  if (!Array.isArray(parsed.actions) || parsed.actions.length === 0 || parsed.actions.length > 16) {
    throw new Error("manifest actions must have 1 to 16 entries.");
  }
  return parsed;
}

export function signModulePackage({ manifestJson, privateKeyPem, publisherId, keyId }) {
  if (!isValidId(publisherId)) throw new Error(`Invalid publisher_id: ${publisherId}`);
  if (!isValidId(keyId)) throw new Error(`Invalid key_id: ${keyId}`);
  validateManifestBasic(manifestJson);
  const manifestSha256 = sha256Hex(Buffer.from(manifestJson, "utf8"));
  const message = Buffer.from(canonicalSigningMessage(publisherId, keyId, manifestSha256), "utf8");
  const key = createPrivateKey(privateKeyPem);
  const signature = edSign(null, message, key);
  if (signature.length !== 64) {
    throw new Error("Expected a 64-byte Ed25519 signature.");
  }
  return {
    package_version: PACKAGE_VERSION,
    publisher_id: publisherId,
    key_id: keyId,
    algorithm: ALGORITHM,
    manifest_json: manifestJson,
    manifest_sha256: manifestSha256,
    signature: signature.toString("base64"),
  };
}

export function verifyModulePackage(pkg, publicKeyInput) {
  if (!pkg || typeof pkg !== "object" || Array.isArray(pkg)) {
    throw new Error("Package must be a JSON object.");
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
  const manifest = validateManifestBasic(pkg.manifest_json);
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
    const manifestJson = readFileSync(manifestPath, "utf8");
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
    const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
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
