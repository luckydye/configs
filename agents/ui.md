# UI Design Commandments

Rules for the `fp` terminal UI and anything that should feel like it. The goal is calm density: the thing you came for first, one accent, and enough air to read it.

## 1. The primary label always wins.

The project name, file path, or commit subject gets the flexible width. Branch, counts, hashes, and dates adapt or disappear first. Never let metadata squeeze the thing someone is looking for.

Name the row after what the user is choosing, not after the object's schema.

## 2. The prompt is the list.

A filter and its list are one focusable element, not two. The filter starts focused; typing narrows, arrows move, Enter acts, Esc clears. Never make someone tab between typing and choosing.

If a list cannot be filtered, give it its own focus only when it is genuinely a different task.

## 3. Every panel is a flat, numbered section.

`[1] Projects`, `[2] Changes`, `[3] Diff`, `[4] Commits`. No boxes inside boxes. The section label is the only chrome, and it turns blue when that panel has focus.

Number panels by identity, not by whatever happens to be visible.

## 4. One accent color, and it means “here.”

Accent marks focus, selection, the current branch, the focused section label. Everything else is foreground or dim. Red, green, and yellow are reserved for errors, additions, and warnings.

A second accent is a bug in the hierarchy. Decoration earns no color.

## 5. Show, don’t ask.

The highlighted project already shows its changes, diff, and recent commits. No extra keystroke to preview, no modal to discover what a row contains. The useful context should be on screen before the user acts.

If someone has to open something to know what they are selecting, the list is incomplete.

## 6. Content over chrome.

No borders, no title bars, no permanent status boxes. Use blank lines, alignment, and truncation to create rhythm. The terminal background is part of the design.

Remove a border before adding a feature.

## 7. Respect the keyboard model.

Filtering stays focused; arrows navigate; Enter is the primary action; Esc backs out. Single-letter actions belong where text is not expected. The mouse is a bonus, never the plan.

Do not let a widget steal focus from the prompt just to give its list a keymap.

## 8. Make the common path instant; move slow work off-screen.

Render from cache immediately, rescan silently, release the terminal for git commands that may prompt, and let external apps connect in the background. Never block the prompt on something the user does not need to watch.

Startup shows the last known state, not a spinner, whenever that state is still useful.

## 9. Context defines the commands.

The palette lists only what applies to the focused panel and current selection: `stage notes.txt`, `checkout feature`, `pop stash@{0}`. Destructive actions ask first. No global dump of everything.

An action that cannot apply to the selection should not be in the list.

## 10. Keep a stable visual grammar.

Recent projects first, a rule after the 14-day boundary, consistent staged/unstaged badges, hashes before subjects, the same alignment at every width. Once a signal has a place and a shape, it keeps it across projects and terminal sizes.

Consistency is what lets density stay readable.

---

When in doubt: remove a border, add a blank line, and give the width to the name.

A change probably violates these if it adds a second focus stop for one list, a second accent color, or a box around something that could be a label.
