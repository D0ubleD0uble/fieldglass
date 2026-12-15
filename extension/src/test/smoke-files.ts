// The compiled test files `runPackagedTest.ts` copies into an unzipped `.vsix`
// for the packaged smoke test (#1869). Kept apart from the runner, which runs
// as soon as it is loaded, so a unit test can check the list (#1809).

/** The compiled files the smoke test needs, from `out/test/suite/`.
 *
 *  Every file one of these loads with a relative `require` must be here too:
 *  the package holds none of them, so a missing one fails the release's smoke
 *  test with "Cannot find module". `test/unit/smoke-files.test.ts` checks it. */
export const SMOKE_FILES: readonly string[] = [
  "packaged-smoke.test.js",
  "real-panel.js",
  "fake-webview.js",
  // The theme probe real-panel.js loads (#1056).
  "theme-probe.js",
];
