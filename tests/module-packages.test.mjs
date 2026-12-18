import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import {
  MAX_MANIFEST_BYTES,
  MAX_PACKAGE_BYTES,
  MAX_PROMPT_BYTES,
  generateKeyPair,
  isValidSemver,
  signModulePackage,
  validateManifest,
  verifyModulePackage,
} from "../scripts/module-package.mjs";

const CROSS_LANGUAGE_PUBLIC_KEY = "ICIrb+xIeoC4AWUg/91hfkEfvh/wE/JioPBeWQ+8ZNI=";
const CROSS_LANGUAGE_FINGERPRINT = "sha256:2d04736f025efd203b853d7ebbc61f1ecfeece9e2732f98c8cc8ceb8d79106f5";
const CROSS_LANGUAGE_PACKAGE = {
  package_version: 1,
  publisher_id: "example-publisher",
  key_id: "k1",
  algorithm: "ed25519-sha256",
  manifest_json:
    '{"schema_version":1,"id":"release-readiness","name":"Release Readiness","version":"0.2.0","description":"Verify release checklist.","actions":[{"id":"review","name":"Review","prompt":"Check release evidence."}]}',
  manifest_sha256: "7419b5a3e564b53e754bd3849640ceaf1846e84dc76c019d29df5399a2c8fe9c",
  signature: "bss5m4iRWvxl+WR2aBExdavfVaLLy9cSER9CO/jvCjRqwTuPm/8LkVWVJIXFVHedDBFpFMC51WeeP87tDlkVDQ==",
};

test("verifies the cross-language Ed25519 signed package vector", () => {
  const verified = verifyModulePackage(CROSS_LANGUAGE_PACKAGE, CROSS_LANGUAGE_PUBLIC_KEY);
  assert.equal(verified.publisherId, "example-publisher");
  assert.equal(verified.keyId, "k1");
  assert.equal(verified.fingerprint, CROSS_LANGUAGE_FINGERPRINT);
  assert.equal(verified.manifest.id, "release-readiness");
  assert.equal(verified.manifest.version, "0.2.0");

  const hexKey = Buffer.from(CROSS_LANGUAGE_PUBLIC_KEY, "base64").toString("hex");
  const verifiedHex = verifyModulePackage(CROSS_LANGUAGE_PACKAGE, hexKey);
  assert.equal(verifiedHex.fingerprint, CROSS_LANGUAGE_FINGERPRINT);
});

test("rejects tampered manifest, publisher, key id, or wrong key", () => {
  const other = generateKeyPair();
  assert.throws(() => verifyModulePackage(CROSS_LANGUAGE_PACKAGE, other.publicKeyBase64), /signature verification failed/i);

  assert.throws(
    () => verifyModulePackage({ ...CROSS_LANGUAGE_PACKAGE, publisher_id: "other-publisher" }, CROSS_LANGUAGE_PUBLIC_KEY),
    /signature verification failed/i,
  );
  assert.throws(
    () => verifyModulePackage({ ...CROSS_LANGUAGE_PACKAGE, key_id: "k2" }, CROSS_LANGUAGE_PUBLIC_KEY),
    /signature verification failed/i,
  );
  assert.throws(
    () =>
      verifyModulePackage(
        {
          ...CROSS_LANGUAGE_PACKAGE,
          manifest_json: CROSS_LANGUAGE_PACKAGE.manifest_json.replace("0.2.0", "0.2.1"),
        },
        CROSS_LANGUAGE_PUBLIC_KEY,
      ),
    /manifest_sha256/,
  );
});

