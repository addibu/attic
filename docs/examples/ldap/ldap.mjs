// The three LDAP messages needed to check a password (RFC 4511): bind, search, unbind.
import net from "node:net";
import tls from "node:tls";

/** One BER element: a type, a length, a value. */
export const ber = (type, ...parts) => {
  const value = Buffer.concat(parts.map((p) => (typeof p === "string" ? Buffer.from(p) : Buffer.from(p)))), n = value.length;
  const size = n < 128 ? [n] : n < 256 ? [0x81, n] : n < 65536 ? [0x82, n >> 8, n & 255] : [0x83, n >> 16, (n >> 8) & 255, n & 255];
  return Buffer.concat([Buffer.from([type, ...size]), value]);
};
const int = (n, type = 2) => ber(type, n < 128 ? [n] : [n >> 8 & 127, n & 255]);
/** Reads the element at `at`, or null while it hasn't fully arrived. */
export function element(b, at = 0) {
  if (b.length < at + 2) return null;
  let n = b[at + 1], start = at + 2;
  if (n > 127) { const k = n & 127; if (k > 4) throw new Error("Unreadable answer from the directory."); if (b.length < start + k) return null; n = b.readUIntBE(start, k); start += k; }
  if (n > 5e6) throw new Error("Answer from the directory is too long.");
  return b.length < start + n ? null : { type: b[at], value: b.subarray(start, start + n), end: start + n };
}
export const children = (b) => { const out = []; for (let at = 0; at < b.length;) { const e = element(b, at); if (!e) break; out.push(e); at = e.end; } return out; };

export function connect(url, { ca } = {}) {
  const u = new URL(url), secure = u.protocol === "ldaps:", options = { host: u.hostname, port: Number(u.port) || (secure ? 636 : 389), servername: net.isIP(u.hostname) ? undefined : u.hostname, ca };
  const socket = secure ? tls.connect(options) : net.connect(options);
  let id = 0, buffer = Buffer.alloc(0), current;
  const end = (e) => { current?.reject(e); current = undefined; };
  socket.setTimeout(10_000, () => socket.destroy(new Error("timed out")));
  socket.on("error", (e) => end(new Error(`The directory is not responding (${e.code ?? e.message}).`))).on("close", () => end(new Error("The directory closed the connection.")));
  socket.on("data", (d) => {
    buffer = Buffer.concat([buffer, d]);
    try {
      for (let e; (e = element(buffer)); buffer = buffer.subarray(e.end)) { const [, message] = children(e.value); current?.read(message); }
    } catch (e) { end(e); socket.destroy(); }
  });
  const ask = (body, last) => new Promise((resolve, reject) => {
    const found = [];
    current = { reject, read: (m) => { if (m.type !== last) return found.push(m); current = undefined; const [code, , text] = children(m.value); resolve({ code: code.value[0], text: text.value.toString(), found }); } };
    socket.write(ber(0x30, int(++id), body));
  });
  return {
    /** True when the password is right, false when it isn't. */
    async bind(dn, password) {
      const { code, text } = await ask(ber(0x60, int(3), ber(4, dn), ber(0x80, password)), 0x61);
      if (code === 0) return true;
      if (code === 49) return false;
      throw new Error(`The directory refused (${code}): ${text}`);
    },
    /** The entries where `attribute` is exactly `value`. The value travels apart from the filter: nothing to escape. */
    async find(base, attribute, value, wanted) {
      const { code, text, found } = await ask(ber(0x63, ber(4, base), int(2, 10), int(0, 10), int(2), int(10), ber(1, [0]), ber(0xa3, ber(4, attribute), ber(4, value)), ber(0x30, ...wanted.map((w) => ber(4, w)))), 0x65);
      if (code !== 0 && code !== 4) throw new Error(`The search in the directory failed (${code}): ${text}`);
      return found.filter((m) => m.type === 0x64).map((m) => {
        const [dn, attributes] = children(m.value);
        return { dn: dn.value.toString(), ...Object.fromEntries(children(attributes.value).map((a) => { const [k, v] = children(a.value); return [k.value.toString().toLowerCase(), children(v.value).map((x) => x.value.toString())]; })) };
      });
    },
    close() { socket.end(ber(0x30, int(++id), ber(0x42))); },
  };
}
