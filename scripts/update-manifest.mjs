// Writes latest.json, what installed copies of the app read to find a newer
// version (INF-05): for each kind of installer, its address on the GitHub
// release and its signature, from the .sig files next to the installers.
//
// Usage: node scripts/update-manifest.mjs DIR VERSION OWNER/REPO > latest.json
// DIR holds the release's .sig files, named as on the release.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const [dir, version, repo] = process.argv.slice(2);
if (!dir || !version || !repo) throw new Error("usage: update-manifest.mjs DIR VERSION OWNER/REPO");

// The updater's names. A copy looks for its own kind, so a .deb isn't
// offered an AppImage.
const KINDS = {
  "linux-x86_64-appimage": ".AppImage.sig",
  "linux-x86_64-deb": ".deb.sig",
  "linux-x86_64-rpm": ".rpm.sig",
  "windows-x86_64-nsis": "-setup.exe.sig",
  "windows-x86_64-msi": ".msi.sig",
};

const files = readdirSync(dir);
const platforms = {};
for (const [kind, suffix] of Object.entries(KINDS)) {
  const found = files.filter((f) => f.endsWith(suffix) && f.includes(version));
  if (found.length !== 1) throw new Error(`expected one *${suffix} of version ${version}, found ${found.length}`);
  const file = encodeURIComponent(found[0].slice(0, -".sig".length));
  platforms[kind] = {
    // Not the draft's own address, which changes when it's published.
    url: `https://github.com/${repo}/releases/download/v${version}/${file}`,
    signature: readFileSync(join(dir, found[0]), "utf8").trim(),
  };
}
console.log(JSON.stringify({ version, pub_date: new Date().toISOString(), platforms }, null, 2));
