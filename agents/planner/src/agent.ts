import { createFxAgent, type FxAgent } from "libfx";
import { local } from "libfx/durable-local";
import { instructions } from "./instructions.ts";
import { SESSIONS_DIR } from "./paths.ts";
import { tools } from "./tools.ts";

/** OpenCode Go inference. Go models: https://opencode.ai/inference/go/v1/models */
export const MODEL = {
  baseUrl: "https://opencode.ai/inference/go/openai/v1",
  id: "deepseek-v4.1-flash",
  contextWindow: 1_000_000,
  maxOutputTokens: 384_000,
};

/** The planner agent. `sessionId` names the conversation to OpenCode for routing and prompt caching. */
export async function createPlanner(sessionId: () => string): Promise<FxAgent> {
  const apiKey = process.env.OPENCODE_API_KEY;
  if (!apiKey) throw new Error("OPENCODE_API_KEY is not set. Create a key at https://opencode.ai/console.");
  return createFxAgent({
    name: "planner",
    provider: {
      name: "opencode",
      baseUrl: MODEL.baseUrl,
      models: {
        [MODEL.id]: { contextWindow: MODEL.contextWindow, maxOutputTokens: MODEL.maxOutputTokens, supportsToolUse: true, supportsVision: true },
      },
    },
    credentials: () => ({ apiKey }),
    model: MODEL.id,
    instructions: await instructions(),
    tools,
    durability: local({ dir: SESSIONS_DIR }),
    fetch: (url, init) => {
      const headers = new Headers(init.headers);
      headers.set("x-opencode-session", sessionId());
      headers.set("user-agent", "planner/0.1");
      return fetch(url, { ...init, headers });
    },
  });
}
