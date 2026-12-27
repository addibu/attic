# Attic's HTTP API

The web interface has no special privileges: everything it does goes through this API. That is enough to write a phone
client, a sync tool or a backup script.

**The API may still change** until Attic reaches version 1.

## Conventions

- Request and response bodies are JSON, except file contents. Dates are in milliseconds since 1970.
- An error returns an HTTP status and `{"error": "A sentence the person can read."}`. It is in English, or in French
  when `Accept-Language` prefers it.
- The session is a cookie. A browser can only change Attic from Attic's own address: a request coming from another
  site is refused.

```sh
G=http://localhost:8420
curl -c cookies -H 'Content-Type: application/json' -d '{"name":"lou","password":"…"}' $G/api/login
curl -b cookies $G/api/items
curl -b cookies -T photo.jpg "$G/api/files?name=photo.jpg&modified=1767225600000"
```

## Session

| Request | Effect |
|---|---|
| `GET /api/session` | `{name, admin, signup, twoFactor}`; `name` is null when nobody is signed in, `signup` is true when no account exists yet |
| `POST /api/login` `{name, password, code?}` | Opens a session. `code`: see [two-factor authentication](#two-factor-authentication) |
| `POST /api/signup` `{name, password, invite?}` | Creates an account; `invite` is required except for the first one |
| `POST /api/logout` | Closes the session |
| `POST /api/password` `{current, new}` | Changes the password and signs out other devices |
| `GET /api/sessions` | Devices signed in to this account: `{id, device, seen, current}` |
| `DELETE /api/sessions/{id}` | Signs one out |
| `GET /api/about` | `{version, data}`; `data`, the data folder, is only given to the person who manages Attic |

## Two-factor authentication

| Request | Effect |
|---|---|
| `POST /api/2fa/start` `{password}` | Suggests a secret: `{secret, uri, width, path}`, the last two for drawing the QR code |
| `POST /api/2fa/enable` `{password, secret, code}` | Turns it on; `{recovery}`, eight recovery codes shown only once |
| `POST /api/2fa/disable` `{password, code}` | Turns it off |

Once it is on, `POST /api/login` without a `code` answers 428 when the password is correct.

## Files and folders

| Request | Effect |
|---|---|
| `GET /api/items` | Everything the person can see, shares included. Send `If-None-Match` to receive the list only if it has changed |
| `POST /api/items` `{action, ids, …}` | `rename`, `move`, `star`, `tag` (`{add, remove}`), `trash`, `restore`, `destroy` |
| `POST /api/folders` `{name, parentId}` | Creates a folder |
| `POST /api/copies` `{ids, parentId}` | Copies, including from one space to another |
| `PUT /api/files?name=&parentId=&modified=&replace=` | Uploads a file in one go. `replace` is the id of the file this is a new version of |
| `GET /api/files/{id}` | Content; `?download=true` to save it. Partial requests (`Range`) are supported |
| `GET /api/files/{id}/thumbnail` | A photo's thumbnail |
| `POST /api/archive` form `ids=a,b` | Zip archive |

Among other fields, an item has:

| Field | Meaning |
|---|---|
| `role` | `owner`, `edit` or `read`: what the person may do with it |
| `movable` | Can be renamed, moved and put in the trash |
| `owner` | The owner's name if it is someone else, otherwise null |
| `shared` | Shared by the person, with an account or through a link |
| `tags` | Its tags, visible to everyone who can see the item |
| `versions` | Number of previous versions |
| `content` | Changes with every new content. Add `?v=<content>` to the address to benefit from caching |

Whatever is in a shared folder belongs to the folder's owner. Moving something from one space to another is therefore
refused (409): make a copy instead.

Also `comments` (how many) and `taken` (when a photo was taken, in the camera's own time, read as UTC).

Uploading or copying past the owner's storage limit is refused (507).

## Resuming a large upload (tus)

`/api/uploads` follows the open [tus 1.0.0](https://tus.io/protocols/resumable-upload) protocol, with the `creation`,
`expiration` and `termination` extensions. Existing tus libraries work as they are; Attic is tested with
`tus-js-client`.

Metadata: `filename` (required), `parentId`, `modified`, `replace`.

```sh
name=$(printf film.mp4 | base64)
curl -b cookies -i -X POST $G/api/uploads -H 'Tus-Resumable: 1.0.0' \
  -H "Upload-Length: $(wc -c < film.mp4 | tr -d ' ')" -H "Upload-Metadata: filename $name"
# Location: /api/uploads/<id>

curl -b cookies -I $G/api/uploads/<id> -H 'Tus-Resumable: 1.0.0'      # Upload-Offset: where to resume
tail -c +$((OFFSET + 1)) film.mp4 | curl -b cookies -X PATCH $G/api/uploads/<id> -H 'Tus-Resumable: 1.0.0' \
  -H "Upload-Offset: $OFFSET" -H 'Content-Type: application/offset+octet-stream' --data-binary @-
```

The last response carries `Attic-Item`, the id of the created file; `HEAD` returns it again for a day, in case that
response was lost. An interrupted upload is kept for 7 days. `GET /api/uploads` lists the unfinished ones,
`DELETE /api/uploads/{id}` abandons one.

## Versions

| Request | Effect | Requires |
|---|---|---|
| `GET /api/files/{id}/versions` | List, newest first | `edit` |
| `GET /api/files/{id}/versions/{v}` | Content of a previous version | `edit` |
| `POST /api/files/{id}/versions/{v}` | Restores it; the current one joins the history | `edit` |
| `DELETE /api/files/{id}/versions/{v}` | Permanently deletes it | `owner` |

The last 50 versions are kept.

## Writing in a text file together

UTF-8 text files up to 2 MB. An operation is a list that walks through the text: a positive number keeps that many
characters, a negative one deletes them, a string inserts. Lengths are in UTF-16 units, as in JavaScript.
`web/src/ot.ts` is a complete client.

| Request | Effect |
|---|---|
| `POST /api/files/{id}/edit` | Opens the text: `{session, seat, rev, text}` |
| `GET /api/files/{id}/edit?session=&seat=&rev=` | Event stream: `change` `{rev, mine, op}`, `status` `{people, saved, problem}`, `gone`, `closed` (open again) |
| `PUT /api/files/{id}/edit` `{session, seat, rev, number, op}` | Sends a change, one at a time. `number` goes up by one each time, so a change sent twice counts once. 409: open again |

## Comments, activity, notifications

| Request | Effect |
|---|---|
| `GET`, `POST /api/items/{id}/comments` `{text}` | Lists or adds comments, for anyone who can see the item |
| `DELETE /api/comments/{id}` | Deletes one |
| `GET /api/activity?item=&before=` | `{events, more}`, newest first, for the last 90 days |
| `GET /api/notifications` | The person's notifications |
| `POST /api/notifications/read` `{upto}` | Marks them as read, up to this one |
| `DELETE /api/notifications/{id}` | Clears one |

## App passwords and WebDAV

| Request | Effect |
|---|---|
| `GET`, `POST /api/passwords` `{name}` | Lists or creates app passwords. `password` is only given on creation |
| `DELETE /api/passwords/{id}` | Removes one |
| `/dav/…` | [WebDAV](connecting-devices.md), with the person's name and an app password |

## Accounts

Reserved for the person who manages Attic (`admin`), except the lists of accounts and groups, and checking an invitation.

| Request | Effect |
|---|---|
| `GET /api/users` | The accounts on this Attic. The space each one uses (`used`) is only given to the person who manages it |
| `DELETE /api/users/{id}` | Deletes an account **and all its files** |
| `PUT /api/users/{id}/quota` `{quota}` | Storage limit in bytes, or null |
| `GET`, `POST /api/groups` `{name, members}` | Lists the groups (open to everyone) or creates one |
| `PUT /api/groups/{id}` `{name, members}`, `DELETE /api/groups/{id}` | Changes or deletes it |
| `GET /api/invites`, `POST /api/invites` | Lists or creates invitations: 7 days, one person each. The `token` is only given on creation |
| `DELETE /api/invites/{id}` | Cancels an invitation |
| `POST /api/invites/check` `{token}` | Tells whether an invitation is still valid, without an account |

An invitation opens at `/#/invitation/<token>`.

## Sharing

Only the owner can share.

| Request | Effect |
|---|---|
| `GET /api/sharing` | Everything the person is currently sharing: `{people, links}`, with the `item` concerned |
| `GET /api/items/{id}/sharing` | `{people, groups, links}` |
| `PUT /api/items/{id}/sharing/{account}` `{edit}` | Gives access, read-only or with editing |
| `DELETE /api/items/{id}/sharing/{account}` | Removes access; `me` to leave a share you received |
| `PUT /api/items/{id}/groups/{group}` `{edit}`, `DELETE …` | The same, for a group |
| `POST /api/items/{id}/links` `{expires, password?}` | Creates a public link, for one year at most |
| `DELETE /api/links/{token}` | Deletes it |

## Public link

No account, read-only. The page is at `/#/link/<token>`.

| Request | Effect |
|---|---|
| `GET /api/public/{token}` | `{root, owner, expires, items}`; 401 if a password is needed |
| `POST /api/public/{token}` `{password}` | Opens a protected link (cookie limited to that link) |
| `GET /api/public/{token}/files/{id}` | Content; `/thumbnail` for the thumbnail |
| `POST /api/public/{token}/archive` form `ids=` | Zip archive |

## Another Attic

Built on public links: the sender's Attic creates one and tells the other, which fetches files when they are opened.

| Request | Effect |
|---|---|
| `POST /api/items/{id}/send` `{to, here}` | Shares with `name@address`. `here`: this Attic's own address |
| `GET`, `POST /api/neighbors` `{link, password?}` | Lists or adds shares received from elsewhere. 428: a password is needed |
| `GET /api/neighbors/{id}` | Same content as a public link |
| `POST /api/neighbors/{id}` `{password}`, `DELETE …` | Unlocks or removes it |
| `GET /api/neighbors/{id}/files/{file}`, `/thumbnail` | Content |
| `POST /api/neighbors/{id}/archive` form `ids=` | Zip archive |
| `POST /api/neighbors/{id}/keep` `{id, parentId}` | Copies a file or a folder into the person's own files |
| `POST /api/neighbors/incoming` | Used between servers: announces a share. It only creates a notification |

## Extensions

Installing, updating and removing are reserved for the person who manages Attic. Enabling is each person's choice.

| Request | Effect |
|---|---|
| `GET /api/extensions` | Installed extensions. `source`: `attic`, a GitHub address, or null if the folder was put there by hand |
| `GET /api/catalogue` | Available extensions |
| `POST /api/extensions` `{source, id?}` | Installs without enabling. `source`: a GitHub address, or `attic` with an `id` |
| `POST /api/extensions/{id}` `{enabled, permissions}` | Enables it by accepting exactly these permissions, or disables it |
| `POST /api/extensions/{id}/ready` | Its setup page is finished |
| `POST /api/extensions/{id}/update` | Looks for an update; `{updated}` |
| `DELETE /api/extensions/{id}` | Removes it, along with everything it stored, for everyone. Refused (409) for a folder put there by hand |
| `POST /api/extensions/{id}/call` `{method, args}` | A call from an enabled extension: `storage.*`, `spaces.*`, `connections.*`, `publicPages.*`, `endpoints.*`, `ui.badge`, `files.tag` |
| `POST /api/extensions/{id}/connections` `{kind, name, url, secret?}` | Connects an address chosen by the person |
| `POST /api/extensions/{id}/spaces/{space}/members` `{user, member}` | Adds or removes a member |

These calls are described in [writing an extension](extensions.md).

### Full-access extensions

With `Authorization: Bearer <token>`, the program of a [full-access extension](full-access.md) can make every call on this
page, as the person named by `Attic-User`. These are for programs only:

| Request | |
|---|---|
| `POST /api/full/enter` `{user}` or `{name}` | `{user, url}`: an address that signs a browser in, once, within a minute |
| `GET`, `POST /api/full/remote`, `POST /api/full/remote/sent` | Files kept elsewhere |

`/apps/{id}/…`, any method, goes to that extension's program. `GET /api/session` also gives `signIn`, the buttons these
extensions add to the sign-in screen, and `outside`, true for an account opened by one of them. In `GET /api/items`,
`remote` names the extension that keeps a file's content.

| Without an account | Effect |
|---|---|
| `GET /api/pages/{token}` | An extension's public page: `{extension, name, contribution, owner, data}`. It is shown at `/#/page/<token>` |
| `POST /api/pages/{token}` `{value}` | Answers it |
| `/api/points/{token}/…`, any method | An address the extension itself answers |
