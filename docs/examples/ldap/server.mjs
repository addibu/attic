// Attic calls /attic/password when it doesn't recognise a name and password itself.
import { fail, serve, store } from "./attic.mjs";
import { connect } from "./ldap.mjs";

const conf = store("config", { url: "", base: "", attribute: "uid", user: "", password: "", ca: "" });

async function directory(work) {
  const c = conf.data, ldap = connect(c.url, { ca: c.ca || undefined });
  try {
    if (c.user && !(await ldap.bind(c.user, c.password))) fail(502, "The directory refuses the search account.");
    return await work(ldap);
  } finally { ldap.close(); }
}
serve(async ({ method, path, user, json }) => {
  if (path === "/attic/password" && conf.data.url) {
    const { name, password } = json();
    // Many directories answer "yes" to an empty password: it means "anonymous", not "correct".
    if (!name || !password) return { status: 401 };
    return directory(async (ldap) => {
      const found = await ldap.find(conf.data.base, conf.data.attribute, name, [conf.data.attribute]);
      if (found.length !== 1 || !(await ldap.bind(found[0].dn, password))) return { status: 401 };
      // The directory's own spelling, so "Ada" and "ada" are one account.
      return { name: found[0][conf.data.attribute.toLowerCase()]?.[0] ?? name };
    });
  }
  if (path === "/config") {
    if (!user?.admin) fail(403, "Only for the person who manages Attic.");
    if (method === "POST") {
      const n = json(), url = new URL(n.url);
      if (!["ldap:", "ldaps:"].includes(url.protocol)) fail(400, "The address starts with ldaps:// or ldap://.");
      const before = { ...conf.data };
      // The saved password only goes to the server it was typed for.
      if (!n.password && before.password && n.url !== before.url) fail(400, "The address has changed: type the search account’s password again.");
      for (const k of ["url", "base", "attribute", "user", "ca"]) conf.data[k] = String(n[k] ?? "").trim();
      if (n.password) conf.data.password = String(n.password);
      try { await directory((ldap) => ldap.find(conf.data.base, conf.data.attribute, "test", [conf.data.attribute])); }
      catch (e) { Object.assign(conf.data, before); fail(502, e.message); }
      conf.save();
    }
    const { password, ...shown } = conf.data;
    return { ...shown, hasPassword: !!password };
  }
});
