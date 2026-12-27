# Contributing to Attic

Thank you for your help.

**Proposing an extension?** Everything is in [publishing an extension](docs/publishing-an-extension.md); the rest of this
page is only about Attic itself.

For a large change, please open a discussion first: it avoids wasted work.

## Setting up

You need Rust (2024 edition) and Node.js 22 or later.

    cd server && cargo run                 # server on port 8420
    cd web && npm install && npm run dev   # interface on port 5173, reloaded on every change

## Before proposing a change

    cd server && cargo test
    cd web && npm test && npm run build

- A server change comes with a test in `server/tests`. If it touches access rights, the test also checks what must be
  refused: to a stranger, to another account, and with read-only access.
- Describe any route you add or change in [`docs/api.md`](docs/api.md).
- Documentation is in English. So are the comments in the code. The interface is in plain English, with a French translation: what the person can do, not how it is done.
- Write interface text in English in the code, wrapped in `t`: `t("Close")`, or `` t`Remove ${name}` `` with values. Add
  the French in `web/src/fr.ts`, where the values become `{0}`, `{1}`. For server messages it goes in
  `server/src/fr.txt`. The tests fail when a translation is missing. If you don't speak French, write your best guess and
  say so in the pull request.
- A database change goes into a new file in `migrations`; existing ones are never edited.
- A new dependency needs a good reason. Everything must work without any external service.
- The extension API is a promise: we add to it, and remove nothing without moving to API 2.

## Finding your way around

| File | Purpose |
|---|---|
| `server/src/auth.rs` | Sign-in, sessions, password attempts |
| `server/src/accounts.rs` | Accounts and invitations |
| `server/src/items.rs` | Files and folders: listing, organising, trash, and **who can access what** (`find`) |
| `server/src/files.rs` | Receiving content, downloads, archives, integrity check |
| `server/src/uploads.rs` | Uploads that resume after an interruption (tus) |
| `server/src/versions.rs` | Previous versions |
| `server/src/sharing.rs` | Shares and links, from the owner's side |
| `server/src/groups.rs`, `passwords.rs`, `news.rs` | Groups; app passwords; activity, comments and notifications |
| `server/src/editor.rs` | Several people writing in the same text file |
| `server/src/photos.rs` | When a photo or a video was taken |
| `server/src/dav.rs` | WebDAV |
| `server/src/neighbors.rs` | Sharing between two Attics |
| `server/src/sync.rs` | `attic sync`: the client side, talking to the HTTP API |
| `server/src/public.rs` | What a public link reveals |
| `server/src/thumbs.rs` | Photo thumbnails |
| `server/src/migrations/` | Database changes, one per file |
| `server/src/extensions.rs` | Manifests, permissions, isolation |
| `server/src/full.rs` | Full-access extensions: their programs, the way in to them, sign-in, files kept elsewhere |
| `server/src/host.rs` | What an extension can ask of the server; next to it, `connections`, `spaces`, `pages` and `endpoints` |
| `server/src/background.rs` | Background tasks, in an isolated JavaScript engine (`background.js`: their `attic` object) |
| `server/src/twofactor.rs` | Two-factor authentication |
| `server/src/catalog.rs` | Installing extensions (project, GitHub) and tools for their authors |
| `web/src/store.ts` | Signing in, files, sharing and accounts: calls to the server |
| `web/src/extensions.ts` | Extensions: calls to the server, permission wording |
| `web/src/listing.ts` | Sorting, search, paths: tested logic with no interface |
| `web/src/incoming.ts` | Compares an upload with what is already there |
| `web/src/uploads.ts` | Upload queue, resuming, questions about names already taken |
| `web/src/ot.ts` | Merging changes typed at the same time; the server has the same rules in `editor.rs` |
| `web/src/PublicPage.tsx` | The page of a public link |
| `web/src/VisitorPage.tsx` | An extension's page, opened to visitors |
| `web/src/Settings.tsx` | The settings page; each part has its own file (`Dashboard.tsx`, `AccountPanel.tsx`…) |
| `web/src/App.tsx` | Puts the screen together: selection, shortcuts, windows |
| `web/src/ExtensionFrame.tsx` | Bridge between the application and an extension |

For a feature that not everyone needs, prefer [an extension](docs/extensions.md).

## Licence of contributions

Your contribution is published under the licence of the files you change: AGPL-3.0 or later for Attic, MIT for the SDK
and the example extensions. You keep your copyright.
