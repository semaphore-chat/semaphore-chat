# Test data shared between the clients

| Folder | Read by | How it changes |
|---|---|---|
| `text/` | core (`text/vectors.rs`) | **Frozen.** Last exported from the web client in November 2026. |
| `scenarios/` | core, the fake server, the desktop stories and rigs | **Frozen.** Last exported from the web client in November 2026. |
| `rows/` | core, Android (`RowFactsJvmTest`), the web | By hand: all three run the same cases. |
| `cache/` | core, the web | Exported from the web client at `contract/PIN`; CI checks it (`gen-cache-vectors.sh --check`). |
| `update-signature/` | the updater and release script tests | By hand, with a throwaway key. |
| `media/` | the voice device test | See `media/README.md`. |

**Frozen** means the files are plain test data now. Don't re-export them (`scripts/gen-text.sh`,
`scripts/gen-scenarios.sh`): when a rule changes in core, edit the case that covers it by hand, in
the same pull request.
