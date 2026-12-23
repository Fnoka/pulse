// Essai du relais sur le moteur de Cloudflare, en local : node essais/relais.test.mjs
// Ou de celui qui est en ligne : node essais/relais.test.mjs pulse-relais.pulse-amis.workers.dev
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { randomBytes, webcrypto as crypto } from "node:crypto";

const PORT = 8797;
const ONLINE = process.argv[2];
const HOST = ONLINE ?? `127.0.0.1:${PORT}`;
const [HTTP, WS] = ONLINE ? ["https", "wss"] : ["http", "ws"];
const store = mkdtempSync(join(tmpdir(), "relais-"));
const server = ONLINE ? null : spawn("npx", ["wrangler", "dev", "--port", String(PORT), "--ip", "127.0.0.1", "--persist-to", store], { stdio: ["ignore", "pipe", "pipe"], detached: true, env: { ...process.env, WRANGLER_SEND_METRICS: "false", CI: "1" } });
let log = "";
for (const s of server ? [server.stdout, server.stderr] : []) s.on("data", (d) => (log += d));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
/** Le temps que tout ce qui doit arriver soit arrivé. */
const settle = () => wait(ONLINE ? 1500 : 300);
const b64 = (b) => Buffer.from(b).toString("base64url");
const lookup = () => b64(randomBytes(32));

class Client {
  static async make() {
    const c = new Client();
    c.keys = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
    c.id = b64(await crypto.subtle.exportKey("raw", c.keys.publicKey));
    return c;
  }
  async connect({ host = HOST, forge = false } = {}) {
    this.inbox = [];
    this.replies = new Map();
    this.closed = null;
    this.ws = new WebSocket(`${WS}://${HOST}/ws`);
    this.ws.addEventListener("close", (e) => (this.closed = e.code));
    let greet, ready;
    const hello = new Promise((r) => (greet = r));
    this.isReady = new Promise((r) => (ready = r));
    this.ws.addEventListener("message", (e) => {
      if (e.data === "pong") return (this.pong = true);
      const m = JSON.parse(e.data);
      if (m.t === "hello") greet(m.nonce);
      else if (m.t === "ready") ready(true);
      else if (m.t === "ok" || m.t === "error") this.replies.get(m.ref)?.(m);
      else this.inbox.push(m);
    });
    const nonce = await hello;
    const sig = await crypto.subtle.sign({ name: "Ed25519" }, forge ? (await Client.make()).keys.privateKey : this.keys.privateKey, new TextEncoder().encode(`pulse-relais-1|${host}|${nonce}`));
    this.ws.send(JSON.stringify({ t: "auth", id: this.id, sig: b64(sig) }));
    await Promise.race([this.isReady, wait(ONLINE ? 4000 : 1500)]);
    return this;
  }
  ask(t, more = {}) {
    const ref = b64(randomBytes(6));
    return new Promise((r) => {
      this.replies.set(ref, r);
      this.ws.send(JSON.stringify({ t, ref, ...more }));
    });
  }
  async next(kind) {
    for (let i = 0; i < 60; i++) {
      const k = this.inbox.findIndex((m) => m.t === kind);
      if (k >= 0) return this.inbox.splice(k, 1)[0];
      await wait(50);
    }
    throw new Error(`rien reçu : ${kind}`);
  }
  async leave() {
    this.ws.close();
    await settle();
  }
}
const ok = async (p) => assert.equal((await p).t, "ok");
const no = async (p, why) => {
  const r = await p;
  assert.equal(r.t, "error", JSON.stringify(r));
  assert.match(r.why, why);
};

