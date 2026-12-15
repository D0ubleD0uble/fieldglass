// Where the napi addon is, apart from `native.ts` (#1060).
//
// The path is worked out with nothing but `path`, so a caller that cannot
// load `vscode`, which `native.ts` reaches through `problems.ts`, can find the
// addon too. The worker thread of #1060 was one; #1527 removed it.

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
