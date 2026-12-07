import { styleText } from "node:util";

type Format = Parameters<typeof styleText>[0] & string;

interface Span {
  text: string;
  formats: Format[];
}

/** Whether the line being rendered sits inside a ``` code block. */
export interface MarkdownState {
  fence: boolean;
}

const INLINE = /(`[^`]+`)|(\*\*[^*]+\*\*)|(\*[^*\s][^*]*\*|(?<!\w)_[^_\s][^_]*_(?!\w))|(\[[^\]]+\]\([^)\s]+\))/g;

/** Splits text into spans by inline markdown: `code`, **bold**, *italic*, [links](url). */
function spans(text: string, formats: Format[] = []): Span[] {
  const out: Span[] = [];
  let last = 0;
  for (const match of text.matchAll(INLINE)) {
    if (match.index > last) out.push({ text: text.slice(last, match.index), formats });
    const [token, code, bold, italic] = match;
    if (code) out.push({ text: code.slice(1, -1), formats: [...formats, "cyan"] });
    else if (bold) out.push(...spans(bold.slice(2, -2), [...formats, "bold"]));
    else if (italic) out.push(...spans(italic.slice(1, -1), [...formats, "italic"]));
    else {
      const [, label, url] = /^\[([^\]]+)\]\((.+)\)$/.exec(token)!;
      out.push({ text: label, formats: [...formats, "underline"] }, { text: ` (${url})`, formats: [...formats, "dim"] });
    }
    last = match.index + token.length;
  }
  if (last < text.length) out.push({ text: text.slice(last), formats });
  return out;
}

function styled(text: string, formats: Format[]): string {
  return formats.length ? styleText(formats, text) : text;
}

/** Word-wraps spans to `width` columns. `first` prefixes the first line, `rest` every following one. */
function wrap(parts: Span[], width: number, first: string, rest: string): string {
  const lines: string[] = [];
  let line = first;
  let length = first.length;
  let indent = first.length;
  let space = "";
  for (const part of parts) {
    for (const token of part.text.split(/( +)/)) {
      if (!token) continue;
      if (token.startsWith(" ")) {
        if (length > indent) space = token;
        continue;
      }
      if (length > indent && length + space.length + token.length > width) {
        lines.push(line);
        line = rest;
        length = indent = rest.length;
        space = "";
      }
      line += space + styled(token, part.formats);
      length += space.length + token.length;
      space = "";
    }
  }
  lines.push(line);
  return lines.join("\n");
}

/** Word-wraps plain text in one style, for text that is not markdown. */
export function wrapText(text: string, formats: Format[], width: number, first: string, rest: string): string {
  return text
    .split("\n")
    .map((line, index) => wrap([{ text: line, formats }], width, index ? rest : first, rest))
    .join("\n");
}

/** Renders one line of markdown for a terminal `width` columns wide. Updates `state` at code fences. */
export function renderLine(line: string, state: MarkdownState, width: number): string {
  if (/^\s*```/.test(line)) {
    state.fence = !state.fence;
    return styleText("dim", line.trim());
  }
  if (state.fence) return styleText("cyan", line);
  if (/^\s*\|/.test(line)) return spans(line).map((part) => styled(part.text, part.formats)).join("");
  if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) return styleText("dim", "─".repeat(Math.min(width, 80)));

  const heading = /^(#{1,6})\s+(.*)$/.exec(line);
  if (heading) return wrap(spans(heading[2], heading[1].length === 1 ? ["bold", "underline"] : ["bold"]), width, "", "");

  const quote = /^>\s?(.*)$/.exec(line);
  if (quote) return wrap(spans(quote[1], ["dim"]), width, "│ ", "│ ").replace(/^│ /gm, styleText("dim", "│ "));

  const item = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/.exec(line);
  if (item) {
    const marker = /^[-*+]$/.test(item[2]) ? "•" : item[2];
    const first = `${item[1]}${marker} `;
    return wrap(spans(item[3]), width, first, " ".repeat(first.length));
  }

  return wrap(spans(line), width, "", "");
}
