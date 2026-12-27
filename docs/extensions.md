# Writing an extension for Attic

An extension is a folder containing a manifest, `extension.json`, and a web page. There is nothing to compile and no
dependency to install.

It runs isolated, with the permissions each person accepts. Need to speak another protocol, handle sign-in or run your own
program? See [full-access extensions](full-access.md).

## Your first extension

The quickest way, from Attic's `server` folder:

    cargo run -- new-extension ../extensions/my-tool

This creates a working extension for you to change. To see what goes into one, here is a smaller example.
`hello/extension.json`:

```json
{
  "api": 1,
  "name": "Hello",
  "version": "1.0.0",
  "contributes": {
    "actions": [{ "id": "greet", "title": "Say hello", "entry": "index.html" }]
  }
}
```

and `hello/index.html`:

```html
<!doctype html>
<meta charset="utf-8">
<script src="/sdk/v1.js"></script>
<p></p>
<script>
  attic.context().then(({ files }) => {
    document.querySelector("p").textContent = `Hello, ${files[0].name}!`;
  });
</script>
```

Put the folder in `data/extensions`, then enable it in Settings > Extensions. Right-clicking a file now
offers "Say hello". Before publishing, also fill in `description` and `author`.

While developing, point Attic at your working folder. Reopen the extension to see a change to a page, and reopen the
list to see a change to the manifest. Attic never modifies or deletes a folder you put there by hand:

    ATTIC_EXTENSIONS=../extensions cargo run --release

## Where an extension can appear

