#!/usr/bin/env node
/**
 * Cuts a release: version bump, lockfiles, tests, commit, tag, push, then waits
 * for the release workflow and checks the published assets.
 *
 *   npm run release 0.4.1                 # full run
 *   npm run release 0.4.1 -- --dry-run    # print the plan, change nothing
 *   npm run release 0.4.1 -- --no-push    # bump, verify, commit and tag locally
 *   npm run release 0.4.1 -- --e2e        # also run the Playwright suite first
 *   npm run release 0.4.1 -- --local-install   # afterwards build + reinstall locally
 *
 * The rules it enforces (learned the hard way, see AGENTS.md):
 *   - the version lives in three files and must match everywhere;
 *   - both lockfiles carry it, or `cargo test --locked` / `npm ci` fail in CI;
 *   - only version files may be in the release commit;
 *   - the release workflow runs on the tag, so the tag must not exist yet.
 */
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";

const root = path.resolve(import.meta.dirname, "..");
const RELEASE_WORKFLOW = "release.yml";
const POLL_MS = 15_000;
const WORKFLOW_TIMEOUT_MS = 25 * 60 * 1000;
const RELEASE_TIMEOUT_MS = 10 * 60 * 1000;

const VERSION_FILES = [
  "package.json",
  "package-lock.json",
  "src-tauri/Cargo.toml",
  "src-tauri/Cargo.lock",
  "src-tauri/tauri.conf.json",
  "CHANGELOG.md",
];

// ---------------------------------------------------------------- plumbing

const c = {
  dim: (s) => `\x1b[2m${s}\x1b[0m`,
  bold: (s) => `\x1b[1m${s}\x1b[0m`,
  green: (s) => `\x1b[32m${s}\x1b[0m`,
  red: (s) => `\x1b[31m${s}\x1b[0m`,
  amber: (s) => `\x1b[33m${s}\x1b[0m`,
};

function fail(message) {
  console.error(`\n${c.red("✗")} ${message}\n`);
  process.exit(1);
}

function step(message) {
  console.log(`\n${c.bold("▸")} ${message}`);
}

