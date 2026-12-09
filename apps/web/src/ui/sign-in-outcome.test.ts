import assert from "node:assert/strict";
import test from "node:test";
import { AGENT_SIGNING_IN, AGENTS_EVERY_STATE, SIGN_IN_METHODS } from "../gallery/settings-fixtures.ts";
import type { SignInReply } from "../settings-api.ts";
import { isSignInOver, linkHost, signInEffect, signInStep, type SignInAsk, type SignInEffect } from "./sign-in-outcome.ts";

const reply = (sign_in: SignInReply["sign_in"], reason: string | null = null): SignInReply => ({ agent: { reason: reason === null ? null : { message: reason } }, sign_in, methods: [...SIGN_IN_METHODS] });

const EFFECTS: readonly { outcome: string; reply: SignInReply; effect: SignInEffect }[] = [
  { outcome: "signed_in", reply: reply({ outcome: "signed_in" }), effect: { ask: null, terminalId: null } },
  { outcome: "terminal_started", reply: reply({ outcome: "terminal_started", session_id: "agent-sign-in-7c1e" }), effect: { ask: null, terminalId: "agent-sign-in-7c1e" } },
  { outcome: "choose_method", reply: reply({ outcome: "choose_method" }), effect: { ask: { kind: "choose", methods: SIGN_IN_METHODS }, terminalId: null } },
  { outcome: "not_signed_in", reply: reply({ outcome: "not_signed_in" }, "the code expired"), effect: { ask: { kind: "refused", reason: "the code expired" }, terminalId: null } },
  { outcome: "not_signed_in with no words", reply: reply({ outcome: "not_signed_in" }, "  "), effect: { ask: { kind: "refused", reason: null }, terminalId: null } },
  { outcome: "not_signed_in with no reason", reply: reply({ outcome: "not_signed_in" }), effect: { ask: { kind: "refused", reason: null }, terminalId: null } },
];

for (const { outcome, reply, effect } of EFFECTS) {
  test(`a ${outcome} reply leaves ${effect.terminalId ? "a terminal to open" : effect.ask ? `a ${effect.ask.kind} step` : "nothing to do"}`, () => {
    assert.deepEqual(signInEffect(reply), effect);
  });
}

const [READY_AGENT, , WAITING_AGENT] = AGENTS_EVERY_STATE;
const CHOOSE: SignInAsk = { kind: "choose", methods: SIGN_IN_METHODS };
const REFUSED: SignInAsk = { kind: "refused", reason: "the code expired" };

const STEPS = [
  { name: "an open login terminal the engine reports", agent: AGENT_SIGNING_IN, ask: undefined, step: { kind: "pending", sessionId: "agent-sign-in-gallery" } },
  { name: "the engine's open terminal over what the last press left", agent: AGENT_SIGNING_IN, ask: REFUSED, step: { kind: "pending", sessionId: "agent-sign-in-gallery" } },
  { name: "the methods to choose from", agent: WAITING_AGENT, ask: CHOOSE, step: CHOOSE },
  { name: "the reason a sign-in was refused", agent: WAITING_AGENT, ask: REFUSED, step: REFUSED },
  { name: "nothing before the first press", agent: WAITING_AGENT, ask: undefined, step: null },
  { name: "nothing once the agent is ready", agent: READY_AGENT, ask: CHOOSE, step: null },
] as const;

for (const { name, agent, ask, step } of STEPS) {
  test(`an agent's sign-in step shows ${name}`, () => {
    assert.deepEqual(signInStep(agent, ask), step);
  });
}

const PENDING = AGENT_SIGNING_IN.sign_in;
const OVER = [
  { name: "the terminal is open and the agent still waits", status: { state: "needs_sign_in", sign_in: PENDING }, isOver: false },
  { name: "the agent reports ready before its terminal is closed", status: { state: "ready", sign_in: PENDING }, isOver: true },
  { name: "the terminal closed without a sign-in", status: { state: "needs_sign_in", sign_in: null }, isOver: true },
  { name: "the terminal closed and the agent is ready", status: { state: "ready", sign_in: null }, isOver: true },
] as const;

for (const { name, status, isOver } of OVER) {
  test(`a pending sign-in is ${isOver ? "" : "not "}over when ${name}`, () => {
    assert.equal(isSignInOver(status), isOver);
  });
}

const HOSTS: readonly [string, string][] = [
  ["https://login.example.test/device?code=WXYZ-1234", "login.example.test"],
  ["https://login.example.test:8443/device", "login.example.test:8443"],
  ["https://LOGIN.Example.test/", "login.example.test"],
  ["https://bücher.example.test/login", "xn--bcher-kva.example.test"],
  ["https://login.example.test.evil.example/device", "login.example.test.evil.example"],
];

for (const [url, host] of HOSTS) {
  test(`the link ${url} is shown by its host ${host}`, () => {
    assert.equal(linkHost(url), host);
  });
}
