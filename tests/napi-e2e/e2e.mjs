// Node E2E for the gateway-routed ukma-napi bridge.
//
// Steps:
//   1. Copy the built cdylib (target/debug/ukma_napi.dll) to ukma.node.
//   2. Create a fixture repo (one portable Rust source).
//   3. Boot a real ukma-server gateway over the fixture on an ephemeral port.
//   4. Wait for GET /api/v1/health to answer 200.
//   5. Seed a memory episode directly over the wire (memory:write).
//   6. Point the bridge at the gateway (UKMA_GATEWAY_URL) and require(ukma.node).
//   7. Exercise all seven verbs and assert their wire results.
//   8. Shut the server down and exit with a pass/fail code.
//
// Prerequisites (run first, cwd-independent):
//   cargo build -p ukma-server -p ukma-napi

import { spawn } from "node:child_process";
import net from "node:net";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "..", "..");
const serverExe = path.join(root, "target", "debug", "ukma-server.exe");
const napiDll = path.join(root, "target", "debug", "ukma_napi.dll");
const nodeFile = path.join(here, "ukma.node");

let failures = 0;
function check(label, cond, detail) {
  if (cond) {
    console.log(`  ok    ${label}`);
  } else {
    failures += 1;
    console.error(`  FAIL  ${label}${detail ? ` :: ${detail}` : ""}`);
  }
}

function freePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.listen(0, "127.0.0.1", () => {
      const port = srv.address().port;
      srv.close(() => resolve(port));
    });
    srv.on("error", reject);
  });
}

function waitForHealth(url, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  return new Promise((resolve, reject) => {
    (async () => {
      while (Date.now() < deadline) {
        try {
          const res = await fetch(url);
          if (res.status === 200) return resolve();
        } catch {
          /* not up yet */
        }
        await new Promise((r) => setTimeout(r, 200));
      }
      reject(new Error(`gateway did not become healthy within ${timeoutMs}ms`));
    })();
  });
}

function seedEpisode(baseUrl) {
  const envelope = {
    api_version: "1.2.0",
    operation: "memory.store_episode",
    context: {
      request_id: "e2e-seed",
      trace_id: "e2e-seed-trace",
      scope: {
        tenant_id: "napi",
        project_id: "napi",
        repo_id: "repo",
        workspace_id: null,
        agent_id: "napi-agent",
        session_id: "napi-session",
      },
      principal_id: "napi-principal",
      scopes: ["memory:read", "memory:write"],
      deadline_at: null,
      consistency: "eventual",
      required_generation: null,
      snapshot_id: null,
      idempotency_key: "e2e-seed-key-1",
      expected_etag: null,
      delegation_token: null,
    },
    input: {
      input: {
        session_id: "napi-session",
        agent_id: "napi-agent",
        agent_depth: 0,
        episode_type: "conversation_turn",
        summary: "The e2e build passed after pinning the grammar versions.",
        full_text_ref: null,
        key_facts: ["e2e build passed", "grammar pinned"],
        outcome: "success",
        source_refs: [],
        importance_score: 0.8,
        language: "en",
        evidence: [],
      },
    },
  };
  return fetch(`${baseUrl}/api/v1/memory/store_episode`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(envelope),
  }).then(async (res) => {
    const text = await res.text();
    if (res.status !== 200) throw new Error(`store_episode HTTP ${res.status}: ${text}`);
  });
}

// Resolve a verb by name, tolerating snake_case or camelCase exports.
function pick(mod, name) {
  const camel = name.replace(/_([a-z])/g, (_, c) => c.toUpperCase());
  for (const candidate of [name, camel]) {
    if (typeof mod[candidate] === "function") return mod[candidate].bind(mod);
  }
  throw new Error(`verb ${name} not found (exports: ${Object.keys(mod).join(", ")})`);
}