test("CLI keygen, sign, and verify work end-to-end across temporary directories", () => {
  const dir = mkdtempSync(join(tmpdir(), "consilium-module-cli-"));
  try {
    const manifestPath = join(dir, "module.json");
    writeFileSync(
      manifestPath,
      JSON.stringify({
        schema_version: 1,
        id: "demo-tool",
        name: "Demo Tool",
        version: "1.0.0",
        description: "Demo workflow.",
        actions: [{ id: "run", name: "Run check", prompt: "Run check." }],
      }),
      "utf8",
    );

    const keyOut = JSON.parse(
      execFileSync(
        process.execPath,
        ["scripts/module-package.mjs", "keygen", "--publisher", "acme", "--key", "main-1", "--out-dir", dir],
        { encoding: "utf8" },
      ),
    );
    const pubJson = JSON.parse(readFileSync(keyOut.publicPath, "utf8"));
    assert.equal(pubJson.publisher_id, "acme");
    assert.equal(pubJson.key_id, "main-1");

    const pkgPath = join(dir, "demo-tool.consilium-module.json");
    execFileSync(
      process.execPath,
      [
        "scripts/module-package.mjs",
        "sign",
        "--manifest",
        manifestPath,
        "--private-key",
        keyOut.privatePath,
        "--publisher",
        "acme",
        "--key",
        "main-1",
        "--out",
        pkgPath,
      ],
      { encoding: "utf8" },
    );

    const verified = JSON.parse(
      execFileSync(
        process.execPath,
        ["scripts/module-package.mjs", "verify", "--package", pkgPath, "--public-key", pubJson.public_key],
        { encoding: "utf8" },
      ),
    );
    assert.equal(verified.manifest.id, "demo-tool");
    assert.equal(verified.fingerprint, pubJson.fingerprint);

    const signed = signModulePackage({
      manifestJson: readFileSync(manifestPath, "utf8"),
      privateKeyPem: readFileSync(keyOut.privatePath, "utf8"),
      publisherId: "acme",
      keyId: "main-1",
    });
    assert.equal(verifyModulePackage(signed, pubJson.public_key).manifest.version, "1.0.0");

    assert.equal(isValidSemver("18446744073709551615.0.0"), true);
    assert.equal(isValidSemver("18446744073709551616.0.0"), false);
    assert.equal(isValidSemver("1.0.0-18446744073709551616"), false);

    for (const invalidVersion of [
      "01.0.0",
      "1.0.0-01",
      "18446744073709551616.0.0",
      "1.0.0-18446744073709551616",
      "1.0.0+very.long.build.metadata.exceeding.32",
    ]) {
      assert.throws(
        () =>
          signModulePackage({
            manifestJson: JSON.stringify({
              schema_version: 1,
              id: "demo-tool",
              name: "Demo Tool",
              version: invalidVersion,
              description: "Demo workflow.",
              actions: [{ id: "run", name: "Run check", prompt: "Run check." }],
            }),
            privateKeyPem: readFileSync(keyOut.privatePath, "utf8"),
            publisherId: "acme",
            keyId: "main-1",
          }),
        /SemVer/,
        invalidVersion,
      );
    }

    const privateKeyPem = readFileSync(keyOut.privatePath, "utf8");
    const baseManifest = {
      schema_version: 1,
      id: "demo-tool",
      name: "Demo Tool",
      version: "1.0.0",
      description: "Demo workflow.",
      actions: [{ id: "run", name: "Run check", prompt: "Run check." }],
    };

    const rendererOnlyManifest = {
      schema_version: 1,
      id: "step-preview",
      name: "STEP Preview",
      version: "1.0.0",
      description: "Sandboxed optional CAD renderer.",
      renderers: [{
        id: "step",
        name: "STEP model",
        format: "sandboxed-html",
        extensions: [".STEP", "step", "stp"],
        document: "<!doctype html><script>addEventListener('message', () => {})</script>",
      }],
    };
    const rendererOnly = validateManifest(JSON.stringify(rendererOnlyManifest));
    assert.equal(rendererOnly.renderers[0].format, "sandboxed-html");
    assert.equal(rendererOnly.actions.length, 0);

    const invalidManifestCases = [
      ["unknown root field", { ...baseManifest, extra: true }, /Unknown field `extra`/],
      ["unknown connector", { ...baseManifest, connector: { adapter: "unknown-tool" } }, /unsupported connector adapter/],
      ["unknown connector field", { ...baseManifest, connector: { adapter: "optimus", cmd: "x" } }, /Unknown field `cmd`/],
      ["duplicate action id", { ...baseManifest, actions: [baseManifest.actions[0], { ...baseManifest.actions[0] }] }, /invalid or duplicated/],
      ["oversized prompt", { ...baseManifest, actions: [{ id: "run", name: "Run", prompt: "a".repeat(MAX_PROMPT_BYTES + 1) }] }, /16384 bytes/],
      ["control char in name", { ...baseManifest, name: "Demo\nTool" }, /control character/],
      ["escaped unpaired surrogate in name", { ...baseManifest, name: "\uD800" }, /unpaired Unicode surrogate/],
      ["escaped unpaired surrogate in prompt", { ...baseManifest, actions: [{ ...baseManifest.actions[0], prompt: "\uD800" }] }, /needs a prompt/],
      ["invalid extension", { ...baseManifest, actions: [{ id: "run", name: "Run", prompt: "Go.", files: { extensions: ["bad ext"] } }] }, /invalid file extension/],
      ["non-ASCII extension that lowercases to ASCII", { ...baseManifest, actions: [{ id: "run", name: "Run", prompt: "Go.", files: { extensions: ["K"] } }] }, /invalid file extension/],
      ["too many extensions", { ...baseManifest, actions: [{ id: "run", name: "Run", prompt: "Go.", files: { extensions: Array.from({ length: 17 }, (_, i) => `e${i}`) } }] }, /more than 16/],
      ["unknown files field", { ...baseManifest, actions: [{ id: "run", name: "Run", prompt: "Go.", files: { glob: "*" } }] }, /Unknown field `glob`/],
      ["no capability", { ...baseManifest, actions: [] }, /at least one action or sandboxed renderer/],
      ["unsafe renderer format", { ...rendererOnlyManifest, actions: [], renderers: [{ ...rendererOnlyManifest.renderers[0], format: "webview" }] }, /unsupported format/],
      ["unknown renderer field", { ...rendererOnlyManifest, actions: [], renderers: [{ ...rendererOnlyManifest.renderers[0], command: "run" }] }, /Unknown field `command`/],
      ["renderer extension collision", { ...rendererOnlyManifest, actions: [], renderers: [rendererOnlyManifest.renderers[0], { ...rendererOnlyManifest.renderers[0], id: "other", extensions: ["STEP"] }] }, /claimed by more than one renderer/],
      ["oversized renderer", { ...rendererOnlyManifest, actions: [], renderers: [{ ...rendererOnlyManifest.renderers[0], document: "x".repeat(48 * 1024 + 1) }] }, /49152 bytes/],
    ];

    for (const [label, candidate, pattern] of invalidManifestCases) {
      assert.throws(
        () =>
          signModulePackage({
            manifestJson: JSON.stringify(candidate),
            privateKeyPem,
            publisherId: "acme",
            keyId: "main-1",
          }),
        pattern,
        label,
      );
      assert.throws(() => validateManifest(JSON.stringify(candidate)), pattern, label);
    }

    // Valid connector + normalized files metadata passes parity validation.
    assert.equal(
      validateManifest(
        JSON.stringify({
          ...baseManifest,
          connector: { adapter: "angerona" },
          actions: [
            {
              id: "run",
              name: "Run",
              description: "Check\tmultiline\nok",
              prompt: "Go.",
              files: { required: true, multiple: false, extensions: [".MD", "json"] },
            },
          ],
        }),
      ).connector.adapter,
      "angerona",
    );

    // The signer accepts every adapter the app knows (parity with module_connectors::known).
    for (const adapter of ["angerona", "angerona-mini-scanner", "jarvis", "optimus"]) {
      assert.equal(validateManifest(JSON.stringify({ ...baseManifest, connector: { adapter } })).connector.adapter, adapter);
    }

    // Unknown outer package fields and oversized packages are rejected.
    assert.throws(
      () => verifyModulePackage({ ...signed, unexpected: 1 }, pubJson.public_key),
      /Unknown field `unexpected`/,
    );

    // Escaped quotes can fit in <=64 KiB manifest_json yet exceed 128 KiB when wrapped in a formatted package.
    const denseQuotes = {
      ...baseManifest,
      actions: Array.from({ length: 5 }, (_, index) => ({
        id: `a${index}`,
        name: `A${index}`,
        prompt: '"'.repeat(6520),
      })),
    };
    const denseJson = JSON.stringify(denseQuotes);
    assert.ok(Buffer.byteLength(denseJson, "utf8") <= MAX_MANIFEST_BYTES);
    assert.throws(
      () =>
        signModulePackage({
          manifestJson: denseJson,
          privateKeyPem,
          publisherId: "acme",
          keyId: "main-1",
        }),
      /exceeds 131072 bytes/,
    );

    const plainManifest = JSON.stringify({ ...baseManifest, name: "Demo 🚀 Tool" });
    const exactManifest = plainManifest + " ".repeat(MAX_MANIFEST_BYTES - Buffer.byteLength(plainManifest));
    const signBoundary = () => execFileSync(
      process.execPath,
      ["scripts/module-package.mjs", "sign", "--manifest", manifestPath, "--private-key", keyOut.privatePath,
        "--publisher", "acme", "--key", "main-1", "--out", pkgPath],
      { encoding: "utf8", stdio: "pipe" },
    );
    for (const [invalid, pattern] of [
      [plainManifest.replace('"schema_version":1', '"schema_version":1.0'), /schema_version must be written as the integer 1/],
      [plainManifest.replace('"schema_version":1', '"schema_version":1e0'), /schema_version must be written as the integer 1/],
      [plainManifest.replace('"name":"Demo 🚀 Tool"', '"name":"First","na\\u006de":"Demo 🚀 Tool"'), /Duplicate field "name"/],
      [plainManifest.replace('"prompt":"Run check."', '"prompt":"First","prompt":"Run check."'), /Duplicate field "prompt"/],
    ]) {
      assert.notEqual(invalid, plainManifest);
      writeFileSync(manifestPath, invalid);
      assert.throws(signBoundary, pattern);
    }
    writeFileSync(manifestPath, exactManifest);
    signBoundary();
    const boundaryPackage = JSON.parse(readFileSync(pkgPath, "utf8"));
    assert.equal(verifyModulePackage(boundaryPackage, pubJson.public_key).manifest.name, "Demo 🚀 Tool");
    writeFileSync(manifestPath, exactManifest + " ");
    assert.throws(signBoundary, /exceeds 65536 bytes/);

    const exactPackage = JSON.stringify(signed).padEnd(MAX_PACKAGE_BYTES, " ");
    const verifyBoundary = () => execFileSync(
      process.execPath,
      ["scripts/module-package.mjs", "verify", "--package", pkgPath, "--public-key", pubJson.public_key],
      { encoding: "utf8", stdio: "pipe" },
    );
    for (const [invalid, pattern] of [
      [exactPackage.replace('"package_version":1', '"package_version":1e0'), /package_version must be written as the integer 1/],
      [exactPackage.replace('"key_id":"main-1"', '"key_id":"other","key_id":"main-1"'), /Duplicate field "key_id"/],
    ]) {
      assert.notEqual(invalid, exactPackage);
      writeFileSync(pkgPath, invalid.trimEnd());
      assert.throws(verifyBoundary, pattern);
    }
    writeFileSync(pkgPath, exactPackage);
    assert.equal(JSON.parse(verifyBoundary()).manifest.id, "demo-tool");
    writeFileSync(pkgPath, exactPackage + " ");
    assert.throws(verifyBoundary, /exceeds 131072 bytes/);

    const oversizedPkgPath = join(dir, "oversized.consilium-module.json");
    writeFileSync(
      oversizedPkgPath,
      JSON.stringify({ ...signed, signature: "A".repeat(MAX_PACKAGE_BYTES) }),
      "utf8",
    );
    assert.throws(
      () =>
        execFileSync(
          process.execPath,
          ["scripts/module-package.mjs", "verify", "--package", oversizedPkgPath, "--public-key", pubJson.public_key],
          { encoding: "utf8", stdio: "pipe" },
        ),
      /exceeds 131072 bytes/,
    );

    const invalidUtf8Path = join(dir, "invalid-utf8.consilium-module.json");
    writeFileSync(invalidUtf8Path, Buffer.concat([Buffer.from('{"module":"'), Buffer.from([0xff]), Buffer.from('"}')]));
    assert.throws(
      () =>
        execFileSync(
          process.execPath,
          ["scripts/module-package.mjs", "verify", "--package", invalidUtf8Path, "--public-key", pubJson.public_key],
          { encoding: "utf8", stdio: "pipe" },
        ),
      /not valid for encoding utf-8/i,
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
