# Mages Re

Matrix client for desktop (Linux, macOS, Windows), Android and the web, built
on [Repose](https://github.com/mlm-games/repose). Successor to the
Compose Multiplatform Mages app.

## Status

Rewrite in progress. Feature work is tracked against the old app's surface;
the old Kotlin implementation is the reference until parity is reached.

## Layout

- `crates/mages` — the application (binary)
- `docs/` — migration notes
- `l10n/` — generated localization catalogs (`*.ron`, see below)
- `tools/i18n_gen.py` — converter for `values*/strings.xml` -> `l10n/*.ron`

## Localization

Source strings live in the old app's `shared/src/commonMain/composeResources/values*/strings.xml`.
Regenerate catalogs after any source change:

```sh
python3 tools/i18n_gen.py /path/to/Mages/shared/src/commonMain/composeResources
```

Catalogs are loaded with `repame-l10n` (`Catalog::from_ron`). A missing key is
reported by `MissingLog` and never falls back to the key itself.

## License

AGPL-3.0, same as the original Mages app.
