# Attic

[![Tests](https://github.com/addibu/attic/actions/workflows/tests.yml/badge.svg)](https://github.com/addibu/attic/actions/workflows/tests.yml)

Your files on your own machine: store, share, edit together and sync. A server in Rust, an interface in React, and
extensions that are easy to write.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dark.png">
  <img src="docs/images/light.png" alt="The Attic home page: a sidebar, three folders, and files shown with previews of their content">
</picture>

**Status: early days.** Backups and importing from other services are still missing, so keep your originals.
The interface is in English and French: each person chooses, and Attic starts in the browser's language. The command
line is in English.

## What works

- **Files**: folders, preview, search, favourites, tags, 30-day trash.
- **Large uploads**: after a dropped connection, an upload resumes where it stopped (open [tus](https://tus.io) protocol).
- **Versions**: replacing a file keeps the old content; the last 50 can be viewed and restored.
- **Accounts**: the first account manages Attic and invites others with a link. Everyone has their own space, with a
  storage limit if you want one. Accounts can be put in groups.
- **Sharing**: with an account or a group, read-only or with editing; with anyone, through a link that has an end date and
  an optional password; with someone on another Attic, as `name@their-attic`.
- **Writing together**: text files open in an editor where several people can type at once. Everything saves itself.
- **Photos**: every photo and video from all your folders, by the month they were taken.
- **Comments, activity, notifications**: talk about a file, see what happened in the last 90 days.
- **Computer and phone**: [network drive (WebDAV) and a folder kept in sync](docs/connecting-devices.md).
- **Dashboard**: space used, largest files, what you share, signed-in devices.
- **Two-factor authentication**: a code from your phone on top of the password, with recovery codes.
- **Extensions**: pages, viewers, buttons, widgets, background tasks, public forms, connected services.

## Getting started

You need Rust and Node.js 22 or later.

    git clone https://github.com/addibu/attic.git
    cd attic/web && npm install && npm run build
    cd ../server && cargo run --release

Then open http://localhost:8420. You create the first account on that page.

The interface is built into the program: `server/target/release/attic` is all you need to install Attic elsewhere.

## Maintenance

    attic password <name>  # forgotten password: sets a new one and turns off two-factor authentication
    attic check            # reads every file and reports damaged or missing ones
    attic sync …           # keeps a folder in sync, see docs/connecting-devices.md

Run these with the same `ATTIC_DATA_DIR` as the server. The database upgrades itself on startup.

## Configuration (environment variables)

| Variable | Default | Purpose |
|---|---|---|
| `ATTIC_DATA_DIR` | `data` | Data folder: files and database |
| `ATTIC_ADDRESS` | `127.0.0.1:8420` | Address to listen on |
| `ATTIC_EXTENSIONS` | `data/extensions` | Extensions folder |
| `ATTIC_GITHUB` | `https://codeload.github.com` | Mirror to download extensions from |

By default, only the computer running Attic can connect to it, so a public link or an invitation opens only on that
computer. Before opening it to a network, create your account, then put Attic behind an HTTPS server that sends
`X-Forwarded-Proto: https`. Behind such a proxy, the limit on password attempts is shared by everyone.

## Where your files are

Their content is stored as is in `data/files`, under an identifier. Names and folders are in
`data/attic.db`. To back up, stop Attic and copy the whole `data` folder.

Files are not encrypted on disk: anyone with access to the machine can read them, including those of other accounts.

## Extensions

Feed reader, notes, calendar, forms, task board, automatic tagging, a link to your other services: an extension is a
folder with a manifest and an HTML page, isolated from the rest and limited to the permissions you accept. See
[what extensions can do](docs/extension-ideas.md). Most are isolated. A few, which you
alone can allow, get [full access](docs/full-access.md): phone calendars, company sign-in, office documents, mail, remote storage.

In Settings > Extensions, install one from the catalogue or paste the address of a GitHub repository.

Are you a developer? [Write an extension](docs/extensions.md), then [publish it](docs/publishing-an-extension.md) with a
pull request or from your own repository.

## Project layout

- `server/`: the server; run its tests with `cargo test`
- `web/`: the interface; `npm run dev` reloads it on every change, `npm test` tests it
- `extensions/`: the project's extensions and the catalogue
- `docs/`: [connecting devices](docs/connecting-devices.md) and, for developers, [the HTTP API](docs/api.md) and [extensions](docs/extensions.md)
- `mockup/`: the original mock-up, with screens still to come (import, backup)

## Licence

Copyright © 2026 The Attic contributors. Attic is free software under the [AGPL-3.0](LICENSE) or any later version:
you may use, modify and redistribute it. If you distribute a modified version or offer it online, you must share its
source code.

The SDK (`web/public/sdk`) and the examples (`extensions/`, `docs/examples/`) are under the [MIT](extensions/LICENSE)
licence: extension authors are free to choose their own.

[Contributing](CONTRIBUTING.md), [Reporting a vulnerability](SECURITY.md)
