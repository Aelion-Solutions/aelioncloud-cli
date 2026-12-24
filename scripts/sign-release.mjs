#!/usr/bin/env node
// Signs a checksum manifest (e.g. dist/SHA256SUMS.txt) with an Ed25519 private key from
// RELEASE_SIGNING_KEY and writes a base64-encoded 64-byte raw Ed25519 signature to the
// output path (e.g. dist/SHA256SUMS.txt.sig).
//
// Supported RELEASE_SIGNING_KEY formats:
//   - PKCS#8 PEM (-----BEGIN PRIVATE KEY-----...-----END PRIVATE KEY-----)
//   - Raw 32-byte Ed25519 seed (64 hex chars or base64)
//   - 64-byte Ed25519 keypair (128 hex chars or base64; first 32 bytes are the seed)
//   - Base64-encoded PKCS#8 DER private key (48 bytes)

import crypto from "node:crypto";
import fs from "node:fs";

const PKCS8_ED25519_PREFIX = Buffer.from(
  "302e020100300506032b657004220420",
  "hex"
);
const SPKI_ED25519_PREFIX = Buffer.from("302a300506032b6570032100", "hex");

function loadPrivateKey(rawInput) {
  const normalized = rawInput.replace(/\\n/g, "\n").trim();
  if (!normalized) {
    throw new Error("RELEASE_SIGNING_KEY is empty");
  }

  if (normalized.includes("-----BEGIN")) {
    const key = crypto.createPrivateKey({ key: normalized, format: "pem" });
    if (key.asymmetricKeyType !== "ed25519") {
      throw new Error(
        `Expected Ed25519 private key, got ${key.asymmetricKeyType}`
      );
    }
    return key;
  }

  const compact = normalized.replace(/\s+/g, "");
  let bytes;
  if (/^[0-9a-fA-F]+$/.test(compact) && (compact.length === 64 || compact.length === 128)) {
    bytes = Buffer.from(compact, "hex");
  } else {
    bytes = Buffer.from(compact, "base64");
  }

  let der;
  if (bytes.length === 32) {
    der = Buffer.concat([PKCS8_ED25519_PREFIX, bytes]);
  } else if (bytes.length === 64) {
    der = Buffer.concat([PKCS8_ED25519_PREFIX, bytes.subarray(0, 32)]);
  } else if (
    bytes.length === 48 &&
    bytes.subarray(0, PKCS8_ED25519_PREFIX.length).equals(PKCS8_ED25519_PREFIX)
  ) {
    der = bytes;
  } else {
    throw new Error(
      `Unsupported RELEASE_SIGNING_KEY format (${bytes.length} decoded bytes). Provide PKCS#8 PEM, 32-byte raw seed (hex/base64), or 48-byte PKCS#8 DER (base64).`
    );
  }

  const key = crypto.createPrivateKey({ key: der, format: "der", type: "pkcs8" });
  if (key.asymmetricKeyType !== "ed25519") {
    throw new Error(`Expected Ed25519 private key, got ${key.asymmetricKeyType}`);
  }
  return key;
}

function parseRawPublicKey(rawPubkey) {
  const trimmed = rawPubkey.replace(/\\n/g, "\n").trim();
  if (!trimmed || trimmed.toUpperCase() === "UNCONFIGURED") {
    return null;
  }

  const stripped = trimmed
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0 && !line.startsWith("-----"))
    .join("");

  if (/^[0-9a-fA-F]{64}$/.test(stripped)) {
    return Buffer.from(stripped, "hex");
  }

  const decoded = Buffer.from(stripped, "base64");
  if (decoded.length === 32) {
    return decoded;
  }
  if (
    decoded.length === 44 &&
    decoded.subarray(0, SPKI_ED25519_PREFIX.length).equals(SPKI_ED25519_PREFIX)
  ) {
    return decoded.subarray(12);
  }

  throw new Error(
    `Invalid AELION_RELEASE_PUBKEY format (${decoded.length} decoded bytes)`
  );
}

function main() {
  const [inputPath, outputPath] = process.argv.slice(2);
  if (!inputPath || !outputPath) {
    console.error("Usage: node scripts/sign-release.mjs <input-file> <output-sig-file>");
    process.exit(1);
  }

  const rawKey = process.env.RELEASE_SIGNING_KEY || "";
  if (!rawKey.trim()) {
    console.error("RELEASE_SIGNING_KEY environment variable is required.");
    process.exit(1);
  }

  const privateKey = loadPrivateKey(rawKey);
  const publicKey = crypto.createPublicKey(privateKey);
  const spkiDer = publicKey.export({ type: "spki", format: "der" });
  const rawPubkey = spkiDer.subarray(-32);

  const expectedPubkey = parseRawPublicKey(process.env.AELION_RELEASE_PUBKEY || "");
  if (expectedPubkey && !expectedPubkey.equals(rawPubkey)) {
    throw new Error(
      "RELEASE_SIGNING_KEY does not match configured AELION_RELEASE_PUBKEY! Aborting release signing."
    );
  }

  const payload = fs.readFileSync(inputPath);
  const signature = crypto.sign(null, payload, privateKey);
  if (signature.length !== 64) {
    throw new Error(`Unexpected Ed25519 signature length: ${signature.length}`);
  }
  if (!crypto.verify(null, payload, publicKey, signature)) {
    throw new Error("Self-verification of generated Ed25519 signature failed");
  }

  fs.writeFileSync(outputPath, `${signature.toString("base64")}\n`, "utf8");
  console.log(
    `Signed ${inputPath} -> ${outputPath} (Ed25519 pubkey: ${rawPubkey.toString("base64")})`
  );
}

main();
