# How a release is made

Agreed with the user on 2026-12-24 and 2026-12-25. Version 1.0.0 was built by hand on the user's computer; from 1.0.1 on a GitHub Action does it.

## Version and tag

- The version stands in one line, `version` under `[workspace.package]` in `Cargo.toml`. All crates, the panel, the look for updates and the setup take it from there. The names of the released files never change (317), so nothing at a release has to follow them. `cargo build` then brings `Cargo.lock` up to date.
- **Milestone** (1.**1**.0): one big headline, and everything that does not fit in a patch. 1.10.0 follows 1.9.0.
- **Patch** (1.0.**1**): fixes and small features. A feature fits in a patch when it can be explained in one line, saved scenes keep their look apart from fixed or missing details, and the scene file gets no new setting, because older versions refuse a scene with a setting they do not know (299).
- **Major** (**2**.0.0) is kept for the day something old stops working: scene files, settings, or scripts that use the command line. A feature, however big, is no reason for it (299).
- New versions always open the scene and settings files of older ones. When a file form changes, its own `version` goes up and the older form is still read (299).
- Before the tag, everything the checks on GitHub do is done here too. The full test also looks at the list of licences: it fails when `THIRD-PARTY-LICENCES.txt` does not fit the libraries in use, and names them (371, 372). Then `cargo run -p xtask -- licences` writes the file anew.
- One commit, `chore: version 1.1.0`. The tag is `v1.1.0` on the commit the files are built from. It has to look exactly like this: the look for updates passes over any other form, and the licence links in the panel lead to the files at that tag.
- The main session may make the commit and the tag. The user pushes both: `git push origin main v1.1.0`.

## By hand (1.0.0)

1. The full test on the final commit.
2. `LUMLITH_SOURCE=<https address of the repository> cargo run -p xtask -- release` writes the setup, the window and the command line to `out/release/<version>`.
3. The user has the files checked by VirusTotal before the tag is pushed. All of them were clean for 1.0.0, the installer since it is an `.msi` (decision 286); a setup program that unpacks another was flagged by scanners that guess. The file that was scanned is the one that is released: another build may be judged otherwise.
4. The tag on that commit. The user pushes and publishes the release from that tag.

## Automated (from 1.0.1 on)

`.github/workflows/release.yml` with `.github/release.py` and the template `.github/release-notes.md` (decisions 300, 304). The user pushes a tag, and the Action does the rest up to a draft:

1. Only for tags `v*`: check that the tag fits the version in `Cargo.toml`. Allowed are `v1.0.1` and, for a trial, `v1.0.1-try1`.
2. The checks of every push (`checks.yml`): formatting, clippy, licences and the tests that need neither the game's packs, nor the test worlds, nor a graphics card. **The full test stays on the user's computer, before the tag, once per version (311):** those three things are not there, and the worlds and the game's files must never be uploaded. The checks of `main` leave out a commit that carries a release tag, because this run tests it (319).
3. The same `xtask` command, which needs no other tool; the address comes from the Action's own variables.
4. Send the three files to VirusTotal through its public interface (4 requests a minute, 500 a day; files up to 32 MB, ours are 10 to 25 MB) and wait for the results.
5. Make the update signature (307): Ed25519 over the version and the whole installer, in a job of its own with the `openssl` of the machine. It is the last line of the release's text, `<!-- lumlith-update ... -->`, which readers do not see. **Leave that line in when editing the notes:** without it the program offers "Download" in place of "Update".
6. Make a release with the three files, their checksums, the results of the scan and the signature, **as a draft**.

**The tag's message is the text of the draft** above `## Download`. git takes lines that begin with `#` out of it unless told not to, and the headings with them, so: `git tag -a v1.0.1 --cleanup=verbatim -F <file>`. The main session writes the file and makes the tag, the user reads it before pushing.

**A trial only when it proves something new (312):** when the release run, its keys or the making of the installer have changed. Otherwise the real tag makes the draft, the user tries that one once and publishes it: one run, one test. After a trial the user does not try the final files again while the code is the same; the main session checks them. A trial takes the same way and publishes nothing: its draft is marked as a pre-release, and the look for updates passes over the form of its tag. The tag and the log are public all the same. Its installer is opened and cancelled, not installed: Windows takes two builds of one version for the same product and would refuse the real one. Afterwards the user deletes the draft and the tag.

**When it stops:** the red step says why. After a wrong key or a draft that exists already, "Re-run failed jobs" goes on with the same files; they are kept for one day, the debug files for 90.

**Before publishing** the main session takes the installer and the text of the draft and runs the program's own check: `cargo run -p xtask -- check-update <installer> <text> 1.0.1`.

**A new key** (307): when the old one is known still, one more version is signed with it whose `crates/update/update-key.pem` holds both public keys; the version after it may be signed with the new one. When it is lost, the file gets only the new one, and everybody has to download that version by hand.

Then the user reads the results, tries the installer, edits the notes and publishes. **When a scanner raises an alarm (314):** if it is only Microsoft, by a guess (a name that ends in `!ml`), and the installer is clean, the text explains it in one line without a box, and the run shows a notice (318). Then Defender here has to find nothing in the files marked as downloaded, with its cloud on, also when the window is started, and the user publishes at once; the report to Microsoft goes out afterwards. Anything else: the draft waits until the cause is known. The numbers of the scan always stay in the text. Published means that everyone who starts the program sees "New version"; a draft is not seen by the look for updates.

**The keys.** The signing key and the VirusTotal key are GitHub secrets; the user makes and stores them and keeps a private backup of the signing key. Without it, installed copies refuse every later update. The program holds only the public key. The secrets are there for version tags only, never for pull requests; the signing runs apart from build and tests, so that no foreign code runs beside the key; as few ready-made actions as possible, each fixed to an exact commit.

**Signing of the programs** (275, 302) is asked for when Lumlith is better known (325). Then the order is: sign the programs, pack and sign the `.msi`, scan, update signature last.

## When Minecraft has a new version

Both editions change the form of their worlds now and then, and a new form can open as an empty map without any error (349). So for every new release of the game, and again before a release of Lumlith:

- make a small new world with the newest game and draw it: map, isometric view and 3D;
- open an old world with the newest game, on a copy, and draw that too: its chunks are then written in the new form;
- `lumlith map` must say `missing_blocks  0` for both.

## Readme after publishing

Nothing to change: the download lines in `README.md` lead to `../../releases/latest/download/<name>`, and the names are the same in every release (317). The badges follow by themselves, the number of downloads up to half an hour late. A published version is never replaced once others may have it: a new one comes.

## Notes of a release

- They stand only in the GitHub release: no `CHANGELOG.md`, and no copy in the program, which fetches them when asked (298).
- The main session writes them from the commits since the last tag: one line of at most about 15 words for each change, seven lines at most, in the user's words. Small changes and what nobody notices (docs, tests, tidying) are left out; how a thing works stands in the README. The text is looked at in the "What's new" panel before the tag is made: it must fit without being cut (361). The user has the last word.
- The changes come first, under `## New`, `## Fixed` and, if needed, `## Changed`; then `## Download` and the rest. What stands above `## Download` is what the program is to show, so it holds only headings, lists, bold text and links: no tables, boxes or pictures.
- "What's new" in the panel (1.0.1, decisions 298 and 301) shows the changes inside the program. They are fetched from the GitHub release only when the user opens it, never by themselves. To be shown as a drawing first.
