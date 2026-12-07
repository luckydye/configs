import { styleText } from "node:util";
import type { FxIdleResult, FxSessionTurnEvent, FxTurnResult } from "libfx";
import { renderLine, wrapText, type MarkdownState } from "./markdown.ts";

/** Blank columns on each side of everything the UI prints. */
const PAD = "  ";

/** What the input line starts with; `prompt()` redraws over it. */
export const PROMPT = `${PAD}› `;

export interface Screen {
  write(text: string): void;
  /** The terminal's width; undefined when the output is not a terminal, which turns wrapping off. */
  readonly columns?: number;
}

/** Renders a turn's events. The model's text is markdown, rendered line by line as each line completes. */
export function createRenderer(screen: Screen) {
  let lineStart = true;
  let pending = "";
  const markdown: MarkdownState = { fence: false };
  /** The width text wraps at: the terminal's, less the padding on both sides. */
  const width = () => (screen.columns ?? Infinity) - 2 * PAD.length;

  /** Writes text, starting every non-empty line with the left padding. */
  const write = (text: string) => {
    for (const part of text.split(/(\n)/)) {
      if (!part) continue;
      screen.write(lineStart && part !== "\n" ? `${PAD}${part}` : part);
      lineStart = part === "\n";
    }
  };
  const flush = () => {
    if (pending) write(renderLine(pending, markdown, width()));
    pending = "";
  };
  const line = (text: string) => {
    flush();
    write(`${lineStart ? "" : "\n"}${text}\n`);
  };

  return {
    /** Shows the human's message as a block. `echoed`: the terminal still shows it as typed, so erase that first. */
    prompt(text: string, echoed: boolean) {
      if (echoed && screen.columns) {
        const rows = Math.max(1, Math.ceil((PROMPT.length + text.length) / screen.columns));
        screen.write(`\x1b[${rows}A\r\x1b[J`);
        lineStart = true;
      }
      const block = wrapText(text, ["bold"], width(), "▌ ", "▌ ").replace(/^▌ /gm, styleText("cyan", "▌ "));
      write(`${lineStart ? "" : "\n"}${block}\n\n`);
    },
    event(event: FxSessionTurnEvent) {
      if (event.type === "text_delta") {
        const lines = (pending + event.delta).split("\n");
        pending = lines.pop()!;
        for (const text of lines) write(`${renderLine(text, markdown, width())}\n`);
      }
      if (event.type === "tool_start") line(styleText("dim", `  ◆ ${event.name}${summarize(event.input)}`));
      if (event.type === "tool_end" && event.isError) {
        line(styleText("red", `  ✗ ${event.name}: ${(event.content ?? "").split("\n")[0]}`));
      }
    },
    end(result: FxTurnResult | FxIdleResult) {
      flush();
      markdown.fence = false;
      if (result.stopReason === "idle") return;
      if (result.stopReason !== "end_turn") line(styleText("yellow", `  ■ ${result.stopReason}${"error" in result && result.error ? `: ${result.error.message}` : ""}`));
      const { inputTokens, outputTokens, cacheReadTokens } = result.usage ?? {};
      if (inputTokens !== undefined) {
        line(styleText("dim", `  ${inputTokens} in · ${cacheReadTokens ?? 0} cached · ${outputTokens ?? 0} out`));
      }
      write(lineStart ? "\n" : "\n\n");
    },
    /** Called with the cursor still on the input line, after `PROMPT`. */
    exit(id: string) {
      write(`\n${styleText("dim", `Resume with: planner --resume ${id}`)}\n`);
    },
    session(id: string, resumed: boolean) {
      line(styleText("dim", `${resumed ? "Resumed" : "New"} session ${id} · resume with: planner --resume ${id}`));
      write("\n");
    },
  };
}

/** One line of a tool's input: its scalar values, shortened. */
function summarize(input: unknown): string {
  if (!input || typeof input !== "object") return "";
  const values = Object.values(input).map((value) => (typeof value === "object" ? JSON.stringify(value) : String(value)));
  const text = values.join(" ").replace(/\s+/g, " ");
  return text ? ` ${text.length > 90 ? `${text.slice(0, 89)}…` : text}` : "";
}
