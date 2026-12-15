// Maps per-binary test counts from a `cargo test --workspace` log.
// Usage: node coverage-map.mjs <gate-log-path>
// Windows PowerShell 5.1 `> file` writes UTF-16LE, so read the raw bytes and
// decode by BOM (Select-String auto-detects; readFileSync("utf8") does not).
import { readFileSync } from "node:fs";

const path = process.argv[2];
const buf = readFileSync(path);
// UTF-16LE signature: a BOM, or a high density of 0x00 bytes (ASCII text has
// ~none; UTF-16LE ASCII has ~half).
const hasBom =
    buf.length >= 2 &&
    ((buf[0] === 0xff && buf[1] === 0xfe) || (buf[0] === 0xfe && buf[1] === 0xff));
let nullCount = 0;
const sample = buf.length > 4096 ? 4096 : buf.length;
for (let i = 0; i < sample; i++) if (buf[i] === 0) nullCount++;
const isUtf16 = hasBom || nullCount / sample > 0.3;
const text = isUtf16
    ? buf.toString("utf16le").replace(/^\uFEFF/, "")
    : buf.toString("utf8");
const lines = text.split(/\r?\n/);

// The "Running <target> (target-gnu\debug\build|deps\<crate>..." line names the
// binary; the path is truncated by console wrapping, so we read the crate from
// the visible prefix and the target from the path before the parenthesis.
const targetRe = /Running (unittests .+|tests\\[^ ]+) \(/;
const crateRe = /target-gnu\\debug\\(?:build\\|deps\\)([^/)\s]+)/;
const resRe = /^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed/;

let cur = "";
const map = {};
for (const l of lines) {
    const tm = l.match(targetRe);
    const cm = l.match(crateRe);
    if (tm && cm) {
        // "unittests src\lib.rs" -> "lib"; "tests\advanced_ops.rs" -> "advanced_ops"
        const target = tm[1].split(/\\|\s/).pop().replace(/\.rs$/, "");
        cur = `${cm[1]}::${target}`;
    }
    const pm = l.match(resRe);
    if (pm) {
        map[cur] = map[cur] || { p: 0, f: 0 };
        map[cur].p += Number(pm[2]);
        map[cur].f += Number(pm[3]);
    }
}

const rows = Object.entries(map).map(([k, v]) => ({
    k,
    tests: v.p + v.f,
    failed: v.f,
}));
rows.sort((a, b) => a.tests - b.tests);

console.log("total binaries:", rows.length);
console.log("--- 25 thinnest (fewest tests) ---");
rows.slice(0, 25).forEach((r) => console.log(String(r.tests).padStart(6), r.k));
console.log("--- any with failures ---");
const failed = rows.filter((r) => r.failed > 0);
if (failed.length === 0) console.log("none");
failed.forEach((r) => console.log("FAILED", r.tests, r.k));
console.log("--- totals ---");
console.log(
    "passed:",
    rows.reduce((a, r) => a + (map[r.k]?.p || 0), 0),
    " failed:",
    rows.reduce((a, r) => a + r.failed, 0)
);
