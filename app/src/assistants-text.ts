// The words and numbers of the Assistants page that need no window: when an assistant ends, what its record says, and the
// settings text a person copies into another program. Nothing here touches the page, so it can be tested by itself.

export interface Assistant {
  id: string;
  name: string;
  folders: string[];
  expires: number;
  enabled: boolean;
  created: number;
}

export interface Entry {
  id: number;
  at: number;
  assistant: string;
  tool: string;
  asked: string;
  files: string[];
  note: string;
}

export type State = "on" | "off" | "ended";

/** Whole days still left, rounded up, so "ends in 1 day" is shown until the very end; 0 once it has ended. */
export function daysLeft(expires: number, now: number): number {
  return expires <= now ? 0 : Math.ceil((expires - now) / 86400);
}

export function stateOf(assistant: Pick<Assistant, "expires" | "enabled">, now: number): State {
  if (assistant.expires <= now) return "ended";
  return assistant.enabled ? "on" : "off";
}

/** The text another program is given to start the door for one assistant. Copied by the person, never written to a file here. */
export function settingsText(program: string, id: string, secret: string, name: string): string {
  const key = `effodio-${name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || id}`;
  return JSON.stringify(
    { mcpServers: { [key]: { command: program, args: ["mcp", "--assistant", id], env: { EFFODIO_ASSISTANT_SECRET: secret } } } },
    null,
    2,
  );
}

/** One line of the record: what was asked and how many files it got, or why it was turned away. */
export function entryParts(entry: Entry): { tool: string; asked: string; got: number; turnedAway: string } {
  const turnedAway = entry.note === "too many requests" || entry.note === "switched off or ended" ? entry.note : "";
  return { tool: entry.tool, asked: entry.asked, got: entry.files.length, turnedAway };
}

/** The log is shared by all assistants and names them; the record of one is what carries its name. */
export function recordOf(entries: Entry[], name: string): Entry[] {
  return entries.filter((entry) => entry.assistant === name);
}

/** The made-up end of the grant, before anything is pressed: the day it ends. */
export function endDate(now: number, days: number): number {
  return now + days * 86400;
}

/** The number of days typed, kept to what the door allows (1 to 365), or null when it is not a number. */
export function daysFrom(text: string): number | null {
  if (!/^\d{1,3}$/.test(text.trim())) return null;
  const n = Number(text);
  return n >= 1 && n <= 365 ? n : null;
}