function quote(arg) {
  return /[\s"&|<>^]/.test(arg) ? `"${arg.replace(/"/g, '\\"')}"` : arg;
}

function run(command, args = [], options = {}) {
  const line = [command, ...args].map(quote).join(" ");
  if (options.dryRun) {
    console.log(c.dim(`   ${line}`));
    return { status: 0, stdout: "", stderr: "" };
  }
  console.log(c.dim(`   ${line}`));
  const result = spawnSync(line, {
    cwd: options.cwd ?? root,
    shell: true,
    stdio: options.capture ? "pipe" : options.silent ? "ignore" : "inherit",
    encoding: "utf8",
    // `cargo metadata` prints a megabyte of JSON; the 1 MB default truncates it
    // and spawnSync then reports ENOBUFS as a failure.
    maxBuffer: 64 * 1024 * 1024,
    env: process.env,
  });
  const status = result.status ?? 1;
  if (status !== 0 && !options.allowFail) {
    fail(`command failed (${status}): ${line}\n${result.stderr || result.stdout || ""}`);
  }
  return { status, stdout: result.stdout ?? "", stderr: result.stderr ?? "" };
}

function capture(command, args = [], options = {}) {
  return run(command, args, { ...options, capture: true }).stdout.trim();
}

// `gh` is not on PATH in git-bash on the dev machine; find the real binary.
let ghBinary = null;
function gh(args, options = {}) {
  if (!ghBinary) {
    const candidates = ["gh"];
    if (process.platform === "win32") {
      candidates.push(
        "C:\\Program Files\\GitHub CLI\\gh.exe",
        path.join(process.env.LOCALAPPDATA ?? "", "Programs", "GitHub CLI", "gh.exe"),
      );
    }
    for (const candidate of candidates) {
      const probe = spawnSync(`${quote(candidate)} --version`, {
        shell: true,
        stdio: "ignore",
      });
      if (probe.status === 0) {
        ghBinary = candidate;
        break;
      }
    }
    if (!ghBinary) fail("GitHub CLI (gh) not found; install it or put it on PATH.");
  }
  return run(ghBinary, args, options);
}

// ------------------------------------------------------------------ steps

function parseArgs(argv) {
  const flags = {
    dryRun: argv.includes("--dry-run"),
    noPush: argv.includes("--no-push"),
    skipTests: argv.includes("--skip-tests"),
    e2e: argv.includes("--e2e"),
    localInstall: argv.includes("--local-install"),
    help: argv.includes("--help") || argv.includes("-h"),
  };
  const version = argv.find((arg) => !arg.startsWith("-"));
  return { flags, version };
}

function usage() {
  console.log(`
${c.bold("npm run release <version>")} [flags]

  <version>       0.4.1 (v0.4.1 is accepted too); must be greater than the
                  version in package.json

  --dry-run        print every command, change nothing
  --no-push        do everything except push and wait (local rehearsal)
  --skip-tests     skip cargo test / UI build (not recommended)
  --e2e            run the Playwright suite before releasing
  --local-install  afterwards build the installer and reinstall it here
`);
}

function currentVersion() {
  const pkg = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8"));
  return pkg.version;
}

function numeric(version) {
  return version.split(".").map((part) => Number.parseInt(part, 10));
}

function isGreater(candidate, current) {
  const a = numeric(candidate);
  const b = numeric(current);
  for (let i = 0; i < 3; i += 1) {
    if (a[i] > b[i]) return true;
    if (a[i] < b[i]) return false;
  }
  return false;
}

function preflight(version, tag, flags) {
  step("Preflight");
  if (!/^\d+\.\d+\.\d+$/.test(version)) fail(`"${version}" is not a x.y.z version.`);
  const current = currentVersion();
  if (!isGreater(version, current)) fail(`${version} is not greater than the current ${current}.`);

  if (flags.dryRun) {
    console.log(c.dim(`   (dry run) would check: branch, clean tree, tag ${tag}, gh auth`));
    return;
  }

  const branch = capture("git", ["branch", "--show-current"]);
  if (branch !== "master") fail(`Releases are cut from master; you are on "${branch}".`);

  const dirty = capture("git", ["status", "--porcelain"]);
  if (dirty) {
    fail(
      `Working tree is not clean — commit or stash first:\n${dirty
        .split("\n")
        .slice(0, 10)
        .join("\n")}`,
    );
  }

  run("git", ["fetch", "origin", "--tags", "--quiet"]);
  const behind = capture("git", ["rev-list", "--count", "HEAD..origin/master"]);
  if (behind !== "0") fail(`master is ${behind} commit(s) behind origin/master; pull first.`);

  const remoteTag = capture("git", ["ls-remote", "--tags", "origin", tag]);
  if (remoteTag) fail(`Tag ${tag} already exists on origin.`);
  const localTag = capture("git", ["tag", "--list", tag]);
  if (localTag) fail(`Tag ${tag} already exists locally.`);

  gh(["auth", "status"]);
  console.log(`   ${current} → ${c.green(version)} on master, tree clean`);
}

/**
 * Reads the CHANGELOG section for a version, or writes one from the commit
 * subjects since the previous tag. The section is what the GitHub release
 * shows, so it is never a generic "Release x.y.z" body.
 */
function ensureNotes(version, flags) {
  step(`Patch notes for ${version}`);
  const file = path.join(root, "CHANGELOG.md");
  const before = existsSync(file) ? readFileSync(file, "utf8") : "# Changelog\n";
  const existing = section(before, version);
  if (existing) {
    console.log(c.dim(`   using the CHANGELOG.md section (${existing.split("\n").length} lines)`));
    return existing;
  }

  // Hand-written notes under `## [Unreleased]` become this version's section:
  // promote the heading instead of regenerating from commit subjects.
  const pending = unreleased(before);
  if (pending) {
    const date = new Date().toISOString().slice(0, 10);
    const promoted = before.replace(
      "## [Unreleased]",
      `## [Unreleased]\n\n## [${version}] - ${date}`,
    );
    if (flags.dryRun) {
      console.log(c.dim(`   (dry run) would promote the Unreleased section`));
      return section(promoted, version) ?? pending;
    }
    writeFileSync(file, promoted);
    console.log(c.dim(`   promoted the Unreleased section to ${version}`));
    return section(promoted, version) ?? pending;
  }

  const previous = capture("git", ["describe", "--tags", "--abbrev=0", "--match", "v*"]).trim();
  const range = previous ? `${previous}..HEAD` : "HEAD";
  const subjects = capture("git", ["log", "--no-merges", "--format=%s", range])
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !/^Release \d/.test(line) && !/^Merge /.test(line));
  if (!subjects.length) fail(`No commits since ${previous || "the start"} to turn into notes.`);
  const generated = [
    `## [${version}] - ${new Date().toISOString().slice(0, 10)}`,
    "",
    "### Changed",
    ...subjects.map((line) => `- ${line}`),
    "",
  ].join("\n");
  if (flags.dryRun) {
    console.log(c.dim("   (dry run) would add:"));
    console.log(generated.replace(/^/gm, "     "));
    return generated;
  }
  // Keep the newest-first order: the new section goes under `## [Unreleased]`.
  const anchor = before.indexOf("## [Unreleased]");
  const insertAt = anchor === -1 ? before.indexOf("\n## [") + 1 : before.indexOf("\n", before.indexOf("## [Unreleased]")) + 1;
  const next =
    insertAt > 0
      ? `${before.slice(0, insertAt)}\n${generated.trimEnd()}\n\n${before
          .slice(insertAt)
          .replace(/^(?:\r?\n)+/, "")}`
      : `${before.trimEnd()}\n\n${generated.trimEnd()}\n`;
  writeFileSync(file, next);
  console.log(c.dim(`   wrote a ${subjects.length}-item section from ${range}`));
  return generated;
}

/** The `## [version]` block, trimmed, or undefined. */
function section(changelog, version) {
  const start = changelog.indexOf(`## [${version}]`);
  if (start === -1) return undefined;
  const rest = changelog.slice(start);
  const next = rest.slice(3).search(/^## \[/m);
  return rest.slice(0, next === -1 ? rest.length : next + 3).trim();
}

/** The body under `## [Unreleased]`, or undefined when it is empty. */
function unreleased(changelog) {
  const heading = "## [Unreleased]";
  const start = changelog.indexOf(heading);
  if (start === -1) return undefined;
  const rest = changelog.slice(start + heading.length);
  const next = rest.search(/^## \[/m);
  const body = (next === -1 ? rest : rest.slice(0, next)).trim();
  return body.length ? body : undefined;
}

function bumpVersions(version, flags) {
  step(`Bumping the version to ${version} in ${VERSION_FILES.length - 1} files`);
  const edits = [
    ["package.json", /"version":\s*"[^"]+"/, `"version": "${version}"`],
    ["src-tauri/tauri.conf.json", /"version":\s*"[^"]+"/, `"version": "${version}"`],
    ["src-tauri/Cargo.toml", /^version\s*=\s*"[^"]+"/m, `version = "${version}"`],
  ];
  for (const [file, pattern, replacement] of edits) {
    const full = path.join(root, file);
    const before = readFileSync(full, "utf8");
    const after = before.replace(pattern, replacement);
    if (after === before) fail(`Could not find the version line in ${file}.`);
    if (!flags.dryRun) writeFileSync(full, after);
    console.log(c.dim(`   ${file}`));
  }
}

function updateLockfiles(flags) {
  step("Updating both lockfiles (CI runs cargo test --locked and npm ci)");
  run("cargo", ["metadata", "--manifest-path", "src-tauri/Cargo.toml", "--format-version", "1"], {
    dryRun: flags.dryRun,
    silent: true,
  });
  run("npm", ["install", "--package-lock-only", "--silent"], { dryRun: flags.dryRun });
}

function checkVersions(version, flags) {
  step("Checking that every file and lockfile agrees");
  if (flags.dryRun) {
    console.log(c.dim(`   (dry run) would require ${version} in ${VERSION_FILES.join(", ")}`));
    return;
  }
  const cargo = readFileSync(path.join(root, "src-tauri/Cargo.toml"), "utf8").match(
    /^version\s*=\s*"([^"]+)"/m,
  );
  const conf = JSON.parse(readFileSync(path.join(root, "src-tauri/tauri.conf.json"), "utf8")).version;
  const pkg = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version;
  const lock = readFileSync(path.join(root, "src-tauri/Cargo.lock"), "utf8");
  const npmLock = readFileSync(path.join(root, "package-lock.json"), "utf8");
  const found = {
    "package.json": pkg,
    "src-tauri/tauri.conf.json": conf,
    "src-tauri/Cargo.toml": cargo?.[1],
    "src-tauri/Cargo.lock": new RegExp(
      `name = "larp-launcher"\\r?\\nversion = "${version.replaceAll(".", "\\.")}"`,
    ).test(lock)
      ? version
      : "(stale)",
    "package-lock.json": new RegExp(`"version": "${version.replaceAll(".", "\\.")}"`).test(npmLock)
      ? version
      : "(stale)",
  };
  const wrong = Object.entries(found).filter(([, value]) => value !== version);
  if (wrong.length) {
    fail(
      `Version mismatch:\n${wrong.map(([file, value]) => `   ${file}: ${value}`).join("\n")}`,
    );
  }
  console.log(`   ${c.green("all five files say")} ${version}`);
  if (flags.dryRun) return;
}

function verify(flags) {
  if (flags.skipTests) {
    console.log(`\n${c.amber("▸")} Skipping tests (--skip-tests)`);
    return;
  }
  step("Running the checks CI runs");
  run("cargo", ["test", "--manifest-path", "src-tauri/Cargo.toml", "--locked"], {
    dryRun: flags.dryRun,
  });
  run("npm", ["run", "build"], { dryRun: flags.dryRun });
  if (flags.e2e) {
    run("npm", ["run", "e2e:build"], { dryRun: flags.dryRun });
    run("npx", ["playwright", "test", "--workers=1"], { dryRun: flags.dryRun });
  }
}

function commitAndTag(version, tag, notes, flags) {
  step(`Committing and tagging ${tag}`);
  const status = flags.dryRun ? { stdout: "" } : run("git", ["status", "--porcelain"], { capture: true });
  const changed = (status.stdout ?? "")
    .split("\n")
    .map((line) => line.slice(3).trim())
    .filter(Boolean);
  const unexpected = changed.filter(
    (file) => !VERSION_FILES.includes(file.replace(/\\/g, "/")),
  );
  if (unexpected.length) {
    fail(
      `The release commit may only carry version files. Also changed:\n${unexpected
        .map((file) => `   ${file}`)
        .join("\n")}`,
    );
  }

  run("git", ["add", ...VERSION_FILES], { dryRun: flags.dryRun });
  run("git", ["commit", "-m", `Release ${version}`], { dryRun: flags.dryRun });
  run("git", ["tag", "-a", tag, "-m", notes || `Larp Launcher ${tag}`], { dryRun: flags.dryRun });
}

function pushAndWait(tag, notes, flags) {
  if (flags.noPush) {
    console.log(`\n${c.amber("▸")} --no-push: ${tag} is committed and tagged locally.`);
    console.log(c.dim(`   git push origin master && git push origin ${tag}`));
    return;
  }
  step("Pushing master and the tag");
  run("git", ["push", "origin", "master"], { dryRun: flags.dryRun });
  run("git", ["push", "origin", tag], { dryRun: flags.dryRun });
  if (flags.dryRun) {
    console.log(c.dim(`   (dry run) would wait for ${RELEASE_WORKFLOW} on ${tag}`));
    return;
  }

  step(`Waiting for the ${RELEASE_WORKFLOW} workflow on ${tag}`);
  const runId = waitForWorkflowRun(tag);
  const url = `https://github.com/atef1995/LarpLauncher/actions/runs/${runId}`;
  console.log(c.dim(`   ${url}`));
  waitForRunFinish(runId, url);
  waitForPublishedRelease(tag);
  if (notes) publishNotes(tag, notes);
  console.log(`\n${c.green("✓")} ${tag} is published: https://github.com/atef1995/LarpLauncher/releases/tag/${tag}`);
}

/// Replaces the workflow's placeholder body with the CHANGELOG section, then
/// reads the release back so a silent `gh` failure cannot pass as success.
function publishNotes(tag, notes) {
  step("Publishing the patch notes to the release");
  const file = path.join(root, `.release-notes-${tag}.md`);
  writeFileSync(file, `${notes}\n`);
  try {
    gh(["release", "edit", tag, "--notes-file", file], { capture: true });
  } finally {
    try {
      unlinkSync(file);
    } catch {
      /* nothing left behind */
    }
  }
  const body = JSON.parse(
    gh(["release", "view", tag, "--json", "body"], { capture: true }).stdout || "{}",
  ).body;
  if (!body || !body.includes(`## [`)) {
    fail(`The release body for ${tag} does not carry the patch notes (got: ${body || "empty"}).`);
  }
  console.log(`   ${c.green("release body")} ${notes.split("\n")[0]} … ${body.length} chars`);
}

function waitForWorkflowRun(tag) {
  const deadline = Date.now() + 3 * 60 * 1000;
  while (Date.now() < deadline) {
    const raw = gh(
      ["run", "list", "--workflow", RELEASE_WORKFLOW, "--limit", "20", "--json", "databaseId,headBranch,url"],
      { capture: true },
    ).stdout;
    const runs = JSON.parse(raw || "[]");
    const match = runs.find((item) => item.headBranch === tag);
    if (match) return match.databaseId;
    sleep(POLL_MS);
  }
  fail(`The ${RELEASE_WORKFLOW} workflow never appeared for ${tag}. Check the Actions tab.`);
}

function waitForRunFinish(runId, url) {
  const deadline = Date.now() + WORKFLOW_TIMEOUT_MS;
  let last = "";
  while (Date.now() < deadline) {
    const raw = gh(["run", "view", String(runId), "--json", "status,conclusion"], { capture: true })
      .stdout;
    const run = JSON.parse(raw || "{}");
    const state = `${run.status}/${run.conclusion ?? "-"}`;
    if (state !== last) {
      console.log(c.dim(`   ${state}`));
      last = state;
    }
    if (run.status === "completed") {
      if (run.conclusion !== "success") fail(`The release workflow ended ${run.conclusion}: ${url}`);
      return;
    }
    sleep(POLL_MS);
  }
  fail(`The release workflow did not finish in ${WORKFLOW_TIMEOUT_MS / 60000} minutes: ${url}`);
}

function waitForPublishedRelease(tag) {
  step("Checking the published release");
  const deadline = Date.now() + RELEASE_TIMEOUT_MS;
  while (Date.now() < deadline) {
    const raw = gh(["release", "view", tag, "--json", "isDraft,assets"], { capture: true }).stdout;
    const release = JSON.parse(raw || "{}");
    const names = (release.assets ?? []).map((asset) => asset.name);
    const installer = names.find((name) => name.endsWith("-setup.exe"));
    const signed = names.some((name) => name.endsWith("-setup.exe.sig"));
    const manifest = names.includes("latest.json");
    if (release.isDraft === false && installer && signed && manifest) {
      console.log(`   ${c.green("installer")} ${installer}`);
      console.log(`   ${c.green("updater")}  latest.json + signature`);
      return;
    }
    sleep(POLL_MS);
  }
  fail(`${tag} never left draft with an installer, its signature and latest.json.`);
}

function installLocally(version, flags) {
  step("Building the installer and reinstalling it here");
  const build = run("npm", ["run", "app:build"], { dryRun: flags.dryRun, allowFail: true });
  const installer = path.join(
    root,
    "src-tauri/target/release/bundle/nsis",
    `Larp Launcher_${version}_x64-setup.exe`,
  );
  if (!flags.dryRun && !existsSync(installer)) {
    // A missing TAURI_SIGNING_PRIVATE_KEY makes tauri exit 1 after the bundle
    // is written; only a missing bundle is a real failure.
    fail(`No installer at ${installer}. Build output: ${build.stderr || build.stdout}`);
  }
  if (build.status !== 0 && !flags.dryRun) {
    console.log(c.amber("   app:build exited non-zero (no signing key locally); bundle exists, continuing"));
  }
  run("powershell", [
    "-NoProfile",
    "-Command",
    "Get-Process larp-launcher -ErrorAction SilentlyContinue | Stop-Process -Force",
  ], { dryRun: flags.dryRun, allowFail: true });
  // Run the NSIS installer directly: `/S` is silent, and `cmd /c start /wait` needs
  // quoting that survives neither bash nor spawnSync's shell quoting.
  run(installer, ["/S"], { dryRun: flags.dryRun });
  // PowerShell's Start-Process takes the path as a single argument, so spaces
  // need no shell quoting (cmd /c start mangles nested quotes through spawnSync).
  const app = path.join(process.env.LOCALAPPDATA ?? "", "Larp Launcher", "larp-launcher.exe");
  run("powershell", ["-NoProfile", "-Command", `Start-Process '${app}'`], {
    dryRun: flags.dryRun,
    allowFail: true,
  });
  console.log(`   ${c.green("installed")} from ${installer}`);
}

function sleep(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

// ------------------------------------------------------------------- main

const { flags, version: rawVersion } = parseArgs(process.argv.slice(2));
if (flags.help) {
  usage();
  process.exit(0);
}
if (!rawVersion) {
  usage();
  fail("Give the version to release (e.g. npm run release 0.4.1).");
}
const version = rawVersion.replace(/^v/, "");
const tag = `v${version}`;

console.log(c.bold(`\nReleasing ${tag}${flags.dryRun ? " (dry run)" : ""}`));
preflight(version, tag, flags);
const notes = ensureNotes(version, flags);
bumpVersions(version, flags);
updateLockfiles(flags);
checkVersions(version, flags);
verify(flags);
commitAndTag(version, tag, notes, flags);
pushAndWait(tag, notes, flags);
if (flags.localInstall) installLocally(version, flags);
console.log(`\n${c.green("Done")}\n`);
