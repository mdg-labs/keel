// Writes the license notices the installer ships: the Rust standard library and every Rust crate
// linked into Keel's programs, and every npm package bundled into the frontend, with their license
// texts. It only turns the reports scripts/check-notices.sh collects, and the license files of the
// Rust toolchain, into text; run that script, not this one.
// Usage: node scripts/generate-notices.mjs <report directory> <output directory> <rustc sysroot>
//
// The output must be the same bytes on Windows and Linux, so it holds no paths, no dates and no
// locale-dependent order.
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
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

// What the standard library's copyright report offers in an `OR` and Keel does not take up, as the
// toolchain has no text of it. Any other license without a text fails the run.
const alternativesNotTaken = ["BSL-1.0", "LGPL-2.1-or-later", "Unlicense"];

// Licenses the toolchain has no file for in licenses/, for code that offers no other choice. The text
// is one a copyright report of the toolchain reproduces: among the notices of the package itself, or,
// for a text that names no holder, anywhere in the report `from`.
const reproducedLicenses = {
  "MPL-2.0": {
    pattern: /^\s*Mozilla Public License,? [Vv]ersion 2\.0[\s\S]*Exhibit B/,
    from: "COPYRIGHT.html",
  },
  Zlib: {
    pattern: /This software is provided 'as-is'[\s\S]*This notice may not be removed or altered/,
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

const entities = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
const decode = (html) =>
  html.replace(/&(#\d+|amp|lt|gt|quot|apos);/g, (_, entity) =>
    entity.startsWith("#") ? String.fromCodePoint(Number(entity.slice(1))) : entities[entity],
  );

// The licenses whose texts are to be printed for a license expression: all of an `AND` and of a
// `WITH`, and each side of an `OR` that has its texts.
function licenseIds(expression, hasText) {
  const tokens = expression.replaceAll("/", " OR ").match(/[()]|[A-Za-z0-9.+-]+|\S/g) ?? [];
  const invalid = () => fail(`cannot parse the license expression "${expression}"`);
  let next = 0;
  const accept = (token) => tokens[next] === token && ++next > 0;
  const license = () => {
    const id = tokens[next++];
    if (!/^[A-Za-z0-9]/.test(id ?? "")) return invalid();
    if (hasText(id)) return [id];
    if (alternativesNotTaken.includes(id)) return null;
    return fail(`"${expression}" lists ${id}, whose text the toolchain does not ship`);
  };
  const operand = () => {
    if (accept("(")) {
      const inner = either();
      return accept(")") ? inner : invalid();
    }
    const ids = license();
    if (!accept("WITH")) return ids;
    const exception = license();
    return ids && exception && [...ids, ...exception];
  };
  const both = () => {
    const parts = [operand()];
    while (accept("AND")) parts.push(operand());
    return parts.includes(null) ? null : parts.flat();
  };
  const either = () => {
    const sides = [both()];
    while (accept("OR")) sides.push(both());
    const taken = sides.filter(Boolean);
    return taken.length > 0 ? taken.flat() : null;
  };

  const ids = either();
  if (next !== tokens.length) invalid();
  if (!ids) fail(`the toolchain ships no text for any choice of "${expression}"`);
  return [...new Set(ids)];
}

// The entries of the in-tree part of the library's copyright report: the whole source tree (`.`) and
// the exceptions to it, each in its own box, a box inside the one it is an exception to.
function inTreeEntries(section) {
  const token =
    /<div\b[^>]*>|<\/div>|<p><b>Exceptions:<\/b><\/p>|<b>File\/Directory:<\/b>((?:\s*<code>[^<]+<\/code>)*)\s*<\/p>\s*<p><b>License:<\/b> ([^<]+)<\/p>((?:\s*<p><b>Copyright:<\/b> [^<]+<\/p>)+)/g;
  const malformed = () => fail("cannot parse the in-tree files of COPYRIGHT-library.html");
  const boxes = [];
  const entries = [];
  for (const [text, names, license, copyright] of section.matchAll(token)) {
    if (text.startsWith("<div")) boxes.push(null);
    else if (text === "</div>") {
      if (!boxes.pop()) malformed();
    } else if (license) {
      if (boxes.length === 0 || boxes.at(-1)) malformed();
      const parent = boxes.at(-2) ?? "";
      const paths = [...names.matchAll(/<code>([^<]+)<\/code>/g)].map(([, name]) =>
        parent === "" || parent === "." ? decode(name) : `${parent}/${decode(name)}`,
      );
      const location = paths.join(", ") || "files it names no path for";
      boxes[boxes.length - 1] = location;
      entries.push({
        location,
        license: decode(license),
        holders: [...copyright.matchAll(/<\/b> ([^<]+)<\/p>/g)].map(([, holder]) => decode(holder)),
      });
    }
  }
  if (boxes.length > 0 || /<\/?(b|code|div)\b/.test(section.replace(token, ""))) malformed();
  return entries;
}

// The out-of-tree crates of the library's copyright report, each with the notice files it reproduces.
function dependencyEntries(section) {
  const close = /\s*<\/body>\s*<\/html>\s*$/;
  if (!close.test(section)) fail("COPYRIGHT-library.html does not end where its document should");
  const [intro, ...blocks] = section.replace(close, "").split(/(?=<h3>)/);
  if (/<(b|code|details|pre)\b/.test(intro) || blocks.length === 0) {
    fail("cannot parse the out-of-tree dependencies of COPYRIGHT-library.html");
  }
  return blocks.map((block) => {
    const match = block.match(
      /^<h3>📦 ([^<]+?)-(\d+\.\d+\.\d+[^<]*)<\/h3>\s*<p><b>URL:<\/b> <a href="([^"]+)">[^<]*<\/a><\/p>\s*<p><b>Authors:<\/b>([^<]*)<\/p>\s*<p><b>License:<\/b> ([^<]+)<\/p>\s*(?:<p><b>Notices:<\/b>((?:\s*<details>\s*<summary><code>[^<]+<\/code><\/summary>\s*<pre>[^<]*<\/pre>\s*<\/details>)+)\s*<\/p>\s*)?$/,
    );
    if (!match) {
      fail(`cannot parse the dependency of COPYRIGHT-library.html that starts "${block.slice(0, 80)}"`);
    }
    const [, name, version, url, authors, license, details = ""] = match;
    const notices = [...details.matchAll(/<code>([^<]+)<\/code><\/summary>\s*<pre>([^<]*)<\/pre>/g)]
      .map(([, file, text]) => ({
        name: decode(file),
        text: normalize(decode(text).replace(/^\n+/, "")),
      }))
      .sort((a, b) => compare(a.name, b.name));
    return {
      name,
      version,
      url: decode(url),
      authors: decode(authors.trim()),
      license: decode(license),
      notices,
    };
  });
}

// The standard library is linked into every program but is no crate of the dependency tree. Its
// entries come from the files the toolchain ships: one for the library, one for each in-tree
// exception and out-of-tree crate its copyright report lists. They name no toolchain version, so
// toolchains that ship the same files give the same bytes.
function standardLibrary() {
  if (!sysroot) fail("no sysroot of the Rust toolchain given");
  const documents = path.join(sysroot, "share", "doc", "rust");
  const read = (name) => {
    const file = path.join(documents, name);
    try {
      return normalize(readFileSync(file, "utf8"));
    } catch (error) {
      return fail(`cannot read the Rust toolchain's license file ${file} (${error.code})`);
    }
  };

  const report = read("COPYRIGHT-library.html").match(
    /<h2 id="in-tree-files">([\s\S]*)<h2 id="out-of-tree-dependencies">([\s\S]*)$/,
  );
  if (!report) fail("the toolchain's COPYRIGHT-library.html has no in-tree and out-of-tree parts");
  const inTree = inTreeEntries(report[1]);
  const tree = inTree.filter((entry) => entry.location === ".");
  if (tree.length !== 1) {
    fail("the toolchain's COPYRIGHT-library.html has no license and copyright for `.`");
  }
  const [{ license, holders }] = tree;
  if (license !== "Apache-2.0 OR MIT") {
    fail(`the Rust standard library declares ${license}, its entry is written for Apache-2.0 OR MIT`);
  }

  const texts = (expression, textHolders, notices) => {
    const hasText = (id) =>
      Object.hasOwn(reproducedLicenses, id) ||
      existsSync(path.join(documents, "licenses", `${id}.txt`));
    return licenseIds(expression, hasText).flatMap((id) => {
      const reproduced = reproducedLicenses[id];
      if (reproduced) {
        if (notices.some((notice) => reproduced.pattern.test(notice.text))) return [];
        const found = reproduced.from
          ? [...read(reproduced.from).matchAll(/<pre>([^<]*)<\/pre>/g)]
              .map(([, text]) => normalize(decode(text).replace(/^\n+/, "")))
              .find((text) => reproduced.pattern.test(text))
          : undefined;
        if (!found) fail(`"${expression}" lists ${id}, whose text the toolchain does not ship`);
        return [{ name: `${id} as ${reproduced.from} of the toolchain reproduces it`, text: found }];
      }
      const name = `licenses/${id}.txt of the toolchain`;
      let text = read(`licenses/${id}.txt`);
      if (id === "MIT" || id === "BSD-2-Clause") {
        const placeholder = /^Copyright \(c\) <year> <[^>\n]+> *$/m;
        if (!placeholder.test(text)) fail(`the toolchain's ${id}.txt has no copyright placeholder`);
        text = text.replace(placeholder, () =>
          textHolders.map((holder) => `Copyright (c) ${holder}`).join("\n"),
        );
      }
      return [{ name, text }];
    });
  };

  const library = {
    name: "Rust standard library",
    license,
    copyright: holders,
    url: "https://github.com/rust-lang/rust",
    files: texts(license, holders, []),
  };
  const exceptions = inTree
    .filter((entry) => entry !== tree[0])
    .map((entry) => ({
      name: `Rust standard library, ${entry.location}`,
      license: entry.license,
      copyright: entry.holders,
      files: texts(entry.license, entry.holders, []),
    }));
  const dependencies = dependencyEntries(report[2]).map(({ notices, ...crate }) => {
    // A copyright line credits the authors of a crate without notices, and of one that declares no
    // authors, so that its entry still names someone. A crate with notices and authors has them on
    // its `Authors` line, and the license texts it may share with others name no single holder.
    const named = crate.authors || `the ${crate.name} authors`;
    const copyright = notices.length > 0 && crate.authors ? undefined : [named];
    const textHolders =
      notices.length > 0 ? ["the authors of each package listed above"] : [named];
    return {
      ...crate,
      partOf: "the Rust standard library",
      copyright,
      files: [
        ...texts(crate.license, textHolders, notices),
        ...notices.map((notice) => ({
          name: `${notice.name} in COPYRIGHT-library.html`,
          text: notice.text,
        })),
      ],
    };
  });
  return [library, ...exceptions, ...dependencies];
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
      ...(pkg.partOf ? [`  Part of: ${pkg.partOf}`] : []),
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
    "The Rust standard library and the Rust crates linked into the Keel programs (the desktop app,\nkeel and keel-mcp) on Windows. The standard library is listed with the code of others that the\ntoolchain's copyright report names for it, on any platform. Each license text is printed once,\nunder the packages it applies to.",
    [...standardLibrary(), ...addVendoredTexts(addTexts(rustPackages(), cratesWithoutText))],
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
