// Smoke-test driver for app updates (INF-05), by the page alone, so it also
// runs in a bundled debug build: the offer in the library, Settings' section,
// the wait for an open editor window (and its Cancel), then the update. Needs
// a stand-in release; scripts/smoke/app-update.sh makes one and checks that
// the new version started.
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const invoke = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args);
  const log = (m) => invoke("dev_log", { message: String(m) });
  const until = async (find, what, ms = 20000) => {
    const end = performance.now() + ms;
    for (;;) {
      const found = await find();
      if (found) return found;
      if (performance.now() > end) throw new Error("expected " + what + "; the page: " + document.body.innerText.slice(0, 400));
      await wait(100);
    }
  };
  const button = (label) => [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
  const bar = () => document.querySelector('[aria-label="App update"]');
  const says = (text) => () => bar()?.innerText.includes(text);

  if (window.__TAURI_INTERNALS__.metadata.currentWindow.label !== "main") return;
  try {
    await until(() => document.querySelector(".home"), "the library");
    const now = await invoke("app_update_check");
    if (!now.available) {
      await wait(1500);
      if (bar()) throw new Error("the newest version offers an update");
      await log("shot:updated");
      await wait(1500);
      await log("running " + now.current);
      await log("done");
      return;
    }
    await until(says(`Version ${now.available} is available`), "the offer");
    await log("shot:offer");
    await wait(1500);

    document.querySelector('[aria-label="Settings"]').click();
    const heading = await until(() => [...document.querySelectorAll("h3")].find((h) => h.textContent === "App updates"), "the section in Settings");
    heading.scrollIntoView();
    await until(() => button("Check now"), "Check now");
    await log("shot:settings");
    await wait(1500);
    button("Done").click();

    await invoke("open_editor_window", { path: null, imports: null });
    await until(async () => (await invoke("list_windows")).length === 2, "an editor window");
    const refused = await invoke("app_update_install").then(() => null, (e) => e.message);
    if (!refused?.includes("Close the other windows")) throw new Error("installing with a window open: " + refused);
    await wait(3000); // The editor's page, which asks about unsaved games, loads.

    button("Update and restart").click();
    await until(says("Downloading"), "the download", 5000);
    await until(async () => (await invoke("list_windows")).length === 1, "the editor window closed");
    await log("installing");
    await wait(60000);
    throw new Error("the app didn't restart; the bar: " + bar()?.innerText);
  } catch (e) {
    await log("FAILED: " + e.message);
  }
})();
