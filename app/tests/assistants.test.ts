import assert from "node:assert/strict";
import test from "node:test";
import { daysFrom, daysLeft, entryParts, recordOf, settingsText, stateOf, type Entry } from "../src/assistants-text.ts";

const DAY = 86400;

test("the days left count up to the end and are zero after it", () => {
  assert.equal(daysLeft(1000 + DAY * 3, 1000), 3);
  assert.equal(daysLeft(1000 + 60, 1000), 1, "an hour before the end it still says one day");
  assert.equal(daysLeft(1000, 1000), 0);
  assert.equal(daysLeft(900, 1000), 0);
});

test("an ended assistant is ended even if its switch is on", () => {
  assert.equal(stateOf({ expires: 900, enabled: true }, 1000), "ended");
  assert.equal(stateOf({ expires: 2000, enabled: false }, 1000), "off");
  assert.equal(stateOf({ expires: 2000, enabled: true }, 1000), "on");
});

test("the settings text names the program, the assistant and the secret as data, even for odd names and paths", () => {
  const text = settingsText("C:\\Program Files\\Effodio\\effodio-helper.exe", "ab12cd34", "not-a-real-key", "Anna's \"notes\" reader");
  const parsed = JSON.parse(text);
  const [key, server] = Object.entries(parsed.mcpServers)[0] as [string, { command: string; args: string[]; env: Record<string, string> }];
  assert.match(key, /^effodio-[a-z0-9-]+$/);
  assert.equal(server.command, "C:\\Program Files\\Effodio\\effodio-helper.exe");
  assert.deepEqual(server.args, ["mcp", "--assistant", "ab12cd34"]);
  assert.deepEqual(server.env, { EFFODIO_ASSISTANT_SECRET: "not-a-real-key" });
  assert.equal(JSON.parse(settingsText("p", "ab12cd34", "k", "日本語")).mcpServers["effodio-ab12cd34"].args[2], "ab12cd34", "a name without letters falls back to the id");
});

test("a record line says how many files were given, and a turned-away request says why", () => {
  const entry = (over: Partial<Entry>): Entry => ({ id: 1, at: 0, assistant: "Reader", tool: "search", asked: "tax", files: [], note: "", ...over });
  assert.deepEqual(entryParts(entry({ files: ["a", "b"] })), { tool: "search", asked: "tax", got: 2, turnedAway: "" });
  assert.equal(entryParts(entry({ note: "switched off or ended" })).turnedAway, "switched off or ended");
  assert.equal(recordOf([entry({}), entry({ assistant: "Other" })], "Reader").length, 1);
});

test("the days typed must be a whole number from 1 to 365", () => {
  assert.equal(daysFrom("7"), 7);
  assert.equal(daysFrom(" 365 "), 365);
  for (const bad of ["", "0", "366", "-3", "1.5", "abc", "1e2", "9999"]) assert.equal(daysFrom(bad), null, bad);
});
