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

// Installed copies refuse a file signed with another key, or for another
// version: better to fail here than to offer everyone an update that can't be
// installed. Both files are minisign's, in base64: on the second line, after
// two bytes of algorithm, the key's id.
const lines = (base64) => Buffer.from(base64, "base64").toString("utf8").split("\n");
const keyId = (base64) => Buffer.from(lines(base64)[1] ?? "", "base64").subarray(2, 10).toString("hex");
const conf = JSON.parse(readFileSync(new URL("../app/src-tauri/tauri.conf.json", import.meta.url), "utf8"));
const pubkey = conf.plugins.updater.pubkey;
if (!pubkey) throw new Error("tauri.conf.json has no update key (scripts/setup-update-key.sh)");

const files = readdirSync(dir);
const platforms = {};
for (const [kind, suffix] of Object.entries(KINDS)) {
  const found = files.filter((f) => f.endsWith(suffix) && f.includes(version));
  if (found.length !== 1) throw new Error(`expected one *${suffix} of version ${version}, found ${found.length}`);
  const signature = readFileSync(join(dir, found[0]), "utf8").trim();
  if (keyId(signature) !== keyId(pubkey))
    throw new Error(`${found[0]} was signed with another key than tauri.conf.json's: is TAURI_SIGNING_PRIVATE_KEY the right one?`);
  if (!lines(signature)[2]?.split("\t").includes(`version:${version}`))
    throw new Error(`${found[0]} wasn't signed for version ${version}`);
  const file = encodeURIComponent(found[0].slice(0, -".sig".length));
  platforms[kind] = {
    // Not the draft's own address, which changes when it's published.
    url: `https://github.com/${repo}/releases/download/v${version}/${file}`,
    signature,
  };
}
console.log(JSON.stringify({ version, pub_date: new Date().toISOString(), platforms }, null, 2));
