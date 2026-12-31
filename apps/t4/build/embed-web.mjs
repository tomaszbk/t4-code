import * as NodeFSP from "node:fs/promises";
import * as NodePath from "node:path";
import * as NodeURL from "node:url";
import * as NodeZlib from "node:zlib";

const source = NodeURL.fileURLToPath(new URL("../../web/dist/", import.meta.url));
const output = NodeURL.fileURLToPath(new URL("../webdist/", import.meta.url));
const files = await NodeFSP.readdir(source, { recursive: true, withFileTypes: true });
if (!files.some((file) => file.name === "index.html")) throw new Error("Missing web build");
await NodeFSP.mkdir(output, { recursive: true });
for (const name of await NodeFSP.readdir(output)) {
  if (name !== ".gitkeep") await NodeFSP.rm(NodePath.join(output, name), { recursive: true });
}
// gzipFS serves compressed assets by their original URLs, even on WebKit custom schemes.
for (const file of files) {
  if (!file.isFile() || file.name.endsWith(".map")) continue;
  const path = NodePath.join(file.parentPath, file.name);
  const target = NodePath.join(output, path.slice(source.length));
  await NodeFSP.mkdir(NodePath.dirname(target), { recursive: true });
  if (/\.(?:m?js|css|json|wasm|webmanifest|bcmap|ttf)$/.test(path)) {
    await NodeFSP.writeFile(
      target + ".gz",
      NodeZlib.gzipSync(await NodeFSP.readFile(path), { level: 9 }),
    );
  } else {
    await NodeFSP.copyFile(path, target);
  }
}
