# Connecting a computer or a phone

Two ways to reach your files without the browser. Both use an **app password**, created in Settings > My account: one per
device or program. It opens your files but not your settings, and you can remove it at any time. Your usual password is
refused here, so two-factor authentication is not bypassed.

Attic listens only on its own computer by default. For another device, put it behind HTTPS first
([README](../README.md#configuration-environment-variables)): with plain `http`, the password can be read on the network.

## As a network drive (WebDAV)

Address: `https://your-attic/dav/`, with your Attic name and an app password.

- **macOS**: Finder > Go > Connect to Server.
- **Windows**: Explorer > This PC > Map network drive. Windows refuses plain `http` unless its settings are changed.
- **Linux**: `davs://your-attic/dav/` in the file manager.
- **Phone**: any app that supports WebDAV.

Deleting moves to Attic's trash, and saving over a file keeps the previous version. Folders shared with you are in
`Shared with me`.

## A folder kept in sync

    attic sync ~/Attic https://your-attic your-name

The command asks for an app password, then keeps the folder identical on both sides for as long as it runs. Next time,
`attic sync ~/Attic` is enough.

- To sync only one folder of your Attic, add its path: `… your-name Photos/2026`.
- `--once` makes a single pass, handy for a scheduled task.
- A file changed on both sides is kept twice, under two names.
- A file deleted here goes to Attic's trash; deleted there, it is moved to `.attic/trash` in your folder.
- If more than half of the files have disappeared, for example because a disk is unplugged, it stops and asks you to
  confirm with `--delete`.

The `.attic` folder holds what the command needs to remember, including the app password. Don't share it.

There is no graphical app and no automatic start yet.
