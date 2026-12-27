# Full-access extensions

An ordinary extension is isolated: see [writing an extension](extensions.md). Some ideas can't live in a sandbox:
answering a phone's calendar protocol, checking passwords against a company directory, showing an S3 bucket as a folder.
For those, an extension can ask for **full access**. It brings its own program, in any language,
which Attic runs beside itself.

Prefer an ordinary extension whenever it is enough. Full access means what it says: everyone's files, the passwords
people type, and this computer with the same rights as Attic. Only the person who manages Attic can turn one on, after
a warning, and it is then on for everyone.

## The manifest

```json
{
  "api": 1,
  "name": "My tool",
  "version": "1.0.0",
  "description": "What it does, in one sentence.",
  "author": "Your name",
  "permissions": ["full"],
  "server": {
    "command": ["node", "server.mjs"],
    "paths": ["/calendars", "/.well-known/caldav"],
    "passwords": false,
    "signIn": [{ "title": "Sign in with the company", "path": "login" }]
  },
  "script": "in-the-page.js",
  "contributes": { "pages": [{ "id": "main", "title": "My tool", "entry": "index.html" }] }
}
```

| Field | Meaning |
|---|---|
| `permissions` | `full`, alone: it already includes everything else |
| `server.command` | The program and its arguments, started in the extension's folder. Say in your README what must be installed (Node, Python…); Attic installs nothing |
| `server.paths` | Addresses at the root of Attic that go to your program, besides `/apps/<id>/`. Attic keeps `/api`, `/apps`, `/assets`, `/dav`, `/extensions` and `/sdk` |
| `server.passwords` | Your program can check a name and password that Attic doesn't know |
| `server.signIn` | Buttons on the sign-in screen, leading to `/apps/<id>/<path>` |
| `script` | A script loaded in Attic's own page. The page's structure is not a promise: it can change with any version |

Everything is optional except `permissions`. An extension may have only pages, or only a script.

## The program

Attic starts it when the extension is turned on and when Attic starts, restarts it if it stops (waiting a little
longer each time), and stops it when the extension is turned off, updated or removed. Its output goes to Attic's.

| Environment | |
|---|---|
| `PORT` | Listen for HTTP on this port of `127.0.0.1` |
| `ATTIC_URL` | Where to call Attic |
| `ATTIC_TOKEN` | Proves who is calling, in both directions. New at each start |
| `ATTIC_DATA` | A folder of its own, closed to the computer's other accounts. Erased when the extension is removed |

Its standard input stays open for as long as Attic runs: exit when it closes, or your program may outlive Attic.

### Receiving requests

Requests to `/apps/<id>/…` arrive without that prefix; those to `server.paths` arrive whole. Any method works
(`PROPFIND`, `REPORT`…), as do WebSockets. Attic adds:

- `Attic-Token`: **refuse any request without the right one.** Other software on the computer can reach your port too;
- `Attic-User`, `Attic-Name` (percent-encoded) and `Attic-Admin: 1`: who is signed in, if anyone. Nobody can forge
  them, and the session cookie never reaches you.

Requests can come from people who aren't signed in: check. A page of a full-access extension shares Attic's address, so
it calls its program with a plain `fetch("/apps/<id>/…")`, and [the SDK](extensions.md#api) works there too. Such a page
isn't isolated: show outside text as text, and put outside HTML in an `<iframe sandbox>`.

### Calling Attic

The whole [HTTP API](api.md), as anyone:

    Authorization: Bearer <ATTIC_TOKEN>
    Attic-User: <id>

Without `Attic-User`, you act as whoever manages Attic. `GET /api/users` lists people.

### Letting someone in

`POST /api/full/enter` with `{"user": "<id>"}`, or `{"name": "ada"}` to open her account, created the first time. The
answer is `{user, url}`: send the browser to `url`, which works once, for a minute. A name already taken by an account
your extension didn't create is refused (409): being called "admin" in a directory must not open Attic's.

With `"passwords": true`, when Attic doesn't recognise a name and password, it sends `POST /attic/password`
`{name, password}` to your program. Answer 200 with `{"name": "ada"}`, or any other status to refuse. Paths under
`/attic/` only ever come from Attic.

### Showing files kept elsewhere

A file can appear in Attic while its content stays outside, until someone opens it.

| Request | |
|---|---|
| `POST /api/full/remote` `{name, parentId, size, modified, key}` | Shows a file. With `id` in place of `name`, gives an existing one a new content. Returns the file |
| `POST /api/full/remote/sent` `{content, key}` | You have copied this content outside (`content` is the file's field of that name): Attic's copy is now only passing through |
| `GET /api/full/remote` | What this person's folder shows: `[{id, content, key, size, modified}]` |

When Attic needs the content, it sends `POST /attic/file` `{key}` with `Attic-User`: answer with the bytes, exactly
`size` of them. Copies are erased after a day. If the extension is removed, its entries disappear from Attic and
nothing is touched outside.

## Before you publish

- Keep passwords and keys in `ATTIC_DATA`, never in the extension's folder, which can be read from a browser.
- Settings are for whoever manages Attic: check `Attic-Admin`.
- Say in the README what the program contacts and what it stores.
- Run `cargo run -- check-extension <folder>`. For full access, it only checks the manifest: nothing is blocked.

## Examples to start from

In [`docs/examples`](examples/README.md), in Node with no dependency: calendar and contacts, SSO, LDAP, office, mail,
remote storage. They share `attic.mjs`, a small file to copy, which handles everything above.
