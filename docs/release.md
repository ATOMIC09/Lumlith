# How a release is made

Agreed with the user on 2026-12-24. Version 1.0.0 is built by hand on the user's computer; the automated build comes right after it.

## Version and tag

- The version stands in one line, `version` under `[workspace.package]` in `Cargo.toml`. All crates, the panel, the look for updates, the names of the files and the setup take it from there. `cargo build` then brings `Cargo.lock` up to date.
- Fixes only: 1.0.1. New features: 1.1.0. Something old stops working, such as older scene files: 2.0.0.
- One commit, `chore: version 1.1.0`. The tag is `v1.1.0` on the commit the files are built from. It has to look exactly like this: the look for updates passes over any other form, and the licence links in the panel lead to the files at that tag.
- The main session may make the commit and the tag. The user pushes both: `git push origin main v1.1.0`.

## By hand (1.0.0)

1. The full test on the final commit.
2. `LUMLITH_SOURCE=<https address of the repository> cargo run -p xtask -- release` writes the setup, the window and the command line to `out/release/<version>`.
3. The user has the files checked by VirusTotal before the tag is pushed. All of them were clean for 1.0.0, the installer since it is an `.msi` (decision 286); a setup program that unpacks another was flagged by scanners that guess. The file that was scanned is the one that is released: another build may be judged otherwise.
4. The tag on that commit. The user pushes and publishes the release from that tag.

## Automated (from the next version on)

First task after 1.0.0. The user pushes a tag, and a GitHub Action does the rest:

1. Only for tags `v*`, on a Windows runner: check that the tag fits the version in `Cargo.toml`.
2. Formatting, clippy, licences and the tests that need neither the game's packs, nor the test worlds, nor a graphics card. **The full test stays on the user's computer, before the tag:** those three things are not there, and the worlds and the game's files must never be uploaded.
3. The same `xtask` command, which needs no other tool; the address comes from the Action's own variables.
4. Make a release with the three files and their checksums, **as a draft**. The user has the files checked by VirusTotal, edits the notes, tries the setup and publishes. Published means that everyone who starts the program sees "New version"; a draft is not seen by the look for updates.

It is free for public repositories. The free signing (decision 275) needs such a build and a project that is already released, so it is asked for once this works. Raising the version, commit and tag by one command (`cargo-release` or a command of `xtask`) can be added if wanted.

## Readme after publishing

The download lines in `README.md` hold the version in their texts and addresses. Replace every place at once (the old number stands nowhere else in the file) when the release is published; before that the addresses lead nowhere. The badges and "latest release" follow by themselves.

## Notes of a release

- They stand only in the GitHub release: no `CHANGELOG.md`, and no copy in the program, which fetches them when asked (298).
- The main session writes them from the commits since the last tag: three to six lines in the user's words, without what nobody notices (docs, tests, tidying). The user has the last word.
- The changes come first, under `## New`, `## Fixed` and, if needed, `## Changed`; then `## Download` and the rest. What stands above `## Download` is what the program is to show, so it holds only headings, lists, bold text and links: no tables, boxes or pictures.
- For 1.1.0, with the self-update (298): "What's new" in the panel shows the changes inside the program. They are fetched from the GitHub release only when the user opens it, never by themselves. To be shown as a drawing first.
