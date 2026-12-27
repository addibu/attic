# Example extensions

Thirteen small but complete extensions, to read and copy ([MIT](../../extensions/LICENSE) licence). They are not in the
catalogue: they are starting points, not finished products. To stay short, they speak only English to their users;
[Two languages](../extensions.md#two-languages) shows how to add French.

| Folder | What it is | Shows | Permissions |
|---|---|---|---|
| `notes` | Notes | Storing data, creating a file | `files:write` |
| `feeds` | Feed reader | Top bar button, badge, addresses chosen by the person, regular runs | `connections`, `background` |
| `auto-tags` | Automatic tagging | Reacting to a new file, setting tags | `files:read`, `files:write`, `background` |
| `form` | Forms | A page open to everyone, collecting answers | `public`, `files:write` |
| `whiteboard` | Task board | Data shared between several people | `spaces` |
| `vault` | Encrypted folder | End-to-end encryption in the browser | `files:read`, `files:write` |
| `upload-box` | Drop box | An address called by other software | `endpoints`, `background`, `files:write` |

## With full access

These bring a program ([how it works](../full-access.md)). They need [Node](https://nodejs.org) 22 or later on the
machine, and nothing else.

| Folder | What it is | Shows | Not covered |
|---|---|---|---|
| `calendar` | Calendar and contacts, synced with a phone | CalDAV and CardDAV, a password per device | Several calendars, sharing, invitations. The page shows a repeated event on its first date only |
| `sso` | Company sign-in | OpenID Connect | SAML, signing out at the company too |
| `ldap` | Company directory | Checking passwords | StartTLS (use `ldaps://`), groups |
| `office` | Office documents, with your own office server | A viewer, the WOPI protocol | "Save as", creating a document |
| `mail` | Mail | IMAP, SMTP, outside HTML shown safely | Folders other than the inbox, attachments when sending, port 587, providers that refuse app passwords |
| `remote-storage` | S3-compatible storage as a folder | Files kept elsewhere, changes both ways | Empty folders, sending files over 150 MB |

They are tested (`node --test tests/examples.mjs`, from `server`) against small stand-ins for the outside services. Phones
usually insist on `https`: put Attic behind a proxy with a certificate first.

To try them on a test instance, build the interface once (`npm run build` in `web`), then from `server`:

    ATTIC_DATA_DIR=/tmp/attic-test ATTIC_ADDRESS=127.0.0.1:8421 ATTIC_EXTENSIONS=../docs/examples cargo run
