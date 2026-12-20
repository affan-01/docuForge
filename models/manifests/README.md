# Model manifests

One manifest per model, never the model binary itself. Model files
(`*.rten`, `*.onnx`, `*.bin`) are git-ignored; keep them outside the repo or
under `models/` where they stay untracked.

Current manifests:
- `ocrs-text-detection.toml`
- `ocrs-text-recognition.toml`

Fields:

| Field | Meaning |
| --- | --- |
| `name`, `role` | Which model, and what it does (`detection` or `recognition`) |
| `version`, `revision` | Upstream id, and the exact source commit it was taken from |
| `source_url` | Download link, pinned to `revision` |
| `file_name`, `size_bytes`, `sha256` | What the downloaded file must look like |
| `format`, `languages` | File format; languages covered (empty if script-agnostic) |
| `license`, `license_url`, `attribution` | Terms of the model weights (differ from the code license) |
| `min_ram_mib` | Memory needed; omitted until measured, never guessed |

## Downloading and verifying

```sh
sh scripts/fetch-models.sh                 # download + verify into models/files/
sh scripts/fetch-models.sh --verify-only   # only check files already there
sh scripts/fetch-models.sh some/other/dir  # choose another destination
```

Works on Linux and in Git Bash on Windows (needs `curl` and `sha256sum`). For
each manifest it checks the size and SHA-256, downloads over HTTPS if needed,
and only moves the file to its final name once both match. A bad download is
deleted and the script exits with a non-zero status. Files that already verify
are left alone. `models/files/` is git-ignored.

## Verifying by hand

The hash in the manifest must match the file before it is used.

```sh
sha256sum text-detection-ssfbcj81.rten      # Linux / Git Bash
```

```powershell
Get-FileHash text-detection-ssfbcj81.rten -Algorithm SHA256   # Windows
```

Compare the result with `sha256` in the manifest. If it differs, do not use the
file.

## Licenses

The ocrs models are **CC BY-SA 4.0** (attribution and share-alike), unlike the
MIT / Apache-2.0 code. Get a legal read before any redistribution (M8); see
ADR 0004.
