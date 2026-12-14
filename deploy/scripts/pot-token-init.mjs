#!/usr/bin/env node
/**
 * PO Token sidecar for Discord Bot's Lavalink node.
 *
 * Two modes, run from the `brainicism/bgutil-ytdlp-pot-provider` image (it
 * already ships Node >= 22 and a built-in `fetch`, so no extra image, no
 * apk install, and no shell tooling is required):
 *
 *   --write-config   Mint one token pair and write a Lavalink config that
 *                    includes `plugins.youtube.pot`. Runs once before the
 *                    node starts. Always exits 0 so a failed mint degrades
 *                    to "no token" instead of blocking the stack.
 *
 *   --watch          Mint periodically and hot-swap the pair into the running
 *                    node through the plugin's documented `POST /youtube`
 *                    route. youtube-source 1.18.2 reads `pot` once at startup,
 *                    so without this a config-only token would silently expire
 *                    six hours in.
 *
 * The sidecar deliberately does NOT reorder the `clients:` list. Order is
 * owned by `deploy/lavalink/application.yml`, tuned from measurements on
 * the deployment IP; see CHANGELOG.
 */
import { readFile, writeFile, rename } from "node:fs/promises";

const argv = new Set(process.argv.slice(2));
const MODE = argv.has("--watch") ? "watch" : "write-config";

const POT_URL = process.env.POT_URL || "http://yt-potoken:4416";
const SEED_CONFIG = process.env.SEED_CONFIG || "/seed/application.yml";
const OUT_CONFIG = process.env.OUT_CONFIG || "/out/application.yml";
const LAVALINK_URL = process.env.LAVALINK_URL || "http://lavalink:2333";
const LAVALINK_PASSWORD = process.env.LAVALINK_PASSWORD || "";
// The minted token is bound to the visitorData it was minted with, so the pair
// is always minted and refreshed together.
const INTERVAL_MS = Number(process.env.POT_REFRESH_INTERVAL || 1800) * 1000;
const MINT_TIMEOUT_MS = Number(process.env.POT_MINT_TIMEOUT || 120) * 1000;

const log = (...a) => console.log(`[pot-init]`, ...a);

/** Mint one { poToken, visitorData } pair. Returns null on any failure. */
async function mint() {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), MINT_TIMEOUT_MS);
  try {
    // An empty body makes the provider mint a fresh visitorData (content
    // binding) itself, using this container's own egress IP -- the same egress
    // IP as the Lavalink container -- so the token is bound to the host that
    // will use it.
    const res = await fetch(`${POT_URL}/get_pot`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({}),
      signal: ctl.signal,
    });
    if (!res.ok) {
      log(`provider returned HTTP ${res.status}`);
      return null;
    }
    const data = await res.json();
    const token = data?.poToken;
    const visitorData = data?.contentBinding;
    if (typeof token !== "string" || token.length === 0) {
      log("provider returned no poToken");
      return null;
    }
    if (typeof visitorData !== "string" || visitorData.length === 0) {
      log("provider returned no visitorData");
      return null;
    }
    log(`minted poToken (${token.length} chars) + visitorData (${visitorData.length} chars)`);
    return { token, visitorData, expiresAt: data?.expiresAt ?? null };
  } catch (e) {
    log(`mint failed: ${e?.name === "AbortError" ? "timeout" : e?.message}`);
    return null;
  } finally {
    clearTimeout(timer);
  }
}

/** YAML double-quoted scalar. poTokens/visitorData are base64url plus '=/%',
 *  none of which has meaning inside a double-quoted scalar, but escape
 *  backslash and quote anyway so the output is always well-formed. */
