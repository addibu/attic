// End-to-end encryption with the browser's own cryptography (AES-256-GCM, PBKDF2). The password never leaves this page.
const Vault = (() => {
  const ITERATIONS = 600_000, END = ".encrypted", utf = new TextEncoder(), text = new TextDecoder();
  const random = (n) => crypto.getRandomValues(new Uint8Array(n));
  const b64 = (bytes) => btoa(Array.from(bytes, (b) => String.fromCharCode(b)).join("")).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
  const unb64 = (s) => Uint8Array.from(atob(s.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
  /** A fresh random number each time, kept in front of the result. `label` can't be changed without the lock noticing. */
  const lock = async (key, bytes, label = "") => { const iv = random(12), out = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: utf.encode(label) }, key, bytes)), all = new Uint8Array(12 + out.length); all.set(iv); all.set(out, 12); return all; };
  const unlock = async (key, bytes, label = "") => new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv: bytes.subarray(0, 12), additionalData: utf.encode(label) }, key, bytes.subarray(12)));
  const aes = (raw) => crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["encrypt", "decrypt"]);
  async function fromPassword(password, salt, iterations) {
    const base = await crypto.subtle.importKey("raw", utf.encode(password.normalize("NFC")), "PBKDF2", false, ["deriveBits"]);
    return aes(await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt, iterations }, base, 256));
  }
  // Files are locked with a random key; the password only locks that key, so it can change without touching the files.
  const wrap = async (raw, password) => { const salt = random(16); return { version: 1, iterations: ITERATIONS, salt: b64(salt), key: b64(await lock(await fromPassword(password, salt, ITERATIONS), raw)) }; };
  const open = async (box, password) => {
    if (!(box.iterations >= 100_000 && box.iterations <= 5_000_000)) throw new Error("This vault is damaged.");
    try { return await unlock(await fromPassword(password, unb64(box.salt), box.iterations), unb64(box.key)); } catch { throw new Error("This is not the right password."); }
  };
  return {
    END,
    create: async (password) => { const raw = random(32); return { box: await wrap(raw, password), key: await aes(raw) }; },
    open: async (box, password) => aes(await open(box, password)),
    change: async (box, before, after) => wrap(await open(box, before), after),
    async lockFile(key, name, bytes) {
      while (utf.encode(name).length > 150) name = name.replace(/.(?=(\.[^.]*)?$)/su, "");
      const label = b64(await lock(key, utf.encode(name))) + END;
      return { name: label, bytes: await lock(key, bytes, label) };
    },
    nameOf: async (key, label) => text.decode(await unlock(key, unb64(label.slice(0, -END.length)))),
    openFile: (key, label, bytes) => unlock(key, bytes, label),
  };
})();
if (typeof module !== "undefined") module.exports = Vault;
