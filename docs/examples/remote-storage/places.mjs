// An outside storage behind five functions. To add another kind (WebDAV…), write a class like this one.
//   list()  → Map(path → { etag, size, modified })
//   get(path) → Response · put(path, bytes) → etag · copy(from, to) → etag · remove(path)
import { createHash, createHmac } from "node:crypto";

const sha = (d) => createHash("sha256").update(d).digest("hex"), mac = (k, d) => createHmac("sha256", k).update(d).digest();
const strict = (s) => encodeURIComponent(s).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);
const refused = async (r) => { const t = (await r.text()).slice(0, 500); throw Object.assign(new Error(`The storage refused (${r.status}): ${/<Message>([^<]*)/.exec(t)?.[1] ?? t.slice(0, 120)}`), { status: 502 }); };
const go = async (url, options) => { const r = await fetch(url, { redirect: "error", ...options }).catch(() => { throw Object.assign(new Error("The storage is not responding."), { status: 502 }); }); return r.ok ? r : refused(r); };

/** Any storage that speaks the S3 protocol. */
export class S3 {
  constructor({ endpoint, region, bucket, key, secret }) { Object.assign(this, { endpoint: endpoint.replace(/\/$/, ""), region: region || "us-east-1", bucket, key, secret }); }
  /** Signature version 4. */
  async send(method, path, { query = {}, body = "", headers = {} } = {}) {
    const url = new URL(`${this.endpoint}/${strict(this.bucket)}${path && `/${path.split("/").map(strict).join("/")}`}`);
    const search = Object.entries(query).map(([k, v]) => `${strict(k)}=${strict(v)}`).sort().join("&"), time = new Date().toISOString().replace(/[-:]|\.\d+/g, ""), day = time.slice(0, 8);
    const all = { ...headers, host: url.host, "x-amz-content-sha256": sha(body), "x-amz-date": time }, names = Object.keys(all).sort();
    const scope = `${day}/${this.region}/s3/aws4_request`, request = [method, url.pathname, search, ...names.map((n) => `${n}:${all[n]}`), "", names.join(";"), sha(body)].join("\n");
    const key = ["aws4_request"].reduce(mac, mac(mac(mac(`AWS4${this.secret}`, day), this.region), "s3"));
    const signature = createHmac("sha256", key).update(["AWS4-HMAC-SHA256", time, scope, sha(request)].join("\n")).digest("hex");
    const { host, ...sent } = all;
    return go(`${url.origin}${url.pathname}${search && `?${search}`}`, { method, body: method === "PUT" ? body : undefined, headers: { ...sent, Authorization: `AWS4-HMAC-SHA256 Credential=${this.key}/${scope}, SignedHeaders=${names.join(";")}, Signature=${signature}` } });
  }
  async list() {
    const out = new Map(), read = (x, tag) => new RegExp(`<${tag}>([^<]*)</${tag}>`).exec(x)?.[1] ?? "";
    for (let next = ""; ;) {
      const xml = await (await this.send("GET", "", { query: { "list-type": "2", "encoding-type": "url", ...(next && { "continuation-token": next }) } })).text();
      for (const [, x] of xml.matchAll(/<Contents>(.*?)<\/Contents>/gs)) out.set(decodeURIComponent(read(x, "Key").replaceAll("+", " ")), { etag: read(x, "ETag").replace(/&quot;|&#34;|"/g, ""), size: Number(read(x, "Size")), modified: Date.parse(read(x, "LastModified")) });
      if (read(xml, "IsTruncated") !== "true") return out;
      next = read(xml, "NextContinuationToken").replaceAll("&amp;", "&");
    }
  }
  get(path) { return this.send("GET", path); }
  async put(path, body) { return (await this.send("PUT", path, { body })).headers.get("etag").replaceAll('"', ""); }
  async copy(from, to) { return this.put(to, Buffer.from(await (await this.get(from)).arrayBuffer())); }
  async remove(path) { await this.send("DELETE", path); }
}
