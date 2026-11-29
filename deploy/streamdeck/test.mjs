import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { copyFile, mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { WebSocketServer } from "ws";

// Run the shipped bundle against two isolated stand-ins. Redirect its production
// TCP destination before importing it so this test can run with G Nexus open.
const lighting = {mode:"nexus", enabled:true, signal_requested:false, streaming:true};
let toggles = 0;
let requests = 0;
const app = createServer(socket => {
  let line = "";
  socket.setEncoding("utf8").on("data", chunk => {
    line += chunk;
    if (!line.endsWith("\n")) return;
    requests++;
    if (line === "GNEXUS-LIGHTING/1 status\n") return socket.end(JSON.stringify(lighting) + "\n");
    assert.equal(line, "GNEXUS-LIGHTING/1 toggle\n");
    toggles++;
    if (!lighting.enabled) return socket.end("Enable the bridge\n");
    lighting.mode = lighting.mode === "nexus" ? "signalrgb" : "nexus";
    lighting.signal_requested = lighting.mode === "signalrgb";
    socket.end("OK\n");
  });
});
app.listen(0, "127.0.0.1");
await once(app, "listening");
const host = new WebSocketServer({port:0, host:"127.0.0.1"});
await once(host, "listening");
const preload = `import net from "node:net";
  import { syncBuiltinESMExports } from "node:module";
  const connect = net.createConnection;
  net.createConnection = (options, ...args) => {
    if (options?.port === 19739) {
      if (options.host !== "127.0.0.1") throw new Error("Unexpected host");
      options = {...options, port:${app.address().port}};
    }
    return connect.call(net, options, ...args);
  };
  syncBuiltinESMExports();`;
const bundle = new URL("../../target/streamdeck/org.gnexus.lighting.sdPlugin/", import.meta.url);
const temp = await mkdtemp(join(tmpdir(), "gnexus-deck-test-"));
const device = {id:"deck", name:"Test", type:0, size:{columns:5, rows:3}};
const info = {application:{language:"en", platform:"windows", platformVersion:"10.0", version:"7.6.0.23012"},
  plugin:{uuid:"org.gnexus.lighting", version:"1.0.0.0"}, devices:[device], devicePixelRatio:1, colors:{}};
const display = {titles:{}, states:{}, alerts:0, registered:false};
let peer;
host.on("connection", socket => {
  peer = socket;
  socket.on("message", bytes => {
    const msg = JSON.parse(bytes);
    if (msg.event === "registerPlugin") display.registered = true;
    if (msg.event === "setTitle") display.titles[msg.context] = msg.payload.title;
    if (msg.event === "setState") display.states[msg.context] = msg.payload.state;
    if (msg.event === "showAlert") display.alerts++;
  });
});
function emit(event, context = "key1") {
  peer.send(JSON.stringify({event, context, device:device.id, action:"org.gnexus.lighting.toggle",
    payload:{controller:"Keypad", coordinates:{column:context === "key1" ? 0 : 1, row:0}, settings:{}, state:0, isInMultiAction:false}}));
}
let child;
let stderr = "";
async function until(check, description) {
  const deadline = Date.now() + 5000;
  while (!check() && Date.now() < deadline && child.exitCode === null) await sleep(20);
  assert.ok(check(), `${description}: ${JSON.stringify(display)}, ${requests} lighting requests, ${stderr}`);
}
try {
  await copyFile(new URL("manifest.json", bundle), join(temp, "manifest.json"));
  child = spawn(process.execPath, ["--import", "data:text/javascript," + encodeURIComponent(preload),
    fileURLToPath(new URL("bin/plugin.mjs", bundle)), "-port", String(host.address().port),
    "-pluginUUID", info.plugin.uuid, "-registerEvent", "registerPlugin", "-info", JSON.stringify(info)],
  {cwd:temp, windowsHide:true, stdio:["ignore", "ignore", "pipe"]});
  child.stderr.on("data", bytes => { stderr += bytes; });
  await until(() => display.registered, "SDK registration");
  emit("willAppear");
  emit("willAppear","key2");
  const both = (title, state) => ["key1","key2"].every(id => display.titles[id] === title && display.states[id] === state);
  await until(() => both("G Nexus",0), "both keys read current selection");
  emit("keyDown");
  await until(() => both("SignalRGB",1), "first press");
  await sleep(1100);
  emit("keyUp");
  assert.equal(toggles,1);
  emit("keyDown","key2");
  emit("keyUp","key2");
  await until(() => both("G Nexus",0), "second press");
  assert.equal(toggles,2);
  Object.assign(lighting,{mode:"auto",signal_requested:true});
  await until(() => both("Auto\nSignalRGB",1), "external mode change");
  Object.assign(lighting,{mode:"signalrgb",streaming:false});
  await until(() => both("Waiting\nSignalRGB",1), "stream expired");
  lighting.enabled = false;
  emit("keyDown");
  emit("keyUp");
  await until(() => both("Bridge off",0) && display.alerts === 1, "disabled bridge");
  app.close();
  await until(() => both("G Nexus\noffline",0), "app closed");
  emit("willDisappear");
  emit("willDisappear","key2");
  console.log("Stream Deck bundle passed registration, two-key sync, press/release, Auto, stream loss, disabled bridge and offline checks.");
} finally {
  if (child && child.exitCode === null) {
    const stopped = once(child, "exit");
    child.kill();
    await stopped;
  }
  for (const socket of host.clients) socket.terminate();
  host.close();
  if (app.listening) app.close();
  await rm(temp, {recursive:true, force:true, maxRetries:3, retryDelay:100});
}