async function main() {
  console.log("[1] linking the cdylib");
  if (!fs.existsSync(napiDll)) throw new Error(`missing ${napiDll} (run: cargo build -p ukma-napi)`);
  fs.copyFileSync(napiDll, nodeFile);

  console.log("[2] creating the fixture repo");
  const fixture = fs.mkdtempSync(path.join(os.tmpdir(), "ukma-napi-e2e-"));
  const srcDir = path.join(fixture, "src");
  fs.mkdirSync(srcDir);
  const libRs = path.join(srcDir, "lib.rs");
  fs.writeFileSync(libRs, "pub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { alpha() + 2 }\n");

  console.log("[3] booting the gateway");
  const port = await freePort();
  const baseUrl = `http://127.0.0.1:${port}`;
  const server = spawn(
    serverExe,
    ["serve", "--addr", `127.0.0.1:${port}`, "--index-cwd", fixture],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  const serverLog = [];
  server.stdout.on("data", (d) => serverLog.push(d.toString()));
  server.stderr.on("data", (d) => serverLog.push(d.toString()));

  try {
    console.log("[4] waiting for health");
    await waitForHealth(`${baseUrl}/api/v1/health`, 60_000);

    console.log("[5] seeding a memory episode over the wire");
    await seedEpisode(baseUrl);

    console.log("[6] requiring the bridge");
    process.env.UKMA_GATEWAY_URL = baseUrl;
    const mod = require(nodeFile);
    const capabilities = pick(mod, "capabilities");
    const indexRepository = pick(mod, "index_repository");
    const searchSymbols = pick(mod, "search_symbols");
    const queryCallers = pick(mod, "query_callers");
    const queryCallees = pick(mod, "query_callees");
    const parseFile = pick(mod, "parse_file");
    const memorySearch = pick(mod, "memory_search");

    console.log("[7] exercising the seven verbs");

    const cap = JSON.parse(capabilities());
    check("capabilities.version", cap.version === "0.2.0", JSON.stringify(cap.version));
    check("capabilities.mode (gateway)", typeof cap.mode === "string" && cap.mode.includes("gateway"), cap.mode);
    check("capabilities.tools (7)", Array.isArray(cap.tools) && cap.tools.length === 7, String(cap.tools?.length));
    check("capabilities.languages (>=15)", Array.isArray(cap.languages) && cap.languages.length >= 15, String(cap.languages?.length));
    check("capabilities.gateway.spec_version", typeof cap.gateway?.spec_version === "string", JSON.stringify(cap.gateway));

    const idx = JSON.parse(await indexRepository(fixture));
    check("index_repository.status ok", idx.status === "ok", JSON.stringify(idx.error ?? idx));
    check("index_repository.stage ready", idx.stage === "ready", String(idx.stage));
    check("index_repository.files >= 1", (idx.files_indexed ?? 0) >= 1, String(idx.files_indexed));

    const search = JSON.parse(await searchSymbols("alpha", 10));
    const alpha = (search.results ?? []).find((s) => s.name === "alpha");
    check("search_symbols finds alpha", !!alpha, JSON.stringify(search.results?.map((s) => s.name)));

    const searchBeta = JSON.parse(await searchSymbols("beta", 10));
    const beta = (searchBeta.results ?? []).find((s) => s.name === "beta");
    check("search_symbols finds beta", !!beta, JSON.stringify(searchBeta.results?.map((s) => s.name)));

    // `beta` calls `alpha`: alpha has an incoming edge, beta an outgoing edge.
    const callers = JSON.parse(await queryCallers(alpha.id));
    check("query_callers(alpha) non-empty", Array.isArray(callers.results) && callers.results.length > 0, JSON.stringify(callers));

    const callees = JSON.parse(await queryCallees(beta.id));
    check("query_callees(beta) non-empty", Array.isArray(callees.results) && callees.results.length > 0, JSON.stringify(callees));

    const parsed = JSON.parse(await parseFile(libRs, "rust"));
    check("parse_file.language rust", parsed.language === "rust", String(parsed.language));
    check("parse_file has alpha", (parsed.symbols ?? []).some((s) => s.name === "alpha"), JSON.stringify((parsed.symbols ?? []).map((s) => s.name)));

    const mem = JSON.parse(await memorySearch("grammar", 10));
    const memJson = JSON.stringify(mem.results ?? []);
    check("memory_search finds seeded episode", (mem.results ?? []).length > 0 && memJson.includes("grammar"), memJson);
  } finally {
    console.log("[8] shutting the server down");
    server.kill();
    await new Promise((r) => setTimeout(r, 300));
  }

  if (failures > 0) {
    console.error(`\nE2E FAILED: ${failures} check(s) failed`);
    process.exit(1);
  }
  console.log("\nE2E PASSED: all seven verbs verified over the gateway");
}

main().catch((error) => {
  console.error("E2E error:", error);
  process.exit(1);
});
