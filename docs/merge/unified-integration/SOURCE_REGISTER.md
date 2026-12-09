# Source register

- `SITEMONITOR_FEATURES_AUDIT.md` — SHA-256 `be276907d5b1c2a7c461bd7392841a24d70578adee84d221f0983a57b90b797c`
- `S5.md` — SHA-256 `347f3ac57595dab59f1360dcddecc06b8485bdbd64bade2f7e36c9e1e245d0a2`
- `BMP_FEATURES_AUDIT.md` — SHA-256 `6f36724cc65473a9df380daef043c1ed103961160b735c65eb0674472821a4f1`
- `USER_ACCOUNT_AUDIT.md` — SHA-256 `d687b2c687d6a4d83c6c2cb84aef3ea487acf484498ab8ec1d289ac5a87a8418`

**Expected, not yet supplied (D-04).**

- `full_2026-12-04_297.json` (the Service 5 backup that `S5.md` §2 and §13 name as the import source) — SHA-256 `099356f9d47dc26b4ba0667c6c3a6c4c70742b16a669c563da1b4498f414bfa5`, as recorded in `S5.md` line 193.
- BMP V3.3 full backup — not named yet; record its name, SHA-256, size and date here when it is supplied.

Supplied files go in [`sources/`](sources/README.md), which Git ignores; check each one against this register before use (the commands are in that README).

Keep originals private. Line references identify the supplied snapshots, not the latest repository. Do not commit raw residential data, room directories, account records or backups.
