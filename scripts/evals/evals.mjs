#!/usr/bin/env node
// Runs the skill-induction plugin's eval suite and records the run in its cases.csv and README.
//
//   pnpm exec evals [run] [flags]   build the analyzer, run every case with and without the plugin,
//                                   then record the results (the default command)
//   pnpm exec evals summary [file]  record a results file in cases.csv and rebuild the README table
//   pnpm exec evals check           fail when cases.csv, the case directories, or the README table
//                                   disagree
//
// run flags: --case <glob>, --runs <n>, --ablation <with-without|none>, --model <m>,
// --judge-model <m>, --concurrency <n>, --max-cost-usd <usd>. Sonnet is the agent and Opus the judge.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const PLUGIN = join(ROOT, "plugins/skill-induction");
const SUITE = join(PLUGIN, "evals");
const CASES = join(SUITE, "skill-induction");
const CSV = join(SUITE, "cases.csv");
const README = join(SUITE, "README.md");
const LATEST = join(SUITE, "results/latest.json");
const TARGETS = { critical: 80, high: 70, medium: 60, low: 50 };
const WEIGHTS = { critical: 4, high: 3, medium: 2, low: 1 };
const COLUMNS = [
  "case", "priority", "weight", "target", "attempts_planned", "checks",
  "agent_model", "judge_model", "harness_version",
  "with_run_at", "with_commit", "with_passed", "with_attempts", "with_low", "with_high",
  "without_run_at", "without_commit", "without_passed", "without_attempts", "without_low", "without_high",
  "loaded", "loaded_passed", "verdict", "ceiling", "cost_total", "cost_agent", "cost_judge",
];
const BEGIN = "<!-- evals:table:begin -->";
const END = "<!-- evals:table:end -->";

function fail(message) {
  console.error(message);
  process.exit(2);
}

function caseNames() {
  return readdirSync(CASES, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && existsSync(join(CASES, entry.name, "prompt.md")))
    .map((entry) => entry.name)
    .sort();
}

function frontmatter(name) {
  const text = readFileSync(join(CASES, name, "prompt.md"), "utf8");
  const head = /^---\n([\s\S]*?)\n---/.exec(text)?.[1] ?? "";
  const description = /^description:\s*(.+)$/m.exec(head)?.[1]?.trim() ?? "";
  const tags = /^tags:\s*\[(.*)\]$/m.exec(head)?.[1]?.split(",").map((tag) => tag.trim()) ?? [];
  const priority = tags.find((tag) => tag.startsWith("priority-"))?.slice(9) ?? "medium";
  if (!(priority in TARGETS)) fail(`${name}: unknown priority ${priority}`);
  return { description, priority };
}

// CSV with quoted fields; the only multi-word column is `checks`.
function parseCsv(text) {
  const rows = [];
  for (const line of text.split("\n").filter(Boolean)) {
    const fields = [];
    let field = "";
    let quoted = false;
    for (let i = 0; i < line.length; i++) {
      const char = line[i];
      if (quoted && char === '"' && line[i + 1] === '"') {
        field += '"';
        i++;
      } else if (char === '"') {
        quoted = !quoted;
      } else if (char === "," && !quoted) {
        fields.push(field);
        field = "";
      } else {
        field += char;
      }
    }
    fields.push(field);
    rows.push(fields);
  }
  const [header, ...body] = rows;
  if (header?.join(",") !== COLUMNS.join(",")) fail(`${relative(ROOT, CSV)}: unexpected header`);
  return new Map(body.map((fields) => [fields[0], Object.fromEntries(COLUMNS.map((c, i) => [c, fields[i] ?? ""]))]));
}

function readRows() {
  return existsSync(CSV) ? parseCsv(readFileSync(CSV, "utf8")) : new Map();
}