const q = (s) => `"${String(s).replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;

/** Insert `pot:` above `remoteCipher:`, keeping that key's own documentation
 *  comment attached to the key rather than orphaned above `pot`. */
function addPotBlock(text, token, visitorData) {
  // Match the seed's own newline style so a CRLF checkout can never end up with
  // a half-LF file.
  const eol = text.includes("\r\n") ? "\r\n" : "\n";

  const anchor = `${eol}    remoteCipher:`;
  const at = text.indexOf(anchor);
  if (at === -1) throw new Error("no `remoteCipher:` anchor found");

  // Walk back over the contiguous comment block documenting remoteCipher so the
  // new key lands above the comment, not between it and its key.
  let insert = at;
  for (;;) {
    const prevEnd = text.lastIndexOf(eol, insert - 1);
    if (prevEnd === -1) break;
    const line = text.slice(prevEnd + eol.length, insert);
    if (!/^\s*#/.test(line)) break;
    insert = prevEnd;
  }

  // `insert` sits on the newline that ends the previous line; keeping it on the
  // left and inserting whole lines on the right means removing the pot block
  // reproduces the seed byte for byte, with no stray blank line.
  const block =
    `    pot:${eol}` +
    `      token: ${q(token)}${eol}` +
    `      visitorData: ${q(visitorData)}${eol}`;
  return text.slice(0, insert + eol.length) + block + text.slice(insert + eol.length);
}

/** Structural check: exactly one pot block and no `pot` left over elsewhere. */
function verify(text) {
  const pots = text.match(/^ {4}pot:$/gm) ?? [];
  if (pots.length !== 1) throw new Error(`expected 1 pot block, saw ${pots.length}`);
  if (!/\n {6}token: "/.test(text)) throw new Error("pot.token missing");
  if (!/\n {6}visitorData: "/.test(text)) throw new Error("pot.visitorData missing");
}

async function writeConfig(pair) {
  const seed = await readFile(SEED_CONFIG, "utf8");
  let out;
  if (pair) {
    out = addPotBlock(seed, pair.token, pair.visitorData);
    verify(out);
    log("rendered config with pot block (client order left as shipped)");
  } else {
    // Graceful fallback: hand the node its shipped config, byte for byte.
    out = seed;
    log("rendered the shipped config unchanged (no token)");
  }
  // Written world-readable so Lavalink (uid 322) can read it through its own
  // read-only mount. write-then-rename guarantees a partially written file is
  // never mounted, even if this container is killed mid-write.
  const tmp = `${OUT_CONFIG}.tmp`;
  await writeFile(tmp, out, { mode: 0o644 });
  await rename(tmp, OUT_CONFIG);
}

/** Hot-swap the pair into the running node (documented `POST /youtube`). */
async function push(pair) {
  const res = await fetch(`${LAVALINK_URL}/youtube`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: LAVALINK_PASSWORD,
    },
    body: JSON.stringify({ poToken: pair.token, visitorData: pair.visitorData }),
  });
  log(`POST ${LAVALINK_URL}/youtube -> ${res.status}`);
  return res.status === 204;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function main() {
  if (MODE === "write-config") {
    // Retry a few times: the healthcheck can pass before a cold mint has
    // finished fetching its BotGuard challenge.
    for (let attempt = 1; attempt <= 3; attempt++) {
      const pair = await mint();
      if (pair) {
        await writeConfig(pair);
        return;
      }
      if (attempt < 3) await sleep(5000);
    }
    await writeConfig(null);
    return;
  }

  // watch: the node is already up; keep its token fresh forever.
  for (;;) {
    const pair = await mint();
    if (pair) {
      try {
        await push(pair);
      } catch (e) {
        log(`refresh push failed: ${e?.message}`);
      }
    }
    await sleep(INTERVAL_MS);
  }
}

main().catch(async (e) => {
  log(`fatal: ${e?.message}`);
  if (MODE === "write-config") {
    // Never block the stack: fall back to the shipped config and exit 0.
    try {
      await writeConfig(null);
    } catch (e2) {
      // Loud on purpose. The stack still starts, but Lavalink's mount will
      // point at an empty directory and it will fail to boot, so this must not
      // look like success.
      log(
        `ERROR: could not render any config (${e2?.message}); ` +
          `Lavalink has no application.yml and will not start.`,
      );
      process.exitCode = 1;
    }
  }
});
