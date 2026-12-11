// Where the napi addon is, apart from `native.ts` (#1060).
//
// The worker thread that runs the long native calls loads the addon too, and
// a worker cannot load `vscode`, which `native.ts` reaches through
// `problems.ts`. So the path is worked out here, with nothing but `path`.

import * as path from "path";

/** The addon's file name for this platform and architecture. */
export function nativeBinaryName(): string {
  const platform = process.platform;
  const arch = process.arch;
  const abi = platform === "linux" ? "-gnu" : platform === "win32" ? "-msvc" : "";
  return `fieldglass.${platform}-${arch}${abi}.node`;
}

/** The addon's path: `bin/` beside the compiled `out/`. */
export function nativeModulePath(): string {
  return path.join(__dirname, "..", "bin", nativeBinaryName());
}
