#!/usr/bin/env node
/**
 * Generate a larger synthetic QA corpus for the memory evaluation harness.
 *
 * The committed `benchmark/<corpus>/sample.json` fixtures have three samples
 * each: enough to exercise the harness, too few for the aggregate number to
 * mean anything. This script grows the *shape* of the corpora — same adapter
 * formats, same metrics — into a corpus large enough that results are
 * statistically interesting.
 *
 * It is a **synthetic** corpus, labelled as such in every report: the
 * questions are templated over fact families, not transcribed from a
 * published dataset. A number measured on it measures this build's retrieval
 * over *this* corpus; it never claims a published-benchmark result.
 *
 * Deterministic by construction: mulberry32 seeded PRNG, fixed default seed,
 * so the same invocation produces identical bytes (checkable via the eval
 * report's dataset digest).
 *
 * Usage:
 *   node generate.mjs --format locomo --samples 40 --out synthetic-locomo.json
 */

import { writeFileSync } from "node:fs";
import path from "node:path";

// ---------------------------------------------------------------- PRNG ----
function mulberry32(seed) {
    let a = seed >>> 0;
    return function () {
        a |= 0;
        a = (a + 0x6d2b79f5) | 0;
        let t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

function makeRng(seed) {
    const next = mulberry32(seed);
    return {
        pick: (arr) => arr[Math.floor(next() * arr.length)],
    };
}

// ------------------------------------------------------- fact families ----
// Each family is { question, answer, reply } templates over the same context
// dict, so question and gold answer stay consistent by construction. The
// `reply` is what the assistant says in the haystack: a natural sentence
// carrying the answer *and* the question's content words. An earlier
// revision replied "The answer is X." — with a lexical-only retriever the
// evidence turn then shared no content tokens with the question, and hits
// came only from accidental stopword overlap ("the", "is"). The reply
// templates make retrieval a test of the fact, not of stopword luck.
const FAMILIES = [
    {
        question: "Which city did {name} move to in {month}?",
        answer: "{city}",
        reply: "{name} moved to {city} in {month}.",
    },
    {
        question: "What is {name}'s dog called?",
        answer: "{pet}",
        reply: "{name}'s dog is called {pet}.",
    },
    {
        question: "Which database did {name}'s team migrate to?",
        answer: "{db}",
        reply: "{name}'s team migrated to {db}.",
    },
    {
        question: "What port does the {env} environment run on?",
        answer: "{port}",
        reply: "The {env} environment runs on port {port}.",
    },
    {
        question: "Which key rotates on {weekday}?",
        answer: "{key}",
        reply: "{key} rotates on {weekday}.",
    },
    {
        question: "What was {name}'s first car?",
        answer: "{car}",
        reply: "{name}'s first car was {car}.",
    },
    {
        question: "Which cloud region hosts the {service}?",
        answer: "{region}",
        reply: "The {service} service is hosted in {region}.",
    },
    {
        question: "What does {name} use for CI?",
        answer: "{ci}",
        reply: "{name} uses {ci} for CI.",
    },
    {
        question: "Which library parses the {format} files?",
        answer: "{lib}",
        reply: "We use {lib} to parse the {format} files.",
    },
    {
        question: "What timezone is the {team} team in?",
        answer: "{tz}",
        reply: "The {team} team is in the {tz} timezone.",
    },
];

const NAMES = ["Ana", "Bo", "Chen", "Dana", "Eli", "Farid", "Greta", "Hugo"];
const CITIES = ["Lisbon", "Oslo", "Cairo", "Lima", "Hanoi", "Tallinn", "Quito", "Perth"];
const MONTHS = ["January", "March", "July", "September", "November"];
const PETS = ["Juno", "Mochi", "Pepper", "Biscuit", "Waffles", "Noodle", "Pickles", "Tempo"];
const DBS = ["sqlite", "postgres", "duckdb", "mysql", "mongodb", "cassandra", "dynamo", "cockroach"];
const PORTS = ["8081", "9000", "5432", "3000", "7070", "8443", "9090", "6379"];
const KEYS = ["the deploy key", "the signing key", "the TLS key", "the API key", "the SSH key"];
const WEEKDAYS = ["Monday", "Friday", "Sunday", "Tuesday", "Thursday"];
const CARS = ["a 1998 Volvo", "a blue Fiat", "an old Suzuki", "a silver Skoda", "a red Dacia"];
const REGIONS = ["eu-west-1", "us-east-2", "ap-southeast-1", "sa-east-1", "eu-central-1"];
const SERVICES = ["batch", "streaming", "search", "ingest", "export"];
const CIS = ["GitHub Actions", "Jenkins", "GitLab CI", "Buildkite", "CircleCI"];
const FORMATS = ["Parquet", "Avro", "ORC", "CSV", "JSON Lines"];
const LIBS = ["arrow-rs", "polars", "datafusion", "vrl", "tonic"];
const TZS = ["CET", "JST", "EST", "AEST", "UTC+5:30"];
const TEAMS = ["platform", "data", "sre", "growth", "security"];
const ENVS = ["staging", "canary", "preprod", "shadow", "sandbox"];

function fill(template, ctx) {
    return template.replace(/\{(\w+)\}/g, (_, key) => String(ctx[key]));
}

function makeContext(rng) {
    return {
        name: rng.pick(NAMES),
        city: rng.pick(CITIES),
        month: rng.pick(MONTHS),
        pet: rng.pick(PETS),
        db: rng.pick(DBS),
        port: rng.pick(PORTS),
        env: rng.pick(ENVS),
        key: rng.pick(KEYS),
        weekday: rng.pick(WEEKDAYS),
        car: rng.pick(CARS),
        region: rng.pick(REGIONS),
        service: rng.pick(SERVICES),
        ci: rng.pick(CIS),
        format: rng.pick(FORMATS),
        lib: rng.pick(LIBS),
        tz: rng.pick(TZS),
        team: rng.pick(TEAMS),
    };
}

// ------------------------------------------------------------ locomo -----
// The haystack must NOT contain the question verbatim: in real deployment
// (and in the published LongMemEval shape) the question is asked at recall
// time, not stored in memory. An earlier revision stored the question as a
// turn; the lexical retriever then ranked that near-duplicate at rank 1 and
// the evidence turn at rank 2, capping MRR at 0.5 by construction. The
// haystack now holds only the fact-bearing statement, as in real corpora.
function makeLocomo(rng, index) {
    const family = FAMILIES[index % FAMILIES.length];
    const ctx = makeContext(rng);
    const question = fill(family.question, ctx);
    const answer = fill(family.answer, ctx);
    const reply = fill(family.reply, ctx);
    return {
        sample_id: `synthetic-locomo-${String(index).padStart(3, "0")}`,
        conversation: [
            {
                session: "session-1",
                turns: [
                    { speaker: "User", text: reply },
                    { speaker: "Assistant", text: "Noted, thanks for telling me." },
                ],
            },
        ],
        qa: [
            {
                question,
                answer,
                evidence: [0],
                category: "single-hop",
            },
        ],
    };
}

// -------------------------------------------------------- longmemeval ----
function makeLongmemeval(rng, index) {
    const family = FAMILIES[index % FAMILIES.length];
    const ctx = makeContext(rng);
    const question = fill(family.question, ctx);
    const answer = fill(family.answer, ctx);
    const reply = fill(family.reply, ctx);
    return {
        question_id: `synthetic-lme-${String(index).padStart(3, "0")}`,
        question,
        answer,
        question_type: "single-session-user",
        // The fact is stated by the user during the session (as in the published
        // LongMemEval shape); the question itself is never stored (see note above).
        haystack_sessions: [
            [
                { role: "user", content: reply },
                { role: "assistant", content: "Noted, thanks for telling me." },
            ],
            [
                { role: "user", content: "Unrelated: the weather is nice today." },
                { role: "assistant", content: "Indeed." },
            ],
            [
                { role: "user", content: "Unrelated: remember the meeting at noon." },
                { role: "assistant", content: "Noted." },
            ],
        ],
    };
}

// ---------------------------------------------------------------- main ----
function parseArgs(argv) {
    const args = {};
    for (let i = 0; i < argv.length; i += 1) {
        if (argv[i].startsWith("--")) {
            const key = argv[i].slice(2);
            const value = argv[i + 1];
            if (value === undefined || value.startsWith("--")) {
                args[key] = true;
            } else {
                args[key] = value;
                i += 1;
            }
        }
    }
    return args;
}

const args = parseArgs(process.argv.slice(2));
const format = args.format;
const samples = Number(args.samples ?? 40);
const seed = Number(args.seed ?? 20261215);
const out = args.out;

if (!["locomo", "longmemeval"].includes(format) || !out || !Number.isInteger(samples) || samples < 1) {
    console.error("usage: node generate.mjs --format locomo|longmemeval --samples N --out <path> [--seed N]");
    process.exit(2);
}

const rng = makeRng(seed);
const maker = format === "locomo" ? makeLocomo : makeLongmemeval;
const records = [];
for (let i = 0; i < samples; i += 1) {
    records.push(maker(rng, i));
}

const target = path.resolve(out);
writeFileSync(target, JSON.stringify(records, null, 2) + "\n", "utf8");
console.log(`wrote ${records.length} ${format} samples to ${target}`);