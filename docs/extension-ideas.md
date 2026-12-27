# What extensions can do

Attic offers two kinds of extensions:

- **isolated**, the usual kind: it only gets what each person accepts. Enough for most ideas;
- **[full access](full-access.md)**: it can do anything. Only the person who manages Attic can turn
  it on, after a warning.

Groups, quotas, comments, activity, a photo gallery, a shared text editor, WebDAV and sharing between servers need no
extension: they are part of Attic.

Here is which kind fits which idea.

## With an isolated extension

| Family | Examples | With |
|---|---|---|
| Reading and following | news feeds, bookmarks, podcasts, weather | `connections`, `background`, `topbar`, `widgets` |
| Organising | notes, task boards, tables, calendar, contacts, recipes, budget, habits, inventories | `storage`, `spaces`, `pages` |
| Collecting | forms, polls, sign-ups, appointment booking, reports | `public` |
| Viewers | DICOM, 3D, CAD, EPUB, sheet music, `.eml` messages, hexadecimal, archives | `viewers` |
| Editing in the page | formatted text, drawing, mind maps, spreadsheets, PDF | `viewers`, `files.write` |
| Automation | tagging, renaming, filing, retention, duplicates | `background`, `files:write` |
| Connected services | photo servers, document archives, code hosting, issue trackers, home automation, translation | `connections` |
| AI | summaries, questions, text recognition, through your own server or an online service | `connections`, `background` |
| For other software | webhooks, OPDS, `.ics` feeds, MCP server | `endpoints` |
| Games | chess, puzzles, solitaire | `pages`, `storage` |

"Possible" means that the API allows it, not that the extension exists.

## With full access

| Idea | How | Example |
|---|---|---|
| Calendar and contacts synced with a phone | A CalDAV and CardDAV server in the program | `calendar` |
| Company sign-in: OpenID Connect, SAML | A button on the sign-in screen, then `/api/full/enter` | `sso` (OpenID Connect) |
| Company directory (LDAP) | Checks the passwords Attic doesn't know | `ldap` |
| Office documents edited together, with an office server | A viewer page and the WOPI protocol | `office` |
| Mail | IMAP and SMTP in the program | `mail` |
| Remote storage (S3, WebDAV, SMB, FTP, an online drive) shown as a folder | Remote files, fetched when opened | `remote-storage` (S3) |
| Whiteboard, text or chat, stroke by stroke | WebSockets | |
| Searching inside files, photos by place or face, antivirus after arrival | The program reads files through the API | |
| Themes, buttons anywhere, new behaviour in the page | `script` | |
| Backups, email or phone alerts, auditing what changes | The program does it on its own | |

The [examples](examples/README.md) are tested against small stand-ins for the outside services, not against every real one.

**End-to-end encryption** doesn't need full access: the `vault` example keeps an encrypted folder that the server cannot
read. As with any encryption done in a web page, the server still delivers that page, so it must be trusted not to change
it.

## Partly possible

| Idea | What is missing |
|---|---|
| Blocking a file before it arrives, rules on who may open what | A program sees a file just after it arrives, and can put it in the trash; it cannot refuse it beforehand |
| Results from an extension in Attic's own search | They appear in the extension's page |
| Thumbnails for new formats | Not planned for yet |
| Encrypting everything, with sharing between people | `vault` covers one folder, for one person |
| Video calls | A program can connect people; large calls need a media server of their own |

Missing something? Open a discussion with a concrete use case. The API grows by addition, never by removal.
