// Writes the license notices the installer ships: the Rust standard library and every Rust crate
// linked into Keel's programs, and every npm package bundled into the frontend, with their license
// texts. It only turns the reports scripts/check-notices.sh collects, and the license files of the
// Rust toolchain, into text; run that script, not this one.
// Usage: node scripts/generate-notices.mjs <report directory> <output directory> <rustc sysroot>
//
// The output must be the same bytes on Windows and Linux, so it holds no paths, no dates and no
// locale-dependent order.
import { readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";

const [reports, outDir, sysroot] = process.argv.slice(2);

// Build tools whose own code ends up in the frontend bundle (Tailwind's CSS, Vite's preload helper,
// Rolldown's module runtime), so they are listed although they are development dependencies.
const emittedByBuild = ["rolldown", "tailwindcss", "vite"];

// Packages that publish no license text. The text comes from another package of the same list that
// carries the same one, or is the standard MIT text with the copyright holder the package declares.
// `license` is the declared license the entry was written for; another one fails the run.
const cratesWithoutText = {
  "alloc-stdlib": { license: "BSD-3-Clause", from: "alloc-no-stdlib" },
  "append-only-bytes": { license: "MIT", holder: "zxch3n" },
  arref: { license: "MIT", holder: "zxch3n" },
  "generic-btree": { license: "MIT", holder: "zxch3n" },
  "loro-internal": { license: "MIT", from: "loro" },
  serde_columnar: { license: "MIT OR Apache-2.0", from: "serde", file: "LICENSE-APACHE" },
  specta: { license: "MIT", holder: "Oscar Beaumont" },
  "specta-serde": { license: "MIT", holder: "Oscar Beaumont" },
  "tauri-specta-pin": { license: "MIT", from: "tauri-specta" },
  "webview2-com": { license: "MIT", holder: "the webview2-rs authors" },
  "webview2-com-sys": { license: "MIT", holder: "the webview2-rs authors" },
};
const npmWithoutText = {
  "@tauri-apps/plugin-dialog": { license: "MIT OR Apache-2.0", from: "@tauri-apps/api" },
  "@tauri-apps/plugin-opener": { license: "MIT OR Apache-2.0", from: "@tauri-apps/api" },
  "@tauri-apps/plugin-process": { license: "MIT OR Apache-2.0", from: "@tauri-apps/api" },
  "@tauri-apps/plugin-updater": { license: "MIT OR Apache-2.0", from: "@tauri-apps/api" },
};

// Third-party code a crate ships only in binary form, without its license. The text is a file of
// this repository, copied verbatim from where its owner publishes it, here the license of the NuGet
// package Microsoft.Web.WebView2. `version` is the crate version the text was copied for; another
// one fails the run, since the vendored SDK may have changed with it.
const cratesWithVendoredBinaries = {
  "webview2-com-sys": {
    version: "0.39.1",
    name: "Microsoft WebView2 SDK 1.0.3800.47, the loader this crate links statically",
    file: "notices/webview2-sdk-LICENSE.txt",
  },
};

const mitText = (holder) => `MIT License

Copyright (c) ${holder}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
`;

function fail(message) {
  console.error(`generate-notices: FAILED: ${message}`);
  process.exit(1);
}

const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const readReport = (name) => readFileSync(path.join(reports, name), "utf8");
const normalize = (text) => `${text.replace(/^\uFEFF/, "").replace(/\r/g, "").trimEnd()}\n`;

// The word starts the name or one of its parts (LICENSE-UNICODE, THIRD-PARTY-LICENSE), or the file
// is in a folder of license texts. Source files named like that (an icon called "copyright") are
// not license files.
const isLicenseFile = (file) =>
  (/(^|[-_/])(licen[cs]e|copying|copyright|notice|unlicense)[^/]*$/i.test(file) ||
    /(^|\/)licen[cs]es\//i.test(file)) &&
  !/\.(rs|[cm]?[jt]sx?|map)$/i.test(file);

// The license, notice and copyright files anywhere in a package directory, since code a package
// took from others brings its license along in a subfolder, and whether one of them at the root is
// a license text rather than only a notice, an SPDX record or a pointer to another file.
function licenseFiles(dir, declaredFile) {
  const names = new Set(
    readdirSync(dir, { recursive: true })
      .map((file) => file.replaceAll("\\", "/"))
      .filter(isLicenseFile),
  );
  if (declaredFile) names.add(declaredFile);
  const files = [...names]
    .sort(compare)
    .filter((name) => statSync(path.join(dir, name)).isFile())
    .map((name) => ({ name, text: normalize(readFileSync(path.join(dir, name), "utf8")) }));
  const hasText = files.some(
    ({ name, text }) =>
      (name === declaredFile || /^(licen[cs]e|copying|unlicense)[^/]*$/i.test(name)) &&
      !name.endsWith(".spdx") &&
      text.length >= 200,
  );
  return { files, hasText };
}

// Adds to each package the texts to print for it, taking those of a package without one from
// `withoutText`.
function addTexts(packages, withoutText) {
  return packages.map((pkg) => {
    const own = licenseFiles(pkg.dir, pkg.licenseFile);
    if (own.hasText) return { ...pkg, files: own.files };

    const entry = withoutText[pkg.name];
    const id = `${pkg.name} ${pkg.version}`;
    if (!entry) fail(`no license text found for ${id} (${pkg.license}) in ${pkg.dir}`);
    if (entry.license !== pkg.license) {
      fail(`${id} declares ${pkg.license}, its entry for a missing text says ${entry.license}`);
    }
    if (entry.holder) {
      const name = "standard MIT text; the package publishes no license file";
      return { ...pkg, files: [...own.files, { name, text: mitText(entry.holder) }] };
    }

    const source = packages.find((other) => other.name === entry.from);
    if (!source) fail(`${id} takes its license text from ${entry.from}, which is not listed`);
    const borrowed = licenseFiles(source.dir, source.licenseFile);
    // Files in subfolders belong to code the other package vendors, so they are not borrowed.
    const files = borrowed.files.filter((file) =>
      entry.file ? file.name === entry.file : !file.name.includes("/"),
    );
    if (!borrowed.hasText || files.length === 0) {
      fail(`${id} takes its license text from ${entry.from}, which has none`);
    }
    return {
      ...pkg,
      files: [
        ...own.files,
        ...files.map((file) => ({ name: `${file.name} of ${entry.from}`, text: file.text })),
      ],
    };
  });
}

// Adds the license of the code a crate ships only in binary form.
function addVendoredTexts(packages) {
  return packages.map((pkg) => {
    const entry = cratesWithVendoredBinaries[pkg.name];
    if (!entry) return pkg;
    if (entry.version !== pkg.version) {
      fail(`${pkg.name} is ${pkg.version}, the text of its vendored code is for ${entry.version}`);
    }
    const text = normalize(readFileSync(new URL(entry.file, import.meta.url), "utf8"));
    return { ...pkg, files: [...pkg.files, { name: entry.name, text }] };
  });
}

// The standard library is linked into every program but is no crate of the dependency tree. Its
// entry comes from the files the toolchain ships, and names no toolchain version, so toolchains that
// ship the same texts give the same bytes.
function standardLibrary() {
  if (!sysroot) fail("no sysroot of the Rust toolchain given");
  const read = (name) => {
    const file = path.join(sysroot, "share", "doc", "rust", name);
    try {
      return normalize(readFileSync(file, "utf8"));
    } catch (error) {
      return fail(`cannot read the Rust toolchain's license file ${file} (${error.code})`);
    }
  };

  // The entry of the whole source tree (`.`) in the toolchain's copyright report of the library.
  const tree = read("COPYRIGHT-library.html").match(
    /<b>File\/Directory:<\/b> <code>\.<\/code>\s*<\/p>\s*<p><b>License:<\/b> ([^<]+)<\/p>((?:\s*<p><b>Copyright:<\/b> [^<]+<\/p>)+)/,
  );
  if (!tree) fail("the toolchain's COPYRIGHT-library.html has no license and copyright for `.`");
  const [, license, lines] = tree;
  if (license !== "Apache-2.0 OR MIT") {
    fail(`the Rust standard library declares ${license}, its entry is written for Apache-2.0 OR MIT`);
  }
  const holders = [...lines.matchAll(/<\/b> ([^<]+)<\/p>/g)].map((line) => line[1]);

  const placeholder = "Copyright (c) <year> <copyright holders>";
  const mit = read("licenses/MIT.txt");
  if (!mit.includes(placeholder)) fail(`the toolchain's MIT.txt has no line "${placeholder}"`);
  const copyrightLines = holders.map((holder) => `Copyright (c) ${holder}`).join("\n");

  return {
    name: "Rust standard library",
    license,
    copyright: holders,
    url: "https://github.com/rust-lang/rust",
    files: [
      { name: "licenses/MIT.txt of the toolchain", text: mit.replace(placeholder, () => copyrightLines) },
      { name: "licenses/Apache-2.0.txt of the toolchain", text: read("licenses/Apache-2.0.txt") },
    ],
  };
}

function render(title, intro, packages) {
  const rule = "-".repeat(78);
  const label = (pkg) => [pkg.name, pkg.version].filter(Boolean).join(" ");
  const texts = new Map();
  const list = packages.map((pkg) => {
    for (const file of pkg.files) {
      if (!texts.has(file.text)) texts.set(file.text, []);
      texts.get(file.text).push(`${label(pkg)} (${file.name})`);
    }
    return [
      label(pkg),
      `  License: ${pkg.license}`,
      ...(pkg.copyright ?? []).map((holder) => `  Copyright: ${holder}`),
      ...(pkg.authors ? [`  Authors: ${pkg.authors}`] : []),
      ...(pkg.url ? [`  Source: ${pkg.url}`] : []),
    ].join("\n");
  });
  const sections = [...texts].map(
    ([text, usedBy]) => `${rule}\nApplies to:\n${usedBy.map((use) => `  ${use}`).join("\n")}\n${rule}\n\n${text}`,
  );
  return [
    `${title}\n`,
    `Generated by scripts/check-notices.sh. Do not edit.\n`,
    `${intro}\n`,
    `${rule}\nPackages (${packages.length})\n${rule}\n`,
    `${list.join("\n\n")}\n`,
    ...sections,
  ].join("\n");
}

const byNameAndVersion = (a, b) => compare(a.name, b.name) || compare(a.version, b.version);

function rustPackages() {
  const metadata = JSON.parse(readReport("cargo-metadata.json"));
  const own = new Set(metadata.workspace_members);
  const known = new Map(metadata.packages.map((pkg) => [`${pkg.name} ${pkg.version}`, pkg]));
  const linked = new Set(
    readReport("cargo-tree.txt")
      .split("\n")
      .filter((line) => line.trim())
      .map((line) => {
        const [name, version] = line.trim().split(" ");
        return `${name} ${version.replace(/^v/, "")}`;
      }),
  );
  const packages = [...linked].flatMap((id) => {
    const pkg = known.get(id);
    if (!pkg) fail(`cargo tree lists ${id}, which cargo metadata does not`);
    if (own.has(pkg.id)) return [];
    return [
      {
        name: pkg.name,
        version: pkg.version,
        license: pkg.license ?? `see ${pkg.license_file}`,
        licenseFile: pkg.license_file,
        authors: pkg.authors.join(", "),
        url: pkg.repository,
        dir: path.dirname(pkg.manifest_path),
      },
    ];
  });
  if (packages.length === 0) fail("cargo tree lists no third-party crate");
  return packages.sort(byNameAndVersion);
}

function npmPackages() {
  const flatten = (report) =>
    Object.values(JSON.parse(readReport(report))).flatMap((entries) =>
      entries.flatMap((entry) =>
        entry.versions.map((version, index) => ({
          name: entry.name,
          version,
          license: entry.license,
          authors: entry.author,
          url: entry.homepage,
          dir: entry.paths[index],
        })),
      ),
    );
  const production = flatten("pnpm-prod.json");
  if (production.length === 0) fail("pnpm lists no production package");
  const tools = flatten("pnpm-dev.json").filter((pkg) => emittedByBuild.includes(pkg.name));
  for (const name of emittedByBuild) {
    if (!tools.some((pkg) => pkg.name === name)) fail(`pnpm does not list ${name}`);
  }
  return [...production, ...tools].sort(byNameAndVersion);
}

writeFileSync(
  path.join(outDir, "THIRD_PARTY_LICENSES_RUST.txt"),
  render(
    "Third-party licenses: Rust crates",
    "The Rust standard library and the Rust crates linked into the Keel programs (the desktop app,\nkeel and keel-mcp) on Windows. Each license text is printed once, under the packages it applies to.",
    [standardLibrary(), ...addVendoredTexts(addTexts(rustPackages(), cratesWithoutText))],
  ),
);
writeFileSync(
  path.join(outDir, "THIRD_PARTY_LICENSES_NPM.txt"),
  render(
    "Third-party licenses: npm packages",
    "The npm packages bundled into the frontend of the Keel desktop app.\nEach license text is printed once, under the packages it applies to.",
    addTexts(npmPackages(), npmWithoutText),
  ),
);
