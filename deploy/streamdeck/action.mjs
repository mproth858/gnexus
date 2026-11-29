import streamDeck, { SingletonAction } from "@elgato/streamdeck";
import { createConnection } from "node:net";

function command(word) {
  return new Promise((resolve, reject) => {
    const socket = createConnection({ host: "127.0.0.1", port: 19739 });
    let reply = "";
    socket.setEncoding("utf8");
    socket.setTimeout(1500, () => socket.destroy(new Error("G Nexus timed out")));
    socket.on("error", reject);
    socket.on("connect", () => socket.write(`GNEXUS-LIGHTING/1 ${word}\n`));
    socket.on("data", chunk => {
      reply += chunk;
      if (reply.length > 1024) socket.destroy(new Error("Invalid lighting reply"));
    });
    socket.on("end", () => resolve(reply.trim()));
  });
}

async function readDisplay() {
  try {
    const reply = await command("status");
    if (!reply.startsWith("{")) return [0, "Update\nG Nexus"];
    const status = JSON.parse(reply);
    if (!status.enabled) return [0, "Bridge off"];
    const active = status.signal_requested && status.streaming;
    if (status.mode === "auto") return [Number(active), active ? "Auto\nSignalRGB" : "Auto\nG Nexus"];
    if (status.mode === "signalrgb") return [1, active ? "SignalRGB" : "Waiting\nSignalRGB"];
    return [0, "G Nexus"];
  } catch {
    return [0, "G Nexus\noffline"];
  }
}

class ToggleLighting extends SingletonAction {
  manifestId = "org.gnexus.lighting.toggle";
  keys = new Map();
  work = Promise.resolve();
  pending = 0;
  timer;

  // Keep rapid key presses ordered and never retry an ambiguous toggle.
  enqueue(task) {
    this.pending++;
    this.work = this.work.then(task).catch(error => streamDeck.logger.warn(String(error)))
      .finally(() => { this.pending--; });
  }
  async refresh() {
    const [state, title] = await readDisplay();
    for (const key of this.keys.values()) {
      if (key.title === title && key.state === state) continue;
      await key.action.setState(state);
      await key.action.setTitle(title);
      key.title = title;
      key.state = state;
    }
  }
  onWillAppear({action}) {
    this.keys.set(action.id, {action});
    this.enqueue(() => this.refresh());
    this.timer ??= setInterval(() => {
      if (!this.pending) this.enqueue(() => this.refresh());
    }, 1000);
  }
  onWillDisappear({action}) {
    this.keys.delete(action.id);
    if (!this.keys.size) {
      clearInterval(this.timer);
      this.timer = undefined;
    }
  }
  onKeyDown({action}) {
    this.enqueue(async () => {
      try {
        const reply = await command("toggle");
        if (reply !== "OK") throw new Error(reply);
      } catch {
        await action.showAlert();
      }
      await this.refresh();
    });
  }
}
streamDeck.actions.registerAction(new ToggleLighting());
streamDeck.connect();
