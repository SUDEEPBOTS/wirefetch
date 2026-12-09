import { copyFileSync, mkdirSync } from "fs";
import { join } from "path";

const root = process.cwd();
const nativeDir = join(root, "native");
mkdirSync(nativeDir, { recursive: true });

const targetAddon = join(nativeDir, `wirefetch.${process.platform}-${process.arch}-gnu.node`);
const builtAddon = join(root, "target", "release", "libwirefetch_napi.so");
copyFileSync(builtAddon, targetAddon);

const builtCli = join(root, "target", "release", "wirefetch");
const targetCli = join(nativeDir, "wirefetch");
copyFileSync(builtCli, targetCli);

console.log(`Staged native addon -> ${targetAddon}`);
console.log(`Staged Rust CLI     -> ${targetCli}`);