function writeRows(rows) {
  const quote = (value) => (/[",\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value);
  const lines = [COLUMNS.join(",")];
  for (const name of [...rows.keys()].sort()) lines.push(COLUMNS.map((c) => quote(rows.get(name)[c] ?? "")).join(","));
  writeFileSync(CSV, `${lines.join("\n")}\n`);
}

// Wilson score interval, in percent.
function wilson(passed, attempts) {
  if (!attempts) return ["", ""];
  const z = 1.959964;
  const p = passed / attempts;
  const denominator = 1 + (z * z) / attempts;
  const centre = p + (z * z) / (2 * attempts);
  const margin = z * Math.sqrt((p * (1 - p)) / attempts + (z * z) / (4 * attempts * attempts));
  return [Math.round((100 * (centre - margin)) / denominator), Math.round((100 * (centre + margin)) / denominator)];
}

function metadata(name, row = {}) {
  const { description, priority } = frontmatter(name);
  return {
    ...Object.fromEntries(COLUMNS.map((c) => [c, ""])),
    ...row,
    case: name,
    priority,
    weight: String(WEIGHTS[priority]),
    target: String(TARGETS[priority]),
    checks: description,
  };
}

// Indicators show that the plugin was used; they do not decide an attempt. Each is `arm: with-only`.
const INDICATORS = new Set(["skill-fired", "analyzer-on-logs", "usage-on-logs"]);
const isSkillFired = (grader) => grader.name === "skill-fired";
const loaded = (run) => run.graders.some((g) => isSkillFired(g) && g.passed);
// An attempt passes when every grader but the indicators passed, so both arms are graded alike.
const passed = (run) => {
  const scored = run.graders.filter((g) => !INDICATORS.has(g.name));
  return !run.error && scored.length > 0 && scored.every((g) => g.passed);
};

function summary(path = LATEST) {
  if (!existsSync(path)) fail(`No results file at ${relative(ROOT, path)}: run \`pnpm exec evals\` first.`);
  const data = JSON.parse(readFileSync(path, "utf8"));
  // `run` records the revision it ran beside the results; a file without one is not attributed.
  const stamp = `${path}.commit`;
  const commit = existsSync(stamp) ? readFileSync(stamp, "utf8").trim() : "unknown";
  const rows = readRows();
  for (const result of data.cases) {
    const name = basename(result.dir ?? result.name);
    const row = metadata(name, rows.get(name));
    const withRuns = result.arms.with ?? [];
    const withoutRuns = result.arms.without ?? [];
    const fired = withRuns.filter(loaded);
    const all = [...withRuns, ...withoutRuns];
    const total = all.reduce((sum, run) => sum + (run.costUsd ?? 0), 0);
    const judge = all.reduce((sum, run) => sum + (run.judgeCostUsd ?? 0), 0);
    const withPassed = withRuns.filter(passed).length;
    const need = Math.ceil((Number(row.target) * withRuns.length) / 100);
    Object.assign(row, {
      attempts_planned: String(result.runsPerCase ?? withRuns.length),
      with_run_at: data.startedAt,
      with_commit: commit,
      agent_model: data.suite?.modelOverride ?? "",
      judge_model: data.suite?.judgeModel ?? "",
      harness_version: data.claudeVersion ?? "",
      with_passed: String(withPassed),
      with_attempts: String(withRuns.length),
      loaded: String(fired.length),
      // With no loaded attempt, passed-when-loaded is not measured, not 0.
      loaded_passed: fired.length ? String(fired.filter(passed).length) : "",
      verdict: withPassed >= need ? "met" : "missed",
      cost_total: total.toFixed(4),
      cost_agent: (total - judge).toFixed(4),
      cost_judge: judge.toFixed(4),
    });
    [row.with_low, row.with_high] = wilson(withPassed, withRuns.length).map(String);
    if (withoutRuns.length) {
      const withoutPassed = withoutRuns.filter(passed).length;
      row.without_run_at = data.startedAt;
      row.without_commit = commit;
      row.without_passed = String(withoutPassed);
      row.without_attempts = String(withoutRuns.length);
      [row.without_low, row.without_high] = wilson(withoutPassed, withoutRuns.length).map(String);
      row.ceiling = withoutPassed === withoutRuns.length ? "yes" : "no";
    }
    rows.set(name, row);
    for (const [arm, runs] of Object.entries(result.arms)) {
      runs.forEach((run, index) => {
        const failed = run.graders.filter((g) => !g.passed).map((g) => g.name);
        if (failed.length || run.error) {
          console.log(`${arm.toUpperCase()} ${name} attempt ${index + 1}: failed ${failed.join(", ") || "-"} ${run.error ?? ""}`);
          if (run.tracePath) console.log(`  ${run.tracePath}`);
        }
      });
    }
  }
  writeRows(rows);
  writeReadme(rows);
  console.log(`Recorded ${data.cases.length} cases from ${relative(ROOT, path)}; cost $${(data.costUsd ?? 0).toFixed(2)}.`);
}

function count(passedText, attemptsText, low, high) {
  if (!attemptsText) return "not run";
  const p = Number(passedText);
  const n = Number(attemptsText);
  return `${p} of ${n} (${Math.round((100 * p) / n)}% [${low}-${high}])`;
}

// A run is its start time and commit. Arms that share both read as one run; arms with different
// or unknown start times are named, so a rerun that skipped the without-plugin arm cannot pass its
// older counts off as the same run.
const runLabel = (at, commit) =>
  `${/^\d{4}-\d\d-\d\dT\d\d:\d\d/.test(at) ? `${at.slice(0, 10)} ${at.slice(11, 16)} UTC` : at} ${commit}`;

function runCell(r) {
  const withRun = r.with_run_at ? runLabel(r.with_run_at, r.with_commit) : "";
  const withoutRun = r.without_run_at ? runLabel(r.without_run_at, r.without_commit) : "";
  if (!withRun && !withoutRun) return "-";
  if (!withoutRun) return withRun;
  if (!withRun) return withoutRun;
  if (r.with_run_at !== "unknown" && r.with_run_at === r.without_run_at && r.with_commit === r.without_commit) return withRun;
  return `with ${withRun}; without ${withoutRun} (different runs)`;
}

function table(rows) {
  const lines = [
    "| Case | Priority | With plugin | Without plugin | Loaded | Verdict | Run |",
    "| --- | --- | --- | --- | --- | --- | --- |",
  ];
  for (const name of [...rows.keys()].sort()) {
    const r = rows.get(name);
    const ceiling = r.ceiling === "yes" ? " (ceiling)" : "";
    lines.push(
      `| \`${name}\` | ${r.priority} | ${count(r.with_passed, r.with_attempts, r.with_low, r.with_high)} | ` +
        `${count(r.without_passed, r.without_attempts, r.without_low, r.without_high)}${ceiling} | ` +
        `${r.with_attempts ? `${r.loaded} of ${r.with_attempts}` : "-"} | ${r.verdict || "-"} | ${runCell(r)} |`,
    );
  }
  return lines.join("\n");
}

function writeReadme(rows) {
  const text = readFileSync(README, "utf8");
  const start = text.indexOf(BEGIN);
  const end = text.indexOf(END);
  if (start < 0 || end < start) fail(`${relative(ROOT, README)} has no ${BEGIN} ... ${END} block`);
  writeFileSync(README, `${text.slice(0, start + BEGIN.length)}\n${table(rows)}\n${text.slice(end)}`);
}

function check() {
  const rows = readRows();
  const names = caseNames();
  const problems = [];
  for (const name of names) {
    if (!rows.has(name)) problems.push(`${name}: no row in cases.csv`);
    if (!existsSync(join(CASES, name, "graders/skill-fired.md"))) problems.push(`${name}: no graders/skill-fired.md`);
    if (!readdirSync(join(CASES, name, "graders"), { withFileTypes: true }).some(
      (entry) => entry.isFile() && entry.name.endsWith(".md") && !INDICATORS.has(basename(entry.name, ".md")),
    )) {
      problems.push(`${name}: no outcome grader`);
    }
    const row = rows.get(name);
    if (row) {
      const expected = metadata(name, row);
      for (const column of ["priority", "weight", "target", "checks"]) {
        if (row[column] !== expected[column]) problems.push(`${name}: cases.csv ${column} differs from prompt.md`);
      }
    }
  }
  for (const name of rows.keys()) if (!names.includes(name)) problems.push(`${name}: row has no case directory`);
  const text = readFileSync(README, "utf8");
  const block = text.slice(text.indexOf(BEGIN) + BEGIN.length, text.indexOf(END)).trim();
  if (block !== table(rows)) problems.push("README.md table is out of date: run `pnpm exec evals summary`");
  if (problems.length) fail(problems.join("\n"));
  console.log(`${names.length} cases, cases.csv and README.md agree.`);
}

// The commit the run measures, marked when the plugin or runner differs from it.
function revision() {
  const git = (...args) => spawnSync("git", ["-C", ROOT, ...args], { encoding: "utf8" }).stdout.trim();
  // The run records it writes (cases.csv, README.md, HISTORY.md) are outputs, not inputs.
  const records = ["cases.csv", "README.md", "HISTORY.md"].map(
    (file) => `:(exclude)${relative(ROOT, join(SUITE, file))}`,
  );
  const dirty = git("status", "--porcelain", "--", "plugins/skill-induction", "scripts/evals", ...records);
  return `${git("rev-parse", "--short", "HEAD")}${dirty ? "+uncommitted" : ""}`;
}

function run(args) {
  const flags = {
    model: "sonnet",
    "judge-model": "opus",
    concurrency: "4",
    ablation: "with-without",
  };
  const passthrough = [];
  for (let i = 0; i < args.length; i++) {
    const flag = args[i].replace(/^--/, "");
    if (!args[i].startsWith("--") || i + 1 >= args.length) fail(`Unexpected argument ${args[i]}`);
    if (["model", "judge-model", "concurrency", "ablation"].includes(flag)) flags[flag] = args[++i];
    else if (["case", "runs", "max-cost-usd", "tag"].includes(flag)) passthrough.push(args[i], args[++i]);
    else fail(`Unknown flag ${args[i]}`);
  }
  // Every case needs a row before the run so its metadata is checked.
  const rows = readRows();
  for (const name of caseNames()) rows.set(name, metadata(name, rows.get(name)));
  writeRows(rows);

  const build = spawnSync("cargo", ["build", "--release", "--locked", "--manifest-path", join(ROOT, "Cargo.toml")], { stdio: "inherit" });
  if (build.status !== 0) fail("cargo build failed");
  mkdirSync(dirname(LATEST), { recursive: true });
  // A run that fails to start must not leave an older results file to be recorded as this one.
  rmSync(LATEST, { force: true });
  writeFileSync(`${LATEST}.commit`, `${revision()}\n`);
  const env = { ...process.env, PATH: `${join(ROOT, "target/release")}:${process.env.PATH}` };
  const evalArgs = [
    "plugin", "eval", PLUGIN,
    "--trust-plugin", "--scaffold", "--no-publish", "--keep-temp",
    "--model", flags.model, "--judge-model", flags["judge-model"],
    "--concurrency", flags.concurrency, "--ablation", flags.ablation,
    "--allow-tools", "Bash",
    "--threshold", "0",
    "--json", LATEST,
    ...passthrough,
  ];
  console.log(`claude ${evalArgs.join(" ")}`);
  const result = spawnSync("claude", evalArgs, { stdio: "inherit", env });
  if (existsSync(LATEST)) summary(LATEST);
  process.exit(result.status ?? 1);
}

const [command = "run", ...rest] = process.argv.slice(2);
if (command === "run") run(rest);
else if (command === "summary") summary(rest[0] ? resolve(rest[0]) : LATEST);
else if (command === "check") check();
else if (command.startsWith("--")) run([command, ...rest]);
else fail(`Unknown command ${command}. Use run, summary, or check.`);
