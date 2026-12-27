# Security

Attic is young and has not had an independent audit.

If you find a vulnerability, please do not post it in an issue: use "Report a vulnerability" in the Security tab of the
GitHub repository.

Especially useful: access to another person's files, a public link or a share that shows more than intended, an
extension that exceeds its permissions or escapes its sandbox, a sign-in that bypasses the phone code, an uploaded file
that runs inside the application.

## Good to know

- The two-factor secret and the keys of connected services are stored unencrypted in the database: protect access to the
  machine. Extensions cannot read them.
- An extension that reads your files and can reach the outside world can leak them. Attic warns you before you enable
  it; accept only if you trust its author.
- A [full-access extension](docs/full-access.md) is not isolated at all: it can read and erase everyone's files, see the
  passwords people type and run programs on the machine. Only the person who manages Attic can turn one on. A flaw in
  one is a flaw in your whole Attic.
- A person who signs in through such an extension (SSO, LDAP) is not asked for Attic's phone code: the company's service
  is in charge.
- App passwords (network drive, sync) open a person's files without a phone code. They cannot change settings, and only
  their fingerprint is stored. On a computer that syncs, the app password is kept in the synced folder's `.attic`.
- A share received from another Attic shows whatever name the sender chose: Attic cannot verify it, and says so. Your
  server then contacts theirs when you open it.
- Lost both your phone and your recovery codes? On the machine itself, `attic password <name>` restores access and
  turns off two-factor authentication for that account.
