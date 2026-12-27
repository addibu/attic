// Shared by the two pages: calls to the program, and the "connect a phone" box.
const $ = (s) => document.querySelector(s);
const el = (tag, text = "", props = {}, ...children) => { const e = Object.assign(document.createElement(tag), { textContent: text, ...props }); e.append(...children); return e; };
/** A full-access page shares Attic's address, so it calls its own program directly. */
async function app(method, path, body) {
  const r = await fetch(`/apps/calendar/${path}`, { method, body: body && JSON.stringify(body) });
  const data = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(data.error ?? `Error ${r.status}`);
  return data;
}
const run = async (action) => { try { await action(); } catch (e) { attic.ui.toast(e.message); } };

async function devices(password) {
  const { user, devices } = await app("GET", "devices"), box = $("#devices");
  const secure = location.protocol === "https:";
  box.replaceChildren(
    el("p", "On the phone, add a CalDAV account (calendar) and a CardDAV account (contacts):"),
    el("ul", "", {}, el("li", "Server ", {}, el("code", location.host)), el("li", "Name ", {}, el("code", user)),
      el("li", "Password ", {}, password ? el("code", password) : el("button", "Create a password", { onclick: () => run(async () => devices((await app("POST", "devices", { name: prompt("Which device?", "Phone") ?? "" })).password)) }))),
    ...(password ? [el("p", "Copy it now: it will not be shown again.", { className: "muted" })] : []),
    ...(secure ? [] : [el("p", "Attic is open without https: many phones will refuse, and the password would travel in the clear.", { className: "error" })]),
    el("ul", "", {}, ...devices.map((d) => el("li", "", {}, el("strong", d.name), el("button", "Disconnect", { onclick: () => run(async () => { await app("POST", "devices/remove", { id: d.id }); await devices_(); }) })))),
  );
}
const devices_ = () => devices();
$("#phone").onclick = () => { $("#devices").hidden = !$("#devices").hidden; run(devices_); };
