# Coterminal

## Releasing

- **Release after every change.** Once a change is finished and tested, commit it, bump the version, write the notes and publish. Don't leave finished work uncommitted waiting to be asked.
- **Versions are `major.minor.bug`:**
  - `bug` for fixes only (0.4.0 → 0.4.1).
  - `minor` when anything new is added, even alongside fixes (0.4.1 → 0.5.0).
  - `major` for big changes that break how people use it, or old saved state (0.5.0 → 1.0.0).
- **Steps:** set `version` in `Cargo.toml`, write `packaging/notes/<version>.md` in plain English for users, commit, then run `packaging/release.sh <version>` from Git Bash. It tests, builds, tags, pushes and uploads `coterminal.exe` and `coterminal_shell.dll`. Also push the commit to `master`.
- **Build releases locally.** Don't use GitHub Actions for them; it uses up the minutes.
- Installed copies update themselves from the release files, so their names must stay `coterminal.exe` and `coterminal_shell.dll`.

## Working in this repo

- Other Claude sessions often edit this working tree at the same time. Before committing, check `git diff` for changes that aren't yours. Ask that session whether its work is finished rather than committing it half done. Never use bare `git stash`.
- The app you're running in is `target/release/coterminal.exe`. Don't kill or restart it. Test with a throwaway config (`COTERMINAL_CONFIG` pointing at a file under `target/`) and a copy of the exe.
- Commit messages: a short plain-English subject in the imperative, then a body explaining why.