| `contributes` | Where | `files` in the context |
|---|---|---|
| `actions` | Menu and toolbar of one or more files | The selected files |
| `viewers` | Replaces a file's preview | The open file |
| `pages` | Entry in the left-hand menu | None |
| `topbar` | Button in the top bar, opening a small panel | None |
| `widgets` | Box in Settings > Dashboard | None |
| `public` | Page open to visitors without an account (see below) | None |
| `setup` | Window shown when the person enables the extension (see [Setup page](#setup-page)) | None |

Except for `setup`, each contribution has an `id` (lowercase letters, digits, hyphens), a `title` and an `entry` page. In addition:

- `fileTypes`, such as `[".csv"]`, for actions and viewers. Without it, all files match. If two viewers match, the first
  one in alphabetical folder order is used;
- `"folders": true` also offers an action on folders;
- `icon`, an SVG or PNG in your folder, for `pages` and `topbar`. Only its shape matters: Attic paints it in the
  person's colours.

## Permissions

Without any permission, an extension can read the files opened with it and store its own data. Everything else is
declared in `permissions`, and the person accepts it before enabling the extension:

| Permission | Gives access to |
|---|---|
| `files:read` | The list and content of all the person's files, and of those shared with them |
| `files:write` | Creating, changing, renaming, moving, tagging, moving to the trash |
| `connections` | Addresses the person gives the extension themselves |
| `background` | Running on the server, even when nobody is signed in |
| `spaces` | Data shared with other people on the same Attic |
| `public` | Pages open to everyone, and their answers |
| `endpoints` | Addresses the extension answers, for other software |
| `network:https://example.org` | That address, and only that one, with `fetch` from a page. The site must allow cross-origin calls (CORS) |

If an update changes the list, the extension is suspended until the person agrees again. Nothing lets an extension
permanently delete a file.

## API

The full, commented types are in [`web/public/sdk/v1.d.ts`](../web/public/sdk/v1.d.ts). Every method returns a promise,
rejected with a readable message in the person's language when refused.

```js
const { type, contribution, files, theme, language } = await attic.context();

await attic.files.list();
await attic.files.read(id);                          // Blob; also readText and readBytes
await attic.files.create("note.txt", "text", null);  // null: at the root
await attic.files.write(id, "new text");             // the old content stays in the versions
await attic.files.createFolder("Archive", null);
await attic.files.rename(id, "new-name.txt");
await attic.files.move([id], folderId);
await attic.files.tag([id], { add: ["Invoice"], remove: ["To sort"] });
await attic.files.trash([id]);

await attic.ui.toast("Done.");
await attic.ui.badge(3);                             // badge on the button; 0 clears it
await attic.ui.openFolder(folderId);
await attic.ui.showFile(fileId);                   // opens its folder and selects it
await attic.ui.openLink("https://example.org");      // the person confirms
await attic.ui.close();

attic.on("files", () => {});  // the list has changed
```

A file shared by someone else has their name in `owner`. If it is read-only, `editable` is false and changing it is
refused.

The person's chosen colours are available in CSS: `--attic-text`, `--attic-muted`, `--attic-border`,
`--attic-background`, `--attic-surface`, `--attic-accent`, `--attic-on-accent`.

### Setup page

An extension that needs an address, a key or a choice before it can work can ask for it when it is enabled:

```json
"contributes": {
  "setup": { "title": "Connect your library", "entry": "setup.html" }
}
```

Attic opens this page right after the person accepts the permissions. It is an ordinary extension page, with
`type: "setup"` in its context and the same rights as the others: `connections.add` to ask for an address or a key,
`storage` to keep the choices. When everything is in place, call:

```js
await attic.setup.done();
```

This closes the window and lets the background task start: until then, neither its schedule nor its file events run. If
the person closes the window before the end, Settings > Extensions says that setup is not finished. The "Configure" button
there reopens the page at any time, so show the current choices when it loads.

An extension already in use that adds a setup page in an update is not interrupted. After being disabled then enabled
again, an extension shows its setup page again, with its stored data still there. For a [full-access
extension](full-access.md), only the administrator sees it, once for everyone; its own program is already running, so
the page can talk to it. Example: [`feeds`](examples/feeds).

### Two languages

People use Attic in English or in French. Write your extension in English, then translate the manifest: for each other
language, give every text and its translation.

```json
"translations": {
  "fr": { "Count words": "Compter les mots" }
}
```

Attic shows the right one everywhere, including on the permissions screen. In your pages, `language` from the context
is `"en"` or `"fr"`:

```js
const { language } = await attic.context();
button.textContent = language === "fr" ? "Mettre à la corbeille" : "Move to trash";
```

### Storing data

```js
await attic.storage.set("note:1", { text: "Buy bread" });
await attic.storage.get("note:1");     // null if it does not exist
await attic.storage.list("note:");     // [{ key, value }]
await attic.storage.remove("note:1");
```

Each person has their own data. 1 MB per value, 50 MB in total. It survives disabling the extension but is deleted when
the extension is removed from Attic: for anything that matters, also offer to save it as a file.

### Calling another service

An extension does not choose the address: it says what kind it needs, and the person provides it in an Attic window.

```json
"permissions": ["connections"],
"connections": [{
  "id": "photos",
  "title": "Connect your photo server",
  "example": "http://192.168.1.20:2283/api",
  "secret": { "title": "API key", "header": "x-api-key" }
}]
```

```js
const c = await attic.connections.add("photos");     // null if the person cancels
const r = await attic.connections.fetch(c.id, { path: "/albums" });
if (r.ok) console.log(await r.json());
```

- The call is made by the server, so CORS is not a problem.
- The server adds the key. The extension never sees it, and it is never sent to any other address. With
  `"prefix": "Bearer"`, it becomes `Bearer <key>`.
- `path` is appended to the given address and cannot leave it.
- An address on the local network can only be connected by the person who manages this Attic.
- HTTP and HTTPS only, 20 seconds and 10 MB per response.

### Running in the background

```json
"permissions": ["background", "files:read", "files:write"],
"background": { "entry": "background.js", "every": 30, "on": ["files"] }
```

```js
attic.background(async (event) => {
  if (event.type === "schedule") { /* every 30 minutes */ }
  if (event.type === "files") {
    for (const f of event.files) if (f.name.endsWith(".pdf")) await attic.files.tag([f.id], { add: ["PDF"] });
  }
});
```

- `every`: from 5 minutes to 31 days, in minutes. `on: ["files"]`: when a file arrives or changes.
- The script runs on the server, once for each person who has enabled the extension. It has no page, no `fetch`, no
  timers and no modules: just JavaScript and the `attic` object (`files`, `storage`, `spaces`, `connections`,
  `publicPages`, `endpoints`, `ui.badge`).
- 60 seconds, 128 MB of memory, 20 MB per file read. Nothing is kept between runs: use `storage`.
- A file the task creates or changes does not wake it up again.
- `console.log` writes to the server's log. A failure is shown in Settings > Extensions.
- A page and a background task can load the same file: `if (attic.background) …` tells them apart.

### Sharing between several people

```js
const s = await attic.spaces.create("Holidays");
await attic.spaces.invite(s.id);                     // the person chooses the members
const card = await attic.spaces.get(s.id, "card:1");
await attic.spaces.set(s.id, "card:1", { done: true }, card.version);
attic.on("spaces", redraw);                          // someone changed something
```

By passing the version you read, you avoid overwriting what someone else has just written: the call is refused, so read
again. Other people's changes arrive within about 3 seconds. Every member can change everything in a space.

### Opening a page to everyone

```json
"permissions": ["public"],
"contributes": { "public": [{ "id": "answer", "title": "Form", "entry": "answer.html" }] }
```

```js
const page = await attic.publicPages.create({ page: "answer", data: { question: "Are you coming?" }, days: 30 });
page.url;                                              // to send
await attic.publicPages.answers(page.token);         // [{ id, value, created }]
```

`answer.html` reads `(await attic.context()).data` and replies with `attic.visitor.answer(value)`. It has access to
nothing else. Visitors can read everything you put in `data`. An answer comes from a stranger: display it with
`textContent`, never `innerHTML`. 64 KB per answer, 10,000 answers per page.

### Answering other software

```js
const endpoint = await attic.endpoints.create({ for: "scanner" });  // endpoint.url
```

Any HTTP request to that address, or to one below it, wakes the background task:

```js
attic.background(async (event) => {
  if (event.type === "request") return { status: 200, headers: { "content-type": "application/json" }, body: JSON.stringify({ received: event.path }) };
});
```

This needs both the `endpoints` and `background` permissions. The address contains a secret: anyone who knows it can call
it. To be safer, also check an `authorization` header. 15 seconds and 10 MB per request, two at a time for the whole
Attic. An HTML page returned here cannot run any script.

## Isolation

The extension runs in an isolated frame: no cookies, no `localStorage`, no access to Attic's page, no pop-up windows. A
`<form>` works if your script handles `submit` with `preventDefault`. Its scripts, styles and images must be in its
folder: a CDN would be blocked. WebAssembly is allowed. Create workers from a `Blob`.

## Where to start

| You want to make… | Use |
|---|---|
| A feed reader | `connections`, `background`, `topbar`, badge: [example](examples/feeds) |
| Notes | `storage`, `files.write`: [example](examples/notes) |
| A calendar, contacts | `pages` and `storage`, or `spaces` for several people; `endpoints` to publish an `.ics` file; `connections` to read an existing calendar |
| Forms, polls | `public`: [example](examples/form) |
| A task board, a wiki | `spaces`: [example](examples/whiteboard) |
| A whiteboard | `pages`, and `spaces` for several people, one entry per stroke |
| A DICOM, 3D or EPUB viewer | `viewers`, with the decoder in your folder (JavaScript or WebAssembly) |
| Automatic tagging or filing | `background` with `on: ["files"]`: [example](examples/auto-tags) |
| A link to a photo server, a document archive or an AI server | `connections` with `secret` |
| Receiving files from a scanner or a script | `endpoints`: [example](examples/upload-box) |

Two-factor sign-in is part of Attic itself: an extension never touches sign-in. The other limits are described in
[what extensions can do](extension-ideas.md).

## Sharing it

With a pull request to this project, or from your own GitHub repository: [publishing an
extension](publishing-an-extension.md).

## Examples

- [`docs/examples/`](examples): six extensions to copy, covering the possibilities above.
- [`extensions/`](../extensions): `word-count` (word count, an action), `csv-table` (CSV viewer, with a module) and `duplicates`
  (duplicate finder, a page with permissions).

## Your extension's licence

You choose it. The SDK and the examples are under the MIT licence: copy and adapt them freely.
