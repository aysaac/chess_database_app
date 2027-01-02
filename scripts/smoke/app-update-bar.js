// Smoke-test driver for the app update bar (INF-05) in `run.sh`, with the
// commands that reach GitHub or change the installation stood in for (a dev
// build can't update itself; app-update.sh tests a real update): Cancel during
// the download and taking the same download up again, an update held up
// by a job without closing a window, the wait for an editor window, and an
// installed version whose restart was refused, which is only restarted after.
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.appUpdate) await wait(100);
  const { api, appUpdate, invoke } = window.__chessdb;
  if (window.__TAURI_INTERNALS__.metadata.currentWindow.label !== "main") return;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const bar = () => document.querySelector('[aria-label="App update"]');
  const until = async (test, what) => {
    for (let i = 0; i < 150; i++) {
      if (await test()) return;
      await wait(100);
    }
    throw new Error(`expected ${what}; the bar: ${bar()?.innerText}`);
  };
  const says = (text) => until(() => bar()?.innerText.includes(text), `"${text}"`);
  const press = (label) => {
    const button = [...bar().querySelectorAll("button")].find((b) => b.textContent.trim() === label);
    if (!button) throw new Error(`no "${label}" in the bar: ${bar().innerText}`);
    button.click();
  };
  const equal = (got, want, what) => {
    if (got !== want) throw new Error(`${what}: ${got}, expected ${want}`);
  };
  const windows = async () => (await api.listWindows()).length;

  try {
    await until(() => document.querySelector(".home") && !appUpdate.busy, "the library");
    equal(appUpdate.supported, false, "a dev build updates itself");
    if (bar()) throw new Error("a dev build offers an update");

    const calls = { download: 0, install: 0, restart: 0 };
    let downloaded;
    api.appUpdateCheck = async () => ({ current: "1.1.0", supported: true, available: "99.0.0" });
    api.appUpdateDownload = () => (calls.download++, new Promise((r) => (downloaded = r)));
    api.appUpdateInstall = async () => void calls.install++;
    let refuse = { code: "invalidInput", message: "Close the other windows first, then try again." };
    api.appUpdateRestart = async () => {
      calls.restart++;
      if (refuse) throw refuse;
    };
    const close = api.appUpdateCloseWindows;

    await appUpdate.check();
    await says("Version 99.0.0 is available");
    press("Update and restart");
    await says("Downloading");
    await log("shot:downloading");
    await wait(1000);
    press("Cancel");
    await says("Version 99.0.0 is available");

    await invoke("open_editor_window", { path: null, imports: null });
    await until(async () => (await windows()) === 2, "an editor window");
    await wait(3000); // Its page loads, which answers the close.
    press("Update and restart");
    await says("Downloading");
    equal(calls.download, 1, "downloads after Cancel");
    api.appUpdateCloseWindows = async () => {
      throw { code: "invalidInput", message: '"Importing a.pgn" is still running.' };
    };
    downloaded();
    await says("is still running");
    equal(await windows(), 2, "windows with a job running");

    api.appUpdateCloseWindows = async () => {};
    press("Try again");
    await says("Downloading");
    downloaded();
    await says("installs once the other windows are closed");
    press("Cancel");
    await says("Version 99.0.0 is available");
    equal(calls.install, 0, "installs after Cancel");

    api.appUpdateCloseWindows = close;
    press("Update and restart");
    await says("Downloading");
    downloaded();
    await says("Version 99.0.0 is installed");
    await says("Close the other windows first");
    equal(await windows(), 1, "windows after the update closed them");
    await log("shot:installed");
    await wait(1000);
    refuse = null;
    press("Restart now");
    await until(() => calls.restart === 2 && !appUpdate.busy, "a second restart");
    equal(calls.install, 1, "installs");
    press("Later");
    await until(() => !bar(), "no bar after Later");
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e.message ?? e));
  }
})();
