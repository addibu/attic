// OpenID Connect sign-in: authorization code with PKCE, state and nonce, and a verified ID token.
import { createHash, createPublicKey, randomBytes, verify } from "node:crypto";
import { fail, json, redirect, serve, store } from "./attic.mjs";

const conf = store("config", { issuer: "", clientId: "", clientSecret: "", origin: "" });
/** `sub` never changes at the company; the name can. sub → Attic account. */
const people = store("people");
/** Sign-ins in progress, by `state`. */
const pending = new Map();
const random = () => randomBytes(32).toString("base64url");
const local = (u) => ["localhost", "127.0.0.1", "[::1]"].includes(new URL(u).hostname);

async function get(url, options) {
  if (!url.startsWith("https://") && !local(url)) fail(400, "The sign-in service must use https.");
  const r = await fetch(url, { ...options, signal: AbortSignal.timeout(10_000) }).catch(() => fail(502, "The sign-in service is not responding."));
  const data = await r.json().catch(() => ({}));
  if (!r.ok) fail(502, `The sign-in service refused: ${data.error_description ?? data.error ?? r.status}`);
  return data;
}
async function discover() {
  const { issuer } = conf.data;
  if (!issuer) fail(503, "Sign-in with your organisation is not set up yet.");
  const d = await get(`${issuer.replace(/\/$/, "")}/.well-known/openid-configuration`);
  if (d.issuer !== issuer) fail(502, `This service is called “${d.issuer}”: use exactly that address.`);
  return d;
}

const HASH = { RS256: ["sha256"], RS384: ["sha384"], RS512: ["sha512"], ES256: ["sha256", "ieee-p1363"], ES384: ["sha384", "ieee-p1363"] };
/** What the token says, once its signature, sender, recipient, age and nonce have been checked. */
async function check(token, service, nonce) {
  const [head, body, signature] = token.split("."), part = (s) => JSON.parse(Buffer.from(s, "base64url"));
  const { alg, kid } = part(head), claims = part(body);
  if (!Object.hasOwn(HASH, alg)) fail(502, "The service’s signature is not recognised."); // Never "none", nor HMAC.
  const { keys } = await get(service.jwks_uri);
  const [hash, dsaEncoding] = HASH[alg], type = alg.startsWith("RS") ? "RSA" : "EC";
  const good = keys.filter((k) => k.kty === type && (!kid || k.kid === kid) && k.use !== "enc")
    .some((k) => verify(hash, Buffer.from(`${head}.${body}`), { key: createPublicKey({ key: k, format: "jwk" }), dsaEncoding }, Buffer.from(signature, "base64url")));
  const now = Date.now() / 1000, { clientId } = conf.data;
  if (!good || claims.iss !== service.issuer || ![claims.aud].flat().includes(clientId) || (claims.azp && claims.azp !== clientId) || !(claims.exp > now - 60) || claims.nonce !== nonce) fail(403, "The service’s answer is not valid. Start again.");
  return claims;
}
const page = (status, text) => ({ status, headers: { "Content-Type": "text/html; charset=utf-8" },
  body: `<!doctype html><meta charset=utf-8><meta name=viewport content="width=device-width"><title>Attic</title><body style="font:16px/1.5 system-ui;max-width:32em;margin:15vh auto;padding:0 16px"><p>${text.replace(/[<>&]/g, "")}</p><p><a href="/">Back to Attic</a></p>` });

serve(async (r) => {
  const back = `${conf.data.origin}/apps/sso/callback`;
  try {
    if (r.path === "/login") {
      const service = await discover(), state = random(), nonce = random(), verifier = random();
      for (const [k, p] of pending) if (Date.now() - p.at > 600_000) pending.delete(k);
      if (pending.size > 1000) fail(503, "Too many sign-ins in progress. Try again in a few minutes.");
      pending.set(state, { nonce, verifier, at: Date.now() });
      const to = new URL(service.authorization_endpoint);
      for (const [k, v] of Object.entries({ response_type: "code", client_id: conf.data.clientId, redirect_uri: back, scope: "openid profile email", state, nonce,
        code_challenge: createHash("sha256").update(verifier).digest("base64url"), code_challenge_method: "S256" })) to.searchParams.set(k, v);
      // Ties the answer to this browser: nobody can slip someone else's sign-in to it.
      return redirect(to.href, { "Set-Cookie": `sso=${state}; Path=/apps/sso/; HttpOnly; SameSite=Lax; Max-Age=600${back.startsWith("https:") ? "; Secure" : ""}` });
    }
    if (r.path === "/callback") {
      const state = r.query.get("state") ?? "", p = pending.get(state);
      pending.delete(state);
      if (!p || !(r.headers.cookie ?? "").split("; ").includes(`sso=${state}`)) fail(400, "This sign-in has expired. Start again.");
      if (r.query.get("error")) fail(403, `Sign-in refused: ${r.query.get("error_description") ?? r.query.get("error")}`);
      const service = await discover();
      const answer = await get(service.token_endpoint, { method: "POST", headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({ grant_type: "authorization_code", code: r.query.get("code") ?? "", redirect_uri: back, client_id: conf.data.clientId, client_secret: conf.data.clientSecret, code_verifier: p.verifier }) });
      const claims = await check(answer.id_token, service, p.nonce), key = `${claims.iss} ${claims.sub}`;
      const name = claims.preferred_username ?? claims.email ?? claims.name ?? claims.sub;
      if (!people.data[key] && Object.values(people.data).some((o) => o.name === name)) fail(409, "Someone else in the organisation already uses this name here.");
      const enter = await json(null, "POST", "/api/full/enter", people.data[key] ? { user: people.data[key].user } : { name });
      if (!people.data[key]) { people.data[key] = { user: enter.user, name }; people.save(); }
      return redirect(enter.url);
    }
  } catch (e) {
    if (!e.status) console.error(e);
    return page(e.status ?? 500, e.message);
  }
  if (r.path === "/config") {
    if (!r.user?.admin) fail(403, "Only for the person who manages Attic.");
    if (r.method === "POST") {
      const { issuer, clientId, clientSecret, origin } = r.json();
      Object.assign(conf.data, { issuer: String(issuer).trim(), clientId: String(clientId).trim(), origin: new URL(origin).origin, ...(clientSecret && { clientSecret: String(clientSecret).trim() }) });
      await discover(); // Says right away what is wrong.
      conf.save();
    }
    const { clientSecret, ...shown } = conf.data;
    return { ...shown, hasSecret: !!clientSecret };
  }
});
