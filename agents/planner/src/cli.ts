#!/usr/bin/env node
import { createInterface } from "node:readline";
import { parseArgs, styleText } from "node:util";
import type { FxStreamLine, FxTurn } from "libfx";
import { createPlanner } from "./agent.ts";
import { createRenderer, PROMPT } from "./render.ts";
import { initPlanner } from "./state.ts";

const { values, positionals } = parseArgs({ options: { resume: { type: "string" } }, allowPositionals: true });

await initPlanner();
let sessionId = values.resume ?? "";
const agent = await createPlanner(() => sessionId);
if (!sessionId) sessionId = await agent.newSessionId();
const session = agent.session(sessionId);
const render = createRenderer(process.stdout);
render.session(sessionId, values.resume !== undefined);

let running = false;
async function show(turn: FxTurn) {
  running = true;
  for await (const event of turn) render.event(event);
  render.end(await turn.result);
  running = false;
}

const rl = createInterface({ input: process.stdin, output: process.stdout, prompt: styleText("cyan", PROMPT) });
rl.on("SIGINT", () => (running ? void session.cancel() : rl.close()));

/**
 * Redraws the session's history from its stream, and continues a turn a quit left open. Stops at the `idle`
 * line answering this resume, or at the end of the turn it continued.
 */
async function replay() {
  running = true;
  const { messageId: requestId } = await session.resume().accepted;
  const reader = session.stream(0).pipeThrough(new TextDecoderStream()).getReader();
  const continued = new Set<string>();
  let buffer = "";
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) throw new Error("The session stream ended before the resume was answered");
      const lines = (buffer + value).split("\n");
      buffer = lines.pop()!;
      for (const text of lines.filter(Boolean)) {
        const line = JSON.parse(text) as FxStreamLine;
        if (line.type === "idle") {
          if (line.requestId === requestId) return;
        } else if (line.type === "turn_start") {
          if (line.input) render.prompt(line.input, false);
        } else if (line.type === "turn_resume") {
          continued.add(line.messageId);
        } else if (line.type === "turn_end") {
          render.end(line);
          if (continued.has(line.messageId)) return;
        } else if (line.type !== "turn_yield") {
          render.event(line);
        }
      }
    }
  } finally {
    await reader.cancel();
    running = false;
  }
}

if (values.resume !== undefined) await replay();
if (positionals.length) {
  const text = positionals.join(" ");
  render.prompt(text, false);
  await show(session.prompt(text));
}

rl.prompt();
for await (const line of rl) {
  if (line.trim()) {
    render.prompt(line, true);
    await show(session.prompt(line));
  }
  rl.prompt();
}
render.exit(sessionId);
await agent.close();
