# Private sources (never committed)

This folder holds the owner's private source files for the unified integration (decision D-04): the Service 5 backup JSON, `S5.md`, the BMP V3.3 files and any other original the plan names. Git ignores everything in it except this README, so a file copied here stays on this computer.

- Copy the originals in and never edit them: line references in the plan and the reports point into these exact files.
- Never copy their content (room or person directories, account records, backups) into the docs, commits, issues or test fixtures. Reports cite them by file and line only.

## Fingerprint every file

A file is used only when its SHA-256 matches the value recorded in [`../SOURCE_REGISTER.md`](../SOURCE_REGISTER.md).

```
Get-FileHash -Algorithm SHA256 docs\merge\unified-integration\sources\<file>    # PowerShell
sha256sum docs/merge/unified-integration/sources/<file>                         # Git Bash, Linux
shasum -a 256 docs/merge/unified-integration/sources/<file>                     # macOS
```

- **A new file:** record its name, the full 64-character SHA-256, its size and the date it was supplied in `SOURCE_REGISTER.md`.
- **An expected file:** compare it with the recorded value. A different value means a different version: stop and ask the owner before using it.

## Check that Git ignores it

```
git check-ignore -v docs/merge/unified-integration/sources/<file>    # prints the .gitignore rule
git status --short docs/merge/unified-integration/sources            # lists nothing but this README
```
