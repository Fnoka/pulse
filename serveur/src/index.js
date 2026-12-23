/**
 * Relais des messages de Pulse (Cloudflare Workers + Durable Object).
 *
 * Il ne voit que des enveloppes chiffrées : l'échange des clés se fait entre les deux Pulse, avec un
 * code que le serveur ne connaît pas. Il retient qui est ami avec qui, et garde ce qui attend un
 * destinataire absent. Rien d'autre : ni nom, ni texte, ni adresse IP.
 *
 * Tout passe par un WebSocket. Le serveur envoie un défi, le client le signe avec sa clé Ed25519 :
 * la clé publique est l'identifiant, il n'y a ni compte ni mot de passe.
 */
import { DurableObject } from "cloudflare:workers";

const DAY = 86_400_000;
const LIMITS = {
  frame: 24_000, // octets par message reçu
  body: 16_000, // enveloppe d'un message
  card: 2_000, // carte de visite chiffrée d'une invitation
  invites: 5, // invitations en cours par personne
  allInvites: 5_000,
  friends: 50,
  waiting: 500, // en attente, par couple d'amis
  sockets: 500,
  burst: 40, // demandes par tranche de 10 s
};
const KEEP = { invite: DAY, event: 30 * DAY, pending: 7 * DAY };
/** Une connexion qui ne s'identifie pas est fermée. */
const GREET = 20_000;

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    if (pathname === "/") return new Response("Pulse : relais des messages. Les messages y sont chiffrés de bout en bout.\n");
    if (pathname !== "/ws") return new Response("Introuvable\n", { status: 404 });
    if (request.headers.get("Upgrade") !== "websocket") return new Response("WebSocket attendu\n", { status: 426 });
    // Les navigateurs annoncent leur origine ; Pulse, non. Aucun site web n'a de raison de se connecter.
    if (request.headers.get("Origin")) return new Response("Refusé\n", { status: 403 });
    return env.RELAIS.get(env.RELAIS.idFromName("principal")).fetch(request);
  },
};

