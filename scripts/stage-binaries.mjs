import { copyFileSync, mkdirSync } from "fs";
import { join } from "path";

const root = process.cwd();
const nativeDir = join(root, "native");
mkdirSync(nativeDir, { recursive: true });

const targetAddon = join(nativeDir, `yuki-turbo.${process.platform}-${process.arch}-gnu.node`);
const builtAddon = join(root, "target", "release", "libyuki_turbo_napi.so");
copyFileSync(builtAddon, targetAddon);

const builtCli = join(root, "target", "release", "yuki-turbo");
const targetCli = join(nativeDir, "yuki-turbo");
copyFileSync(builtCli, targetCli);

console.log(`Staged native addon -> ${targetAddon}`);
console.log(`Staged Rust CLI     -> ${targetCli}`);
