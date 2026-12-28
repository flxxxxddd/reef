# Contributing

Bug reports, fixes and ideas are welcome. For something large, open an issue first, so that no work is lost.

## Build and check

```sh
just run tide     # one program from the sources
just check        # formatting, clippy and tests, the same as the CI
```

What has to be installed is in [docs/install.md](docs/install.md#what-it-needs). How the code is laid out is in
[docs/architecture.md](docs/architecture.md), a new program is explained in
[docs/adding-an-app.md](docs/adding-an-app.md).

Run tests with `just test` rather than plain `cargo test`: it gives them a home of their own and no way to your session.

## Code

- `cargo fmt`, and no warnings of clippy.
- Everything is in English: names, comments, the interface, documentation.
- A comment says why, not what.
- Nothing slow while a frame is drawn: use `coral::win::later`.
- A tool, a file of a shell or a service may be missing. Look first, and say in words what does not work.
- Something that two programs need belongs into `coral`, or into `anchor` when it is about managing the system.
- What destroys data asks first. Tests never touch real disks, packages or the real home folder.
- A new dependency needs a license that goes with MIT and Apache-2.0.

## Commits

[Conventional Commits](https://www.conventionalcommits.org), in English:

```text
type(scope): what it does now

Why, when that is not clear from the subject.
```

- **type**: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`
- **scope**: the program or library, for example `burrow` or `coral`; leave it out when it is about everything
- the subject is in the imperative, at most 72 letters, without a dot at the end
- one change in one commit
- `!` before the colon and a `BREAKING CHANGE:` line when settings or arguments stop working
- no `Co-Authored-By` lines

```text
feat(tide): repeat an alarm on chosen days
fix(burrow): keep the selection after a rename
docs: explain the portal
```

`just commits origin/main..` checks them; the CI does the same.

## Changes that people notice

Add a line to the *Unreleased* part of [CHANGELOG.md](CHANGELOG.md).

## License of your work

What you send in is under MIT OR Apache-2.0, like the rest, without further conditions.
