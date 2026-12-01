// Writes src/generated/third-party-notices.txt, the text Help > About shows
// as "Third-party notices": THIRD-PARTY-NOTICES.md (vendored code, and the
// mdict-rs notice mdictlib leaves out), then the licences of every Rust crate
// in the app (from `cargo about`, settings in about.toml) and of every npm
// package bundled into the frontend.
//
//   bun run notices            regenerate the file
//   bun run notices --check    fail if the file is out of date
//
// Rerun it after adding, removing or upgrading a dependency. Needs
// `cargo install cargo-about --locked`.

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

const root = join(import.meta.dir, "..");
const output = join(root, "src", "generated", "third-party-notices.txt");
const RULE = "=".repeat(78);
const rule = "-".repeat(78);

interface Notice {
  /** Who uses it: "name version" for each package. */
  users: string[];
  /** The licence's SPDX name. */
  licence: string;
  /** The licence text, or null when the package ships none. */
  text: string | null;
}

// --- Rust crates -----------------------------------------------------------

interface AboutOutput {
  licenses: {
    name: string;
    id: string;
    text: string;
    used_by: { crate: { name: string; version: string } }[];
  }[];
}

function rustNotices(): Notice[] {
  // cargo-about refuses to write to a pipe on Windows, so it writes a file.
  const dir = mkdtempSync(join(tmpdir(), "ultra-dict-notices-"));
  const json = join(dir, "about.json");
  try {
    const run = spawnSync(
      "cargo",
      ["about", "generate", "--format", "json", "--config", "about.toml", "--manifest-path", "src-tauri/Cargo.toml", "-o", json],
      { cwd: root, encoding: "utf8" },
    );
    if (run.status !== 0) {
      process.stderr.write(run.stderr);
      throw new Error("`cargo about generate` failed (is cargo-about installed?)");
    }
    var about: AboutOutput = JSON.parse(readFileSync(json, "utf8"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  return about.licenses.map((licence) => ({
    users: licence.used_by.map(({ crate }) => `${crate.name} ${crate.version}`),
    licence: licence.id,
    text: licence.text,
  }));
}

// --- npm packages -----------------------------------------------------------

interface PackageJson {
  name: string;
  version: string;
  license?: string;
  dependencies?: Record<string, string>;
}

/** The packages the frontend bundles: `dependencies`, and theirs in turn. */
function bundledPackages(): PackageJson[] {
  const found = new Map<string, PackageJson>();
  const visit = (name: string) => {
    if (found.has(name)) return;
    const manifest = join(root, "node_modules", name, "package.json");
    if (!existsSync(manifest)) throw new Error(`${name} isn't installed: run \`bun install\``);
    const pkg: PackageJson = JSON.parse(readFileSync(manifest, "utf8"));
    found.set(name, pkg);
    for (const dependency of Object.keys(pkg.dependencies ?? {})) visit(dependency);
  };
  const app: PackageJson = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
  for (const dependency of Object.keys(app.dependencies ?? {})) visit(dependency);
  return [...found.values()];
}

function npmNotices(): Notice[] {
  const notices: Notice[] = [];
  for (const pkg of bundledPackages()) {
    const dir = join(root, "node_modules", pkg.name);
    // LICENSE, LICENSE-MIT, LICENSE.md, COPYING…; not LICENSE.spdx, which
    // is only the licence's name.
    const files = readdirSync(dir)
      .filter((file) => /^(licen[cs]e|copying|notice)/i.test(file) && !/\.spdx$/i.test(file))
      .sort();
    const user = `${pkg.name} ${pkg.version}`;
    const licence = pkg.license ?? "unknown";
    if (files.length === 0) notices.push({ users: [user], licence, text: null });
    for (const file of files) {
      notices.push({ users: [user], licence, text: readFileSync(join(dir, file), "utf8") });
    }
  }
  return notices;
}

// --- the file -----------------------------------------------------------------

/** One section per distinct licence text, listing everything under it. */
function section(title: string, notices: Notice[]): string {
  const byText = new Map<string, Notice>();
  for (const notice of notices) {
    const key = `${notice.licence}\n${notice.text ?? `(none: ${notice.users.join()})`}`;
    const seen = byText.get(key);
    if (seen) seen.users.push(...notice.users);
    else byText.set(key, { ...notice, users: [...notice.users] });
  }
  const parts = [...byText.values()]
    .map((notice) => ({ ...notice, users: [...new Set(notice.users)].sort() }))
    .sort((a, b) => a.users[0].localeCompare(b.users[0]))
    .map((notice) =>
      [
        `${notice.licence}, used by:`,
        ...notice.users.map((user) => `  ${user}`),
        "",
        notice.text === null
          ? "(The package ships no licence text, only the licence's name above.)"
          : normalise(notice.text),
      ].join("\n"),
    );
  return [RULE, title, RULE, "", parts.join(`\n\n${rule}\n\n`)].join("\n");
}

function normalise(text: string): string {
  return text.replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").trim();
}

function generate(): string {
  const intro = normalise(readFileSync(join(root, "THIRD-PARTY-NOTICES.md"), "utf8"));
  return (
    [
      intro,
      section("Rust crates", rustNotices()),
      section("JavaScript packages", npmNotices()),
    ].join("\n\n\n") + "\n"
  );
}

const text = generate();
if (process.argv.includes("--check")) {
  // Git may have checked it out with CRLF line ends.
  const current = existsSync(output) ? readFileSync(output, "utf8").replace(/\r\n/g, "\n") : "";
  if (current !== text) {
    console.error(`${output} is out of date: run \`bun run notices\``);
    process.exit(1);
  }
  console.log("Third-party notices are up to date.");
} else {
  mkdirSync(dirname(output), { recursive: true });
  writeFileSync(output, text);
  console.log(`Wrote ${output}`);
}