const text = (v, max) => typeof v === "string" && v.length > 0 && v.length <= max;
const token = (v, min, max) => typeof v === "string" && v.length >= min && v.length <= max && /^[A-Za-z0-9_-]+$/.test(v);
const bytes = (b64) => Uint8Array.from(atob(b64.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
const base64 = (b) => btoa(String.fromCharCode(...b)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

/** Refus expliqué au client. */
class Refus extends Error {}

export class Relais extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    this.rates = new Map();
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS links (a TEXT NOT NULL, b TEXT NOT NULL, PRIMARY KEY (a, b)) WITHOUT ROWID;
      CREATE TABLE IF NOT EXISTS invites (lookup TEXT PRIMARY KEY, owner TEXT NOT NULL, card TEXT NOT NULL, guest TEXT, at INTEGER NOT NULL) WITHOUT ROWID;
      CREATE TABLE IF NOT EXISTS pending (owner TEXT NOT NULL, guest TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (owner, guest)) WITHOUT ROWID;
      CREATE TABLE IF NOT EXISTS events (seq INTEGER PRIMARY KEY AUTOINCREMENT, dest TEXT NOT NULL, kind TEXT NOT NULL, sender TEXT NOT NULL, ref TEXT NOT NULL DEFAULT '', body TEXT NOT NULL DEFAULT '', at INTEGER NOT NULL);
      CREATE INDEX IF NOT EXISTS events_dest ON events (dest, seq);
      CREATE UNIQUE INDEX IF NOT EXISTS events_once ON events (dest, sender, kind, ref);
    `);
    // Le maintien de la connexion ne réveille pas l'objet : il ne coûte rien.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  rows(query, ...args) {
    return this.sql.exec(query, ...args).toArray();
  }
  count(query, ...args) {
    return Number(Object.values(this.sql.exec(query, ...args).one())[0]);
  }

  async fetch(request) {
    if (this.ctx.getWebSockets().length >= LIMITS.sockets) return new Response("Complet\n", { status: 503 });
    const { 0: client, 1: server } = new WebSocketPair();
    this.ctx.acceptWebSocket(server);
    const nonce = base64(crypto.getRandomValues(new Uint8Array(32)));
    server.serializeAttachment({ nonce, host: new URL(request.url).host, since: Date.now() });
    server.send(JSON.stringify({ t: "hello", nonce }));
    await this.wakeIn(GREET);
    return new Response(null, { status: 101, webSocket: client });
  }

  async wakeIn(ms) {
    const at = Date.now() + ms;
    const next = await this.ctx.storage.getAlarm();
    if (next === null || next > at) await this.ctx.storage.setAlarm(at);
  }

  /** Ménage : connexions muettes, invitations périmées, messages jamais réclamés. */
  async alarm() {
    const now = Date.now();
    let silent = false;
    for (const ws of this.ctx.getWebSockets()) {
      const s = ws.deserializeAttachment();
      if (s?.id) continue;
      if (now - (s?.since ?? 0) >= GREET) ws.close(4000, "sans identification");
      else silent = true;
    }
    this.sql.exec("DELETE FROM invites WHERE at < ?", now - KEEP.invite);
    this.sql.exec("DELETE FROM pending WHERE at < ?", now - KEEP.pending);
    this.sql.exec("DELETE FROM events WHERE at < ?", now - KEEP.event);
    this.rates.clear();
    const left = this.count("SELECT (SELECT COUNT(*) FROM invites) + (SELECT COUNT(*) FROM pending) + (SELECT COUNT(*) FROM events)");
    if (silent) await this.ctx.storage.setAlarm(now + GREET);
    else if (left > 0) await this.ctx.storage.setAlarm(now + DAY / 4);
  }

  async webSocketMessage(ws, raw) {
    if (typeof raw !== "string" || raw.length > LIMITS.frame) return ws.close(4002, "trop gros");
    const state = ws.deserializeAttachment();
    let m;
    try {
      m = JSON.parse(raw);
    } catch {
      return ws.close(4003, "illisible");
    }
    if (!m || typeof m !== "object") return ws.close(4003, "illisible");
    if (!state?.id) return this.identify(ws, state, m);
    const ref = text(m.ref, 60) ? m.ref : undefined;
    try {
      if (!this.allowed(state.id)) throw new Refus("trop de demandes");
      const reply = this.handle(state.id, m);
      ws.send(JSON.stringify({ t: "ok", ref, ...reply }));
    } catch (e) {
      if (!(e instanceof Refus)) console.error("demande", m.t, String(e));
      ws.send(JSON.stringify({ t: "error", ref, why: e instanceof Refus ? e.message : "erreur du serveur" }));
    }
    await this.wakeIn(DAY / 4);
  }

  webSocketClose(ws, code) {
    try {
      ws.close(code === 1005 || code === 1006 ? 1000 : code);
    } catch {
      /* déjà fermée */
    }
  }
  webSocketError() {}

  async identify(ws, state, m) {
    if (m.t !== "auth" || !token(m.id, 43, 43) || !token(m.sig, 86, 86)) return ws.close(4001, "identification attendue");
    try {
      const key = await crypto.subtle.importKey("raw", bytes(m.id), { name: "Ed25519" }, false, ["verify"]);
      // L'adresse du serveur est signée : une réponse obtenue ailleurs ne sert pas ici.
      const signed = new TextEncoder().encode(`pulse-relais-1|${state.host}|${state.nonce}`);
      if (!(await crypto.subtle.verify({ name: "Ed25519" }, key, bytes(m.sig), signed))) return ws.close(4001, "signature refusée");
    } catch {
      return ws.close(4001, "signature refusée");
    }
    // Une seule connexion par personne : la nouvelle remplace l'ancienne, souvent morte.
    for (const other of this.sockets(m.id)) other.close(4004, "remplacée");
    ws.serializeAttachment({ id: m.id });
    ws.send(JSON.stringify({ t: "ready" }));
    for (const e of this.rows("SELECT * FROM events WHERE dest = ? ORDER BY seq LIMIT 1000", m.id)) ws.send(envelope(e));
  }

  sockets(id) {
    return this.ctx.getWebSockets().filter((w) => w.deserializeAttachment()?.id === id);
  }

  allowed(id) {
    const slot = Math.floor(Date.now() / 10_000);
    const r = this.rates.get(id);
    const n = r && r.slot === slot ? r.n + 1 : 1;
    this.rates.set(id, { slot, n });
    return n <= LIMITS.burst;
  }

  linked(a, b) {
    return this.count("SELECT COUNT(*) FROM links WHERE a = ? AND b = ?", a, b) > 0;
  }

  /** Range un événement pour quelqu'un, et le remet tout de suite s'il est connecté. */
  tell(dest, kind, sender, ref = "", body = "") {
    this.sql.exec("INSERT OR IGNORE INTO events (dest, kind, sender, ref, body, at) VALUES (?, ?, ?, ?, ?, ?)", dest, kind, sender, ref, body, Date.now());
    const [e] = this.rows("SELECT * FROM events WHERE dest = ? AND sender = ? AND kind = ? AND ref = ?", dest, sender, kind, ref);
    for (const ws of this.sockets(dest)) {
      try {
        ws.send(envelope(e));
      } catch {
        /* il le recevra à sa prochaine connexion */
      }
    }
  }

  unlink(a, b) {
    this.sql.exec("DELETE FROM links WHERE (a = ? AND b = ?) OR (a = ? AND b = ?)", a, b, b, a);
    this.sql.exec("DELETE FROM pending WHERE (owner = ? AND guest = ?) OR (owner = ? AND guest = ?)", a, b, b, a);
    this.sql.exec("DELETE FROM events WHERE (dest = ? AND sender = ?) OR (dest = ? AND sender = ?)", a, b, b, a);
  }

  handle(me, m) {
    switch (m.t) {
      /** Nouvelle invitation : une carte chiffrée, rangée sous l'empreinte du code. */
      case "invite": {
        if (!token(m.lookup, 43, 43) || !text(m.card, LIMITS.card)) throw new Refus("invitation illisible");
        if (this.count("SELECT COUNT(*) FROM invites WHERE owner = ?", me) >= LIMITS.invites) throw new Refus("trop d'invitations en cours");
        if (this.count("SELECT COUNT(*) FROM invites") >= LIMITS.allInvites) throw new Refus("serveur complet");
        this.sql.exec("INSERT OR IGNORE INTO invites (lookup, owner, card, at) VALUES (?, ?, ?, ?)", m.lookup, me, m.card, Date.now());
        return {};
      }
      case "cancel":
        this.sql.exec("DELETE FROM invites WHERE lookup = ? AND owner = ?", String(m.lookup), me);
        return {};
      /** Le code a été tapé : chacun reçoit la carte de l'autre. Il reste à confirmer. */
      case "redeem": {
        if (!token(m.lookup, 43, 43) || !text(m.card, LIMITS.card)) throw new Refus("code inconnu");
        const [i] = this.rows("SELECT * FROM invites WHERE lookup = ? AND at >= ?", m.lookup, Date.now() - KEEP.invite);
        // La même réponse pour un code faux, périmé ou déjà pris.
        if (!i || (i.guest && i.guest !== me)) throw new Refus("code inconnu");
        if (i.owner === me) throw new Refus("votre propre code");
        if (this.linked(me, i.owner)) throw new Refus("déjà amis");
        for (const who of [me, i.owner]) if (this.count("SELECT COUNT(*) FROM links WHERE a = ?", who) >= LIMITS.friends) throw new Refus("trop d'amis");
        this.sql.exec("UPDATE invites SET guest = ? WHERE lookup = ?", me, m.lookup);
        this.sql.exec("INSERT OR REPLACE INTO pending (owner, guest, at) VALUES (?, ?, ?)", i.owner, me, Date.now());
        this.tell(i.owner, "request", me, m.lookup, m.card);
        return { owner: i.owner, card: i.card };
      }
      case "accept": {
        if (!token(m.id, 43, 43) || !this.rows("SELECT 1 FROM pending WHERE owner = ? AND guest = ?", me, m.id).length) throw new Refus("demande périmée");
        this.sql.exec("INSERT OR IGNORE INTO links (a, b) VALUES (?, ?), (?, ?)", me, m.id, m.id, me);
        this.sql.exec("DELETE FROM pending WHERE owner = ? AND guest = ?", me, m.id);
        this.sql.exec("DELETE FROM invites WHERE owner = ? AND guest = ?", me, m.id);
        this.tell(m.id, "accepted", me);
        return {};
      }
      /** Refus d'une demande, ou fin d'une amitié : les deux côtés sont prévenus et rien n'est gardé. */
      case "remove": {
        if (!token(m.id, 43, 43)) throw new Refus("ami inconnu");
        const known = this.linked(me, m.id) || this.count("SELECT COUNT(*) FROM pending WHERE (owner = ? AND guest = ?) OR (owner = ? AND guest = ?)", me, m.id, m.id, me) > 0;
        this.unlink(me, m.id);
        this.sql.exec("DELETE FROM invites WHERE owner = ? AND guest = ?", me, m.id);
        if (known) this.tell(m.id, "removed", me);
        return {};
      }
      case "send": {
        if (!token(m.to, 43, 43) || !token(m.id, 8, 40) || !text(m.body, LIMITS.body)) throw new Refus("message illisible");
        if (!this.linked(me, m.to)) throw new Refus("plus amis");
        if (this.count("SELECT COUNT(*) FROM events WHERE dest = ? AND sender = ?", m.to, me) >= LIMITS.waiting) throw new Refus("trop de messages en attente");
        this.tell(m.to, "message", me, m.id, m.body);
        return {};
      }
      /** Reçu et enregistré : effacé d'ici. L'expéditeur apprend que son message est arrivé. */
      case "ack": {
        for (const seq of Array.isArray(m.seqs) ? m.seqs.slice(0, 200) : []) {
          const [e] = this.rows("DELETE FROM events WHERE seq = ? AND dest = ? RETURNING kind, sender, ref", Number(seq) || 0, me);
          if (e?.kind === "message" && this.linked(me, e.sender)) this.tell(e.sender, "delivered", me, e.ref);
        }
        return {};
      }
      /** Départ : plus aucune trace. */
      case "forget":
        for (const { b } of this.rows("SELECT b FROM links WHERE a = ? UNION SELECT guest FROM pending WHERE owner = ? UNION SELECT owner FROM pending WHERE guest = ?", me, me, me)) {
          this.unlink(me, b);
          this.tell(b, "removed", me);
        }
        this.sql.exec("DELETE FROM invites WHERE owner = ? OR guest = ?", me, me);
        this.sql.exec("DELETE FROM events WHERE dest = ?", me);
        return {};
      default:
        throw new Refus("demande inconnue");
    }
  }
}

const envelope = (e) => JSON.stringify({ t: e.kind, seq: e.seq, from: e.sender, ref: e.ref || undefined, body: e.body || undefined, at: e.at });