const steps = {
  async "seul un WebSocket identifié est accepté"() {
    assert.equal((await fetch(`${HTTP}://${HOST}/`)).status, 200);
    assert.equal((await fetch(`${HTTP}://${HOST}/autre`)).status, 404);
    assert.equal((await fetch(`${HTTP}://${HOST}/ws`)).status, 426);
    const a = await (await Client.make()).connect({ forge: true });
    assert.equal(a.closed, 4001, "signature d'un autre");
    const b = await (await Client.make()).connect({ host: "autre.serveur" });
    assert.equal(b.closed, 4001, "signature faite pour un autre serveur");
  },
  async "ajout, messages, accusés, fin"() {
    const [a, b, c] = await Promise.all([1, 2, 3].map(async () => (await Client.make()).connect()));
    const code = lookup();
    // Sans être amis, rien ne passe.
    await no(b.ask("send", { to: a.id, id: "message-1", body: "x" }), /plus amis/);
    await ok(a.ask("invite", { lookup: code, card: "carte-de-a" }));
    await no(a.ask("redeem", { lookup: code, card: "moi" }), /propre code/);
    await no(b.ask("redeem", { lookup: lookup(), card: "x" }), /code inconnu/);
    const r = await b.ask("redeem", { lookup: code, card: "carte-de-b" });
    assert.deepEqual([r.owner, r.card], [a.id, "carte-de-a"]);
    // Réponse perdue : la même personne peut redemander, une autre non.
    assert.equal((await b.ask("redeem", { lookup: code, card: "carte-de-b" })).card, "carte-de-a");
    await no(c.ask("redeem", { lookup: code, card: "x" }), /code inconnu/);
    const q = await a.next("request");
    assert.deepEqual([q.from, q.body, q.ref], [b.id, "carte-de-b", code]);
    await ok(a.ask("ack", { seqs: [q.seq] }));
    // Le visiteur ne peut pas s'accepter lui-même, ni un tiers.
    await no(b.ask("accept", { id: a.id }), /périmée/);
    await no(c.ask("accept", { id: b.id }), /périmée/);
    await no(b.ask("send", { to: a.id, id: "message-1", body: "x" }), /plus amis/);
    await ok(a.ask("accept", { id: b.id }));
    const yes = await b.next("accepted");
    assert.equal(yes.from, a.id);
    await ok(b.ask("ack", { seqs: [yes.seq] }));
    // Le code ne sert qu'une fois.
    await no(c.ask("redeem", { lookup: code, card: "x" }), /code inconnu/);

    await ok(b.ask("send", { to: a.id, id: "message-1", body: "chiffre" }));
    const m = await a.next("message");
    assert.deepEqual([m.from, m.ref, m.body], [b.id, "message-1", "chiffre"]);
    // Un tiers ne peut pas effacer le courrier d'un autre.
    await ok(c.ask("ack", { seqs: [m.seq] }));
    await ok(a.ask("ack", { seqs: [m.seq] }));
    assert.equal((await b.next("delivered")).ref, "message-1");

    // Destinataire absent : gardé, dans l'ordre, une seule fois malgré un renvoi.
    await a.leave();
    for (const id of ["message-2", "message-3", "message-2"]) await ok(b.ask("send", { to: a.id, id, body: id }));
    await a.connect();
    assert.deepEqual([(await a.next("message")).ref, (await a.next("message")).ref], ["message-2", "message-3"]);
    await settle();
    assert.equal(a.inbox.length, 0);
    // Non confirmés : renvoyés à la connexion suivante, qui remplace l'ancienne.
    const old = a.ws;
    await a.connect();
    await settle();
    assert.equal(old.readyState, 3);
    assert.equal(a.inbox.length, 2);
    a.ws.send("ping");
    await settle();
    assert.ok(a.pong);

    await ok(a.ask("remove", { id: b.id }));
    assert.equal((await b.next("removed")).from, a.id);
    await no(b.ask("send", { to: a.id, id: "message-4", body: "x" }), /plus amis/);
    await Promise.all([a, b, c].map((x) => ok(x.ask("forget"))));
    await Promise.all([a, b, c].map((x) => x.leave()));
  },
  async "limites et oubli"() {
    const [a, b] = await Promise.all([1, 2].map(async () => (await Client.make()).connect()));
    for (let i = 0; i < 5; i++) await ok(a.ask("invite", { lookup: lookup(), card: "x" }));
    await no(a.ask("invite", { lookup: lookup(), card: "x" }), /trop d'invitations/);
    const code = lookup();
    await ok(b.ask("invite", { lookup: code, card: "x" }));
    await a.ask("redeem", { lookup: code, card: "y" });
    await b.next("request");
    await ok(b.ask("accept", { id: a.id }));
    await no(a.ask("send", { to: b.id, id: "message-1", body: "x".repeat(16_001) }), /illisible/);
    await no(a.ask("autre"), /inconnue/);
    await ok(a.ask("forget"));
    assert.equal((await b.next("removed")).from, a.id);
    await no(b.ask("send", { to: a.id, id: "message-1", body: "x" }), /plus amis/);
    await ok(b.ask("forget"));
    // Rafale : freinée, sans couper la connexion.
    const all = await Promise.all(Array.from({ length: 90 }, () => a.ask("cancel", { lookup: code })));
    assert.ok(all.some((r) => /trop de demandes/.test(r.why ?? "")));
    a.ws.send("x".repeat(30_000));
    await settle();
    assert.equal(a.closed, 4002);
  },
};

let failed = 0;
try {
  for (let i = 0; ; i++) {
    if (await fetch(`${HTTP}://${HOST}/`).then((r) => r.ok, () => false)) break;
    if (i > 120) throw new Error("le relais ne répond pas");
    await wait(500);
  }
  for (const [name, run] of Object.entries(steps)) {
    try {
      await run();
      console.log("ok  ", name);
    } catch (e) {
      failed++;
      console.log("ÉCHEC", name, "\n", e);
    }
  }
} catch (e) {
  failed++;
  console.log(String(e));
} finally {
  try {
    if (server) process.kill(-server.pid);
  } catch {
    server.kill();
  }
  if (failed) console.log(log.slice(-3000));
  rmSync(store, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
