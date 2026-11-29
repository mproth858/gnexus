import { build } from "esbuild";
import { copyFile, mkdir, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const dest = new URL("../../target/streamdeck/org.gnexus.lighting.sdPlugin/", import.meta.url);
await mkdir(new URL("images/", dest), { recursive: true });
await copyFile(new URL("plugin/manifest.json", import.meta.url), new URL("manifest.json", dest));
for (const [source, target] of [["128x128.png","plugin.png"], ["icon.png","plugin@2x.png"]]) {
  await copyFile(new URL("../../crates/g13-gui/icons/" + source, import.meta.url), new URL("images/" + target, dest));
}
await mkdir(new URL("licenses/", dest), {recursive:true});
for (const name of ["@elgato/streamdeck", "@elgato/utils", "@streamdeck/core", "ws"]) {
  await copyFile(new URL(`node_modules/${name}/LICENSE`, import.meta.url), new URL(`licenses/${name.replace("/", "-").replace("@","")}.txt`, dest));
}

// Use the G Nexus hexagon with a light in its center. The two key images
// leave the lower third clear for Stream Deck's native title rendering.
const glyph = '<path d="m36 8 18 10v20L36 48 18 38V18z"/><circle cx="36" cy="28" r="7"/>';
for (const [name, size, color, key] of [
  ["lighting", 20, "white", false],
  ["nexus", 144, "#19e3cf", true], ["signal", 144, "#c59aff", true],
]) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="${key ? "0 0 72 72" : "8 0 56 56"}"><g fill="none" stroke="${color}" stroke-width="3" stroke-linejoin="round">${glyph}</g></svg>`;
  await writeFile(new URL(`images/${name}.svg`, dest), svg);
}
await build({
  entryPoints: [fileURLToPath(new URL("action.mjs", import.meta.url))],
  outfile: fileURLToPath(new URL("bin/plugin.mjs", dest)),
  format: "esm", platform: "node", target: "node24", bundle: true,
  banner: { js: 'import { createRequire } from "node:module"; const require = createRequire(import.meta.url);' },
});
