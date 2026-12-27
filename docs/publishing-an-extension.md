# Publishing an extension

Does your extension work on your machine? There are two ways to share it. Either way, people install it from Settings
(Settings) > Extensions.

| | **In the project** | **In your own GitHub repository** |
|---|---|---|
| Where the code lives | `extensions/` in Attic | With you |
| Who publishes updates | A pull request each time, then the next Attic release | You, as soon as you push |
| Reviewed by the project | Yes, on every change | No |
| Best for | A tool many people will use | Everything else, or when you want to move fast |

## First, check it

From Attic's `server` folder:

    cargo run -- check-extension ../path/to/my-extension

The command tells you what is missing from the manifest and what the sandbox will block: a file loaded from a CDN,
`localStorage`, an undeclared network call, a background task that fails to start. Fix things until it says "ready"
(ready).

Also check by hand that:

- it stays readable in light and dark themes (use the `--attic-…` colours);
- it shows a clear message when a file is empty, huge or unreadable;
- it asks only for the permissions it uses.

A [full-access extension](full-access.md) is not isolated, so the command only checks its manifest. If an isolated one can
do the job, choose that: people accept it far more easily.

## Option 1: a pull request with the code

1. Copy your folder into `extensions/`, for example `extensions/my-tool`.
2. Run `cd server && cargo test --test extensions`. The same checks run on the pull request.
3. Open the pull request using the template: what the extension does, a screenshot, and what each permission is for.

For an update, increase `version` in `extension.json`: that is what offers it to people who already have it.

What reviewers look at:

- **readable code**: no minified file without its source, no code downloaded at run time;
- **no tracking**, and no mandatory service outside the machine without an obvious reason;
- **full access only when nothing less will do**, with a README saying what the program contacts and stores;
- **justified permissions**, especially `files:read` together with `network:…`, `public` or `endpoints`, which make it
  possible to leak files;
- **outside text shown as text**: a visitor's answer, a feed title;
- **plain words** in what the person reads, in English, and in French if you can: see
  [Two languages](extensions.md#two-languages).

Your code is published under the folder's [MIT licence](../extensions/LICENSE). For another free licence, add a `LICENSE`
file to your extension's folder.

## Option 2: a link to your repository

1. Put `extension.json` at the root of a public repository. The repository's name becomes the name of the installation
   folder: lowercase letters, digits and hyphens (`_` and `.` become hyphens).
2. Share its address: `https://github.com/account/my-tool`. The person who manages an Attic pastes it into Settings >
   Extensions, under "Add from GitHub". Nothing else is needed.
3. To appear in the catalogue, open a pull request adding an entry to
   [`extensions/catalogue.json`](../extensions/catalogue.json):

```json
[
  {
    "name": "My tool",
    "description": "What it does, in one sentence.",
    "author": "Your name",
    "url": "https://github.com/account/my-tool"
  }
]
```

**Several extensions in one repository?** Share the folder's address as GitHub shows it:
`https://github.com/account/tools/tree/main/my-tool`. The branch name must not contain a `/`.

**What gets installed**: the latest commit of the branch, without hidden files (`.github`…). Limits: 30 MB for the
repository archive, 20 MB and 500 files for the extension. If you compile your code, the result must be in the
repository: Attic runs no build command.

**Updates**: Attic looks for them only when asked. Every new commit on the branch counts as one, so keep the default
branch working and develop in another.

The project may remove an abandoned or dangerous extension from the catalogue. Copies already installed stay in place.

## Either way

Installing does not enable anything. Each person reads the permissions, then accepts or not; for full access, the person
who manages Attic decides for everyone. If an update asks for
different ones, the extension is suspended until the person agrees again.

Found a vulnerability in an extension? Tell its author; for one of the project's extensions, follow
[SECURITY](../SECURITY.md).
